//! N3 — a `TreeSink` **directly over the arena `Dom`**.
//!
//! Two payoffs, one change:
//!
//! 1. **Declarative Shadow DOM works.** html5ever *already* implements the DSD parsing
//!    rules — its tree builder checks `shadowrootmode` on a `<template>` start tag and
//!    calls [`TreeSink::attach_declarative_shadow`]. That hook **defaults to `false`**,
//!    and `markup5ever_rcdom` never overrides it, so with `RcDom` a
//!    `<template shadowrootmode="open">` parsed as an ordinary template and the shadow
//!    root was silently dropped. Implementing the sink ourselves is all it takes.
//! 2. **The `RcDom` → arena copy disappears.** We were building an `Rc`-based tree and
//!    then walking it into the arena. Now the parser writes the arena directly.
//!
//! `TreeSink` takes `&self`, not `&mut self`, so the arena lives behind a `RefCell`.
//! Parsing is single-threaded and the tree builder never re-enters us, so the borrows are
//! strictly non-overlapping.
//!
//! **Documented gaps (not faked):** namespaces are folded to the local name (as the arena
//! has always done — SVG/MathML foreign content is not modelled); `associate_with_form` is
//! a no-op (no form-owner tracking); `mark_script_already_started` is a no-op (no script
//! execution during parse); template contents are parsed into a real `Fragment`, but the
//! `<template>` element itself is still exposed in the node tree.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use html5ever::tendril::StrTendril;
use html5ever::tree_builder::{ElemName, NodeOrText, QuirksMode, TreeSink};
use html5ever::{Attribute, ExpandedName, LocalName, Namespace, QualName};
use manuk_dom::{Dom, NodeId, ShadowRootMode};

/// The element-name view the tree builder asks for. We fold namespaces to the local name,
/// so the namespace is always HTML.
#[derive(Debug)]
pub struct ArenaElemName {
    ns: Namespace,
    local: LocalName,
}

impl ElemName for ArenaElemName {
    fn ns(&self) -> &Namespace {
        &self.ns
    }
    fn local_name(&self) -> &LocalName {
        &self.local
    }
}

pub struct ArenaSink {
    /// Shared so a streaming parse can snapshot the partial tree while the parser still
    /// owns the sink (B-latency's `StreamParser`).
    dom: Rc<RefCell<Dom>>,
    /// Parse errors, kept for diagnostics rather than discarded.
    ///
    /// Shared (`Rc`) for the same reason `dom` is: `TreeSink::finish` CONSUMES the sink and hands
    /// back only the `Dom`, so a caller that needs to know *whether the parse was clean* has no
    /// way to ask afterwards. For HTML that does not matter — the spec's error recovery means every
    /// input produces a tree. For **XML it is the whole answer**: a document that is not
    /// well-formed must become a `parsererror` document, not the tree we happened to build.
    errors: Rc<RefCell<Vec<String>>>,
    /// XML mode only: the exact namespace each element was created with, keyed by node.
    ///
    /// xml5ever's tree builder closes an element by comparing the end tag's expanded name
    /// (namespace + local) with `elem_name` of every open element. The arena normalises the XHTML
    /// and "no namespace" cases to `None` and `elem_name` can only guess, so for any document whose
    /// elements carry a namespace (every Atom/RSS/SVG feed with an `xmlns`) the comparison never
    /// matched: `</b>` popped nothing, and the next end tag reported "Current node doesn't match
    /// tag" — a well-formed feed became a `parsererror`. Remembering the real namespace makes the
    /// comparison exact. `None` outside XML mode (the HTML path is unchanged).
    xml_ns: Option<Rc<RefCell<std::collections::HashMap<NodeId, html5ever::Namespace>>>>,
}

impl Default for ArenaSink {
    fn default() -> Self {
        ArenaSink {
            dom: Rc::new(RefCell::new(Dom::new())),
            errors: Rc::new(RefCell::new(Vec::new())),
            xml_ns: None,
        }
    }
}

impl ArenaSink {
    pub fn new() -> Self {
        Self::default()
    }

    /// A sink for the XML tree builder: remembers each element's real namespace (see `xml_ns`).
    pub fn new_xml() -> Self {
        ArenaSink {
            xml_ns: Some(Rc::new(RefCell::new(std::collections::HashMap::new()))),
            ..Self::default()
        }
    }

    /// A handle onto the arena being built, so a streaming caller can read the
    /// parsed-so-far tree without owning the sink.
    pub fn dom_handle(&self) -> Rc<RefCell<Dom>> {
        Rc::clone(&self.dom)
    }

    pub fn errors(&self) -> Vec<String> {
        self.errors.borrow().clone()
    }

    /// A handle onto the error log, readable AFTER `finish` has consumed the sink — which is the
    /// only moment an XML caller can act on well-formedness. See the `errors` field.
    pub fn errors_handle(&self) -> Rc<RefCell<Vec<String>>> {
        Rc::clone(&self.errors)
    }

    /// Append `child` (a node or text) to `parent`, merging adjacent text nodes the way a
    /// DOM must — otherwise `"a" + "b"` becomes two text nodes and `textContent` still
    /// works but layout emits two runs.
    fn append_node_or_text(&self, parent: NodeId, child: NodeOrText<NodeId>) {
        let mut dom = self.dom.borrow_mut();
        let parent = capped_parent(&dom, parent);
        match child {
            NodeOrText::AppendNode(n) => dom.append_child(parent, n),
            NodeOrText::AppendText(t) => {
                if let Some(last) = dom.last_child(parent) {
                    if dom.append_text_to(last, &t) {
                        return;
                    }
                }
                let n = dom.create_text(t.to_string());
                dom.append_child(parent, n);
            }
        }
    }
}

/// **The parser's tree-depth cap — Blink's `kMaximumHTMLParserDOMTreeDepth`, 512.**
///
/// ⚠ W7.I1.b: `<iframe src="intro/cc.mp4">` (creaturecock.com) handed ~1 MB of MP4 bytes to this
/// parser; every stray `<` in binary opened an element that never closed, and the result was a
/// tree ~1,700 levels deep that overflowed the recursive cascade's stack and killed the process.
/// Real browsers bound this at the parser: Blink's `HTMLConstructionSite::AttachLater` attaches a
/// node to its parent's PARENT once the open-element stack is deeper than 512, so pathological
/// markup comes out wide instead of deep. Doing the same here makes every recursive walker
/// downstream (cascade, layout, paint, a11y) safe against parsed input, and it matches the
/// oracle: Chrome builds the same flattened tree.
pub const MAX_PARSER_TREE_DEPTH: usize = 512;

/// `parent`, or its own parent when `parent` already sits at [`MAX_PARSER_TREE_DEPTH`].
fn capped_parent(dom: &Dom, parent: NodeId) -> NodeId {
    let mut depth = 0usize;
    let mut cur = parent;
    while let Some(p) = dom.parent(cur) {
        depth += 1;
        if depth >= MAX_PARSER_TREE_DEPTH {
            return dom.parent(parent).unwrap_or(parent);
        }
        cur = p;
    }
    parent
}

impl TreeSink for ArenaSink {
    type Handle = NodeId;
    type Output = Dom;
    type ElemName<'a> = ArenaElemName;

    fn finish(self) -> Dom {
        match Rc::try_unwrap(self.dom) {
            Ok(cell) => cell.into_inner(),
            // A `StreamParser` still holds a handle; hand back a clone.
            Err(rc) => rc.borrow().clone(),
        }
    }

    fn parse_error(&self, msg: Cow<'static, str>) {
        self.errors.borrow_mut().push(msg.into_owned());
    }

    fn get_document(&self) -> NodeId {
        self.dom.borrow().root()
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> ArenaElemName {
        if let Some(map) = &self.xml_ns {
            if let Some(ns) = map.borrow().get(target) {
                let dom = self.dom.borrow();
                let local = dom
                    .tag_name(*target)
                    .expect("elem_name on a non-element node");
                return ArenaElemName {
                    ns: ns.clone(),
                    local: LocalName::from(local),
                };
            }
        }
        let dom = self.dom.borrow();
        let local = dom
            .tag_name(*target)
            .expect("elem_name on a non-element node");
        // **This is what tells html5ever it is in foreign content, and it was hardcoded to HTML.**
        //
        // The tree builder decides whether to enter SVG/MathML "foreign content" mode by asking the
        // sink for the CURRENT NODE's qualified name. Answering `ns!(html)` for every element meant
        // it could never observe that it was inside an `<svg>`, so it never switched modes: the
        // `<svg>` element itself got the SVG namespace (from the token) and every descendant landed
        // in XHTML. Foreign-content mode also drives attribute-name adjustment (`viewBox`,
        // `xlink:href`) and the self-closing/breakout rules, so this one wrong answer disabled all
        // of it.
        //
        // It could not be seen from the `<svg>` element itself, which is why the earlier probe read
        // as "namespaces mostly work" — the defect starts one level down.
        ArenaElemName {
            ns: match dom.namespace(*target) {
                Some(ns) if ns == "http://www.w3.org/2000/svg" => html5ever::ns!(svg),
                Some(ns) if ns == "http://www.w3.org/1998/Math/MathML" => html5ever::ns!(mathml),
                _ => html5ever::ns!(html),
            },
            local: LocalName::from(local),
        }
    }

    fn create_element(
        &self,
        name: QualName,
        attrs: Vec<Attribute>,
        _flags: html5ever::tree_builder::ElementFlags,
    ) -> NodeId {
        let mut dom = self.dom.borrow_mut();
        // **The namespace html5ever computed must be KEPT.** html5ever implements the tree
        // builder's foreign-content mode correctly — inside `<svg>` and `<math>` it hands us
        // `name.ns` as the SVG/MathML namespace — and this discarded it, so every element of every
        // inline `<svg>` landed in the XHTML namespace.
        //
        // That is not cosmetic. `document.createElementNS(SVG_NS, 'rect')` DOES keep its namespace
        // (gated since t125), so a page that builds SVG in script and a page that ships SVG in
        // markup produced two different DOMs for the same tree — and every library that branches on
        // `namespaceURI`, matches an `svg|rect` selector, or asks `instanceof SVGElement` saw the
        // wrong answer for the markup half. `create_element_ns` already normalises the XHTML
        // namespace back to `None`, so ordinary HTML is unaffected.
        let el = dom.create_element_ns(Some(name.ns.to_string()), name.local.to_string());
        if let Some(map) = &self.xml_ns {
            map.borrow_mut().insert(el, name.ns.clone());
        }
        for a in attrs {
            dom.set_attr(el, a.name.local.to_string(), a.value.to_string());
        }
        // A `<template>` gets its contents fragment eagerly, as the trait requires.
        if name.local == html5ever::local_name!("template") {
            dom.template_contents(el);
        }
        el
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.dom.borrow_mut().create_comment(text.to_string())
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        // Processing instructions do not exist in HTML; keep them as comments so no
        // content is silently lost.
        self.dom
            .borrow_mut()
            .create_comment(format!("?{target} {data}"))
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        self.append_node_or_text(*parent, child);
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        prev_element: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let has_parent = self.dom.borrow().parent(*element).is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append_node_or_text(*prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, name: StrTendril, _public: StrTendril, _sys: StrTendril) {
        let mut dom = self.dom.borrow_mut();
        let root = dom.root();
        let dt = dom.create_doctype(name.to_string());
        dom.append_child(root, dt);
    }

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        self.dom.borrow_mut().template_contents(*target)
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        // **This used to write to a field nobody read.** `self.quirks` was set here and never
        // consulted anywhere, while every Stylo call site hard-coded `NoQuirks` — so the parser
        // detected quirks correctly and the style system was never told (measured, tick 241).
        // Writing straight into the `Dom` is what closes the loop: the `Dom` is what every consumer
        // already receives, so no signature has to change to carry the verdict.
        //
        // `LimitedQuirks` maps to `false`. It is "almost standards" mode, which differs from full
        // standards only in the inline-image baseline rule — it does NOT enable the unitless-length
        // quirk, so folding it into `false` is correct for every behaviour currently gated on this.
        self.dom.borrow_mut().set_quirks(mode == QuirksMode::Quirks);
    }

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let mut dom = self.dom.borrow_mut();
        let Some(parent) = dom.parent(*sibling) else {
            return;
        };
        match new_node {
            NodeOrText::AppendNode(n) => dom.insert_before(parent, n, *sibling),
            NodeOrText::AppendText(t) => {
                // Merge into a preceding text sibling when there is one.
                if let Some(prev) = dom.prev_sibling(*sibling) {
                    if dom.append_text_to(prev, &t) {
                        return;
                    }
                }
                let n = dom.create_text(t.to_string());
                dom.insert_before(parent, n, *sibling);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<Attribute>) {
        let mut dom = self.dom.borrow_mut();
        for a in attrs {
            let name = a.name.local.to_string();
            let missing = dom
                .element(*target)
                .map(|e| e.attr(&name).is_none())
                .unwrap_or(false);
            if missing {
                dom.set_attr(*target, name, a.value.to_string());
            }
        }
    }

    fn associate_with_form(
        &self,
        _target: &NodeId,
        _form: &NodeId,
        _nodes: (&NodeId, Option<&NodeId>),
    ) {
        // No form-owner tracking yet; `agent::forms` finds the enclosing <form> by walking up.
    }

    fn remove_from_parent(&self, target: &NodeId) {
        let mut dom = self.dom.borrow_mut();
        if let Some(parent) = dom.parent(*target) {
            dom.remove_child(parent, *target);
        }
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        let mut dom = self.dom.borrow_mut();
        let kids: Vec<NodeId> = dom.children(*node).collect();
        for k in kids {
            dom.remove_child(*node, k);
            dom.append_child(*new_parent, k);
        }
    }

    /// Documents parsed by this sink always permit declarative shadow roots.
    fn allow_declarative_shadow_roots(&self, _intended_parent: &NodeId) -> bool {
        true
    }

    /// **The hook that was silently returning `false`.** Attach a shadow root to
    /// `location` (the host) and move the `<template>`'s contents into it.
    fn attach_declarative_shadow(
        &self,
        location: &NodeId,
        template: &NodeId,
        attrs: &[Attribute],
    ) -> bool {
        let mode = attrs
            .iter()
            .find(|a| a.name.local == html5ever::local_name!("shadowrootmode"))
            .map(|a| match a.value.as_ref() {
                "closed" => ShadowRootMode::Closed,
                _ => ShadowRootMode::Open,
            })
            .unwrap_or(ShadowRootMode::Open);

        let mut dom = self.dom.borrow_mut();
        let shadow = dom.attach_shadow(*location, mode);

        // The tree builder attaches the shadow root at the template's *start* tag and then
        // keeps inserting content into `get_template_contents(template)`. So point the
        // template's contents AT the shadow root: everything parsed inside the template
        // lands directly in the shadow tree. (Moving children here would move nothing —
        // none have been parsed yet.)
        dom.set_template_contents(*template, shadow);
        true
    }
}

/// A `QualName` in the HTML namespace, for callers building names by hand.
pub fn html_name(local: &str) -> QualName {
    QualName::new(None, html5ever::ns!(html), LocalName::from(local))
}

/// Expanded name of an arena element (HTML namespace, folded local name).
pub fn expanded<'a>(name: &'a ArenaElemName) -> ExpandedName<'a> {
    name.expanded()
}
