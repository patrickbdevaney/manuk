//! D2 **impedance resolution** — attaching Stylo's per-element style state to our
//! arena `manuk-dom`, and the handle type its DOM trait wall implements over.
//!
//! Stylo keeps each element's computed styles + restyle state in an
//! `AtomicRefCell<ElementData>` that, in Servo/Gecko, hangs off the element pointer.
//! Our arena DOM (`NodeId` indices) has no per-node pointer to hang it on — the
//! resolved impedance (pass-2) is a **`NodeId`-indexed side-table** of exactly that
//! cell ([`ElementDataStore`]), plus a lightweight `(&Dom, NodeId, &store)` handle
//! ([`StyloElement`]) over which `TElement`/`TNode`/`selectors::Element` are
//! implemented — the `blitz-dom` pattern (`atomic_refcell` + Stylo), without adopting
//! Servo's heavier machinery.
//!
//! **Status:** the store + handle foundation and the **`selectors::Element` wall
//! (30 methods) are landed and tested** — Stylo's *real* selector matcher
//! (`selectors::matching::matches_selector`), fed a Servo-parsed selector over
//! Servo's interned-atom `SelectorImpl`, matches against our arena DOM end-to-end
//! (type/id/class/attr operators, descendant + child combinators, `:empty`; see
//! `stylo_selector_matcher_runs_over_arena_dom`). The plain-`String` arena names
//! bridge to the interned atoms via deref-to-`str` at each comparison. Remaining for
//! the full cascade: the `TNode` (20) + `TElement` (76) wall and a
//! `ComputedValues`→`ComputedStyle` mapping — tracked in CLAUDE.md § D2. Pseudo-
//! classes, shadow DOM, `::part`, and custom state in `selectors::Element` return
//! `false`/`None` for now (documented in the impl). Step-0 (`stylo_probe`) proved the
//! non-DOM half (Device + parser + Stylist).

use std::collections::HashMap;

use manuk_dom::{Dom, NodeId};
use stylo::data::{ElementDataMut, ElementDataRef, ElementDataWrapper};

/// A `NodeId`-indexed side-table of Stylo's per-element style state.
///
/// The cell is Stylo's own **`ElementDataWrapper`** (an `UnsafeCell<ElementData>` +
/// a debug-only thread-safety check) — the *exact* type whose `borrow()`/`borrow_mut()`
/// produce the `ElementDataRef`/`ElementDataMut` that `TElement::borrow_data`/
/// `mutate_data` must return (those handles have private fields and are constructible
/// only through the wrapper). Storing the wrapper here — rather than a bare
/// `AtomicRefCell<ElementData>` — is what lets our arena satisfy `TElement`'s data
/// contract with Servo's genuine types. Only element nodes get an entry (text/comment
/// nodes have no style state), so a `HashMap` (not a dense `Vec`) avoids bloat.
#[derive(Default)]
pub struct ElementDataStore {
    data: HashMap<NodeId, ElementDataWrapper>,
    /// Laid-out **content-box** size (w, h) in px per node, from the PREVIOUS layout pass —
    /// what `TElement::query_container_size` answers `@container` conditions from. Empty on
    /// the first cascade (no layout has run), so container-gated rules stay off until the
    /// sized re-pass; a half-answered container query would lie (see JOURNAL tick 371).
    container_sizes: HashMap<NodeId, (f32, f32)>,
    /// The document uses cq units, so query containers declare their size to their children.
    cq_units: bool,
}

impl ElementDataStore {
    pub fn new() -> Self {
        ElementDataStore::default()
    }

    /// Install the per-node laid-out content-box sizes the sized cascade re-pass queries
    /// `@container` conditions against.
    pub fn set_container_sizes(&mut self, sizes: HashMap<NodeId, (f32, f32)>) {
        self.container_sizes = sizes;
    }

    pub fn set_cq_units(&mut self) {
        self.cq_units = true;
    }

    pub fn cq_units(&self) -> bool {
        self.cq_units
    }

    /// The laid-out content-box size of `node`, if the previous layout measured one.
    pub fn container_size(&self, node: NodeId) -> Option<(f32, f32)> {
        self.container_sizes.get(&node).copied()
    }

    /// Whether any laid-out sizes were installed — i.e. this is the sized re-pass, where
    /// `@container` conditions can be answered rather than held unknown.
    pub fn has_container_sizes(&self) -> bool {
        !self.container_sizes.is_empty()
    }

    /// Ensure `node` has an `ElementData` cell (idempotent) — Stylo's `ensure_data`.
    pub fn ensure(&mut self, node: NodeId) {
        self.data.entry(node).or_default();
    }

    /// Whether `node` has style state attached (Stylo's `has_data`).
    pub fn has_data(&self, node: NodeId) -> bool {
        self.data.contains_key(&node)
    }

    /// Runtime-checked shared borrow of a node's `ElementData` (Stylo's `borrow_data`).
    /// Returns Stylo's own `ElementDataRef` — the exact `TElement::borrow_data` type.
    pub fn borrow(&self, node: NodeId) -> Option<ElementDataRef<'_>> {
        self.data.get(&node).map(|c| c.borrow())
    }

    /// Runtime-checked mutable borrow (Stylo's `mutate_data`), yielding `ElementDataMut`.
    pub fn borrow_mut(&self, node: NodeId) -> Option<ElementDataMut<'_>> {
        self.data.get(&node).map(|c| c.borrow_mut())
    }

    /// Drop a node's style state (on element removal / a full restyle reset).
    pub fn clear(&mut self, node: NodeId) {
        self.data.remove(&node);
    }

    /// Drop all style state.
    pub fn clear_all(&mut self) {
        self.data.clear();
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
}

/// A lightweight handle over `(dom, node)` plus the element-data store — the type the
/// Stylo DOM trait wall (`TNode`/`TElement`/`selectors::Element`) is implemented over.
/// `Copy` so it can be passed freely through Stylo's traversal.
///
/// The trait `impl`s themselves are the multi-session fill-in (see module docs); this
/// carries exactly the state they need (tree navigation via `dom`, style state via
/// `store`).
#[derive(Clone, Copy)]
pub struct StyloElement<'a> {
    pub dom: &'a Dom,
    pub node: NodeId,
    pub store: &'a ElementDataStore,
}

impl<'a> StyloElement<'a> {
    pub fn new(dom: &'a Dom, node: NodeId, store: &'a ElementDataStore) -> Self {
        StyloElement { dom, node, store }
    }

    /// Nearest ancestor element (skips non-element nodes) — the shape
    /// `selectors::Element::parent_element` needs.
    pub fn parent_element(&self) -> Option<StyloElement<'a>> {
        let mut cur = self.dom.parent(self.node);
        while let Some(p) = cur {
            if self.dom.is_element(p) {
                return Some(StyloElement::new(self.dom, p, self.store));
            }
            cur = self.dom.parent(p);
        }
        None
    }

    /// This element's `ElementData`, if it has been `ensure`d.
    pub fn data(&self) -> Option<ElementDataRef<'a>> {
        self.store.borrow(self.node)
    }

    fn tag(&self) -> &'a str {
        self.dom.tag_name(self.node).unwrap_or("")
    }

    pub(crate) fn attr(&self, name: &str) -> Option<&'a str> {
        self.dom.element(self.node).and_then(|e| e.attr(name))
    }

    fn with(&self, node: NodeId) -> StyloElement<'a> {
        StyloElement::new(self.dom, node, self.store)
    }

    fn prev_element_sibling(&self) -> Option<StyloElement<'a>> {
        let mut cur = prev_sibling(self.dom, self.node);
        while let Some(n) = cur {
            if self.dom.is_element(n) {
                return Some(self.with(n));
            }
            cur = prev_sibling(self.dom, n);
        }
        None
    }

    fn next_element_sibling(&self) -> Option<StyloElement<'a>> {
        let mut cur = self.dom.next_sibling(self.node);
        while let Some(n) = cur {
            if self.dom.is_element(n) {
                return Some(self.with(n));
            }
            cur = self.dom.next_sibling(n);
        }
        None
    }

    fn first_element_child(&self) -> Option<StyloElement<'a>> {
        let mut cur = self.dom.first_child(self.node);
        while let Some(n) = cur {
            if self.dom.is_element(n) {
                return Some(self.with(n));
            }
            cur = self.dom.next_sibling(n);
        }
        None
    }
}

/// The previous sibling of `node` (the arena exposes next/first but this walk needs
/// prev — derive it from the parent's child list).
pub(crate) fn prev_sibling(dom: &Dom, node: NodeId) -> Option<NodeId> {
    let parent = dom.parent(node)?;
    let mut prev = None;
    let mut cur = dom.first_child(parent);
    while let Some(n) = cur {
        if n == node {
            return prev;
        }
        prev = Some(n);
        cur = dom.next_sibling(n);
    }
    None
}

impl std::fmt::Debug for StyloElement<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{} #{}>", self.tag(), self.node.0)
    }
}

// -- The selector-matching trait wall (D2): Stylo's real matcher over the arena DOM.
// Reuses Servo's `SelectorImpl` (interned atoms); our plain-`String` names bridge via
// deref-to-`str`. Pseudo-classes/elements, shadow DOM, `::part`, and custom state are
// not modelled yet (return `false`/`None`) — a documented, well-bounded first tranche.
mod selector_impl {
    use super::{prev_sibling, StyloElement};
    use selectors::attr::{AttrSelectorOperation, CaseSensitivity, NamespaceConstraint};
    use selectors::bloom::BloomFilter;
    use selectors::matching::{ElementSelectorFlags, MatchingContext};
    use selectors::{Element, OpaqueElement};
    use stylo::selector_parser::SelectorImpl;

    /// Which elements a `:disabled`/`:enabled`/`:required` selector may apply to at all.
    fn is_form_control(tag: &str) -> bool {
        matches!(
            tag,
            "input" | "select" | "textarea" | "button" | "fieldset" | "optgroup" | "option"
        )
    }

    /// Which elements `:read-write` can describe.
    fn is_editable(tag: &str) -> bool {
        matches!(tag, "input" | "textarea")
    }

    /// Compare `a` and `b` under the requested case sensitivity.
    fn eq_case(a: &str, b: &str, case: CaseSensitivity) -> bool {
        match case {
            CaseSensitivity::CaseSensitive => a == b,
            CaseSensitivity::AsciiCaseInsensitive => a.eq_ignore_ascii_case(b),
        }
    }

    impl<'a> Element for StyloElement<'a> {
        type Impl = SelectorImpl;

        fn opaque(&self) -> OpaqueElement {
            // A stable per-element identity for the duration of a (read-only) match:
            // the arena `Node`'s address (the Vec does not reallocate while matching).
            OpaqueElement::new(self.dom.node(self.node))
        }

        /// Stops at a shadow boundary, as selector matching requires: the host is reached only
        /// through `containing_shadow_host`, where just `:host` can match it.
        fn parent_element(&self) -> Option<Self> {
            if self.parent_node_is_shadow_root() {
                return None;
            }
            StyloElement::parent_element(self)
        }

        fn parent_node_is_shadow_root(&self) -> bool {
            self.dom
                .parent(self.node)
                .is_some_and(|p| self.dom.is_shadow_root(p))
        }

        fn containing_shadow_host(&self) -> Option<Self> {
            let shadow = self.dom.enclosing_shadow_root(self.node)?;
            let host = self.dom.shadow_host(shadow)?;
            Some(self.with(host))
        }

        fn is_pseudo_element(&self) -> bool {
            false
        }

        fn prev_sibling_element(&self) -> Option<Self> {
            self.prev_element_sibling()
        }

        fn next_sibling_element(&self) -> Option<Self> {
            self.next_element_sibling()
        }

        fn first_element_child(&self) -> Option<Self> {
            StyloElement::first_element_child(self)
        }

        fn is_html_element_in_html_document(&self) -> bool {
            true // the arena DOM models HTML documents
        }

        fn has_local_name(
            &self,
            name: &<SelectorImpl as ::selectors::SelectorImpl>::BorrowedLocalName,
        ) -> bool {
            self.tag() == &**name
        }

        fn has_namespace(
            &self,
            _ns: &<SelectorImpl as ::selectors::SelectorImpl>::BorrowedNamespaceUrl,
        ) -> bool {
            // Single (HTML) namespace: an explicit-namespace selector matches it.
            true
        }

        fn is_same_type(&self, other: &Self) -> bool {
            self.tag() == other.tag()
        }

        fn attr_matches(
            &self,
            _ns: &NamespaceConstraint<&stylo::Namespace>,
            local_name: &stylo::LocalName,
            operation: &AttrSelectorOperation<&stylo::values::AtomString>,
        ) -> bool {
            let value = self.attr(local_name);
            match operation {
                AttrSelectorOperation::Exists => value.is_some(),
                AttrSelectorOperation::WithValue { .. } => {
                    value.is_some_and(|v| operation.eval_str(v))
                }
            }
        }

        /// State pseudo-classes.
        ///
        /// This returned `false` for **every** pseudo-class, which is not a small omission: the
        /// "checkbox hack" — `#toggle:checked ~ .panel` — is how a large part of the web builds a
        /// menu, an accordion, a dropdown or a sidebar **without any JavaScript at all**. With
        /// `:checked` never matching, every one of those is stuck in its closed state forever.
        /// mdbook's sidebar is exactly this, so the navigation column of every mdbook site on the
        /// internet was translated off-screen and stayed there.
        ///
        /// The statically-determinable ones are answered from the DOM. The genuinely *dynamic* ones
        /// (`:hover`, `:active`, `:focus`) are answered `false`, which is the correct answer for a
        /// static render — a page is not being hovered when it is laid out — and is where the shell
        /// will later feed real state.
        fn match_non_ts_pseudo_class(
            &self,
            pc: &stylo::selector_parser::NonTSPseudoClass,
            _context: &mut MatchingContext<'_, SelectorImpl>,
        ) -> bool {
            use stylo::selector_parser::NonTSPseudoClass as P;
            let tag = self.dom.tag_name(self.node).unwrap_or("");
            let has = |a: &str| self.attr(a).is_some();
            match pc {
                // A checkbox/radio is checked; an <option> is selected. This is the one that
                // matters most: it is the CSS-only interactivity primitive.
                P::Checked => match tag {
                    "input" => has("checked"),
                    "option" => has("selected"),
                    _ => false,
                },
                // `:disabled` follows the control's *actual* disabledness — its own `disabled`
                // attribute OR an ancestor `<fieldset disabled>` (bulk-disable) — so the cascade
                // agrees with querySelector and the focus path. Was own-attribute-only, which left a
                // fieldset-disabled control un-greyed by `input:disabled { … }`.
                // ⚠ **THE SAME RULE, IN THE SECOND MATCHER.** `:popover-open` had to be taught to
                // BOTH selector engines — the minimal one behind `element.matches()`/`querySelector`
                // and this Stylo one behind the live cascade. A stylesheet rule and a script asking
                // the same question through different doors is the twin-drift this codebase keeps
                // finding; the gate asserts both entrances.
                P::PopoverOpen => has("data-manuk-popover-open"),
                P::Disabled => crate::is_disabled_control(self.dom, self.node),
                P::Enabled => {
                    is_form_control(tag) && !crate::is_disabled_control(self.dom, self.node)
                }
                P::Required => is_form_control(tag) && has("required"),
                P::Optional => is_form_control(tag) && !has("required"),
                // `:read-write` = an editable input/textarea OR a `contenteditable` host (t456's
                // editability, now visible to the cascade); `:read-only` is its exact complement.
                P::ReadWrite => {
                    (is_editable(tag) && !has("readonly"))
                        || crate::is_contenteditable(self.dom, self.node)
                }
                P::ReadOnly => {
                    !((is_editable(tag) && !has("readonly"))
                        || crate::is_contenteditable(self.dom, self.node))
                }
                // A link is an <a>/<area>/<link> WITH an href. Without one it is an anchor, not a
                // link, and `a:link` must not style it.
                P::Link | P::AnyLink => matches!(tag, "a" | "area" | "link") && has("href"),
                // We do not track visited history in the cascade — deliberately: `:visited` is the
                // web's oldest privacy leak, and every engine restricts it. Reporting "not visited"
                // is the safe answer and the one Chrome gives to `getComputedStyle`.
                P::Visited => false,
                P::PlaceholderShown => {
                    tag == "input"
                        && has("placeholder")
                        && self
                            .dom
                            .element(self.node)
                            .and_then(|e| e.attr("value"))
                            .is_none_or(str::is_empty)
                }
                // An <input> with no `checked`/`value` and a <form> with no invalid control are
                // "valid" by default; we do not run constraint validation, so say so honestly.
                P::Valid => true,
                P::Invalid | P::UserInvalid | P::InRange | P::OutOfRange => false,
                P::UserValid => false,
                P::Defined => true,
                P::Open => has("open"),
                P::Lang(range) => crate::lang_matches(self.dom, self.node, range),
                // `:hover` is fed by the shell (`Page::dispatch_hover_at` → `Dom::set_hovered`) and
                // matches the hovered element AND ALL ITS ANCESTORS — see `Dom::is_hovered` for why
                // the ancestor half is the entire hover-reveal-menu mechanism rather than a detail.
                P::Hover => self.dom.is_hovered(self.node),
                // Focus reaches the cascade from the shell's own focus tracking (tick 246). The
                // three are deliberately three different questions: `:focus` is the exact element,
                // `:focus-within` is it or any ancestor (the expanding search box), and
                // `:focus-visible` adds "…and the ring should be shown", which is false for a
                // mouse-clicked button.
                P::Focus => self.dom.is_focused(self.node),
                P::FocusWithin => self.dom.is_focus_within(self.node),
                P::FocusVisible => self.dom.is_focus_visible(self.node),
                // `:active` is fed by the shell's pointer press (`Page::set_active` →
                // `Dom::set_active`, `mousedown` sets it, `mouseup` clears it) and matches the
                // pressed element AND ALL ITS ANCESTORS — see `Dom::is_active`, the same
                // ancestor-inclusive rule as `:hover` (a press inside a card lights the card).
                P::Active => self.dom.is_active(self.node),
                _ => false,
            }
        }

        fn match_pseudo_element(
            &self,
            _pe: &stylo::selector_parser::PseudoElement,
            _context: &mut MatchingContext<'_, SelectorImpl>,
        ) -> bool {
            false
        }

        fn apply_selector_flags(&self, _flags: ElementSelectorFlags) {
            // Invalidation/nth-child bookkeeping — a no-op for one-shot matching.
        }

        fn is_link(&self) -> bool {
            matches!(self.tag(), "a" | "area" | "link") && self.attr("href").is_some()
        }

        fn is_html_slot_element(&self) -> bool {
            self.tag() == "slot"
        }

        fn has_id(&self, id: &stylo::values::AtomIdent, case: CaseSensitivity) -> bool {
            self.attr("id").is_some_and(|v| eq_case(v, id, case))
        }

        fn has_class(&self, name: &stylo::values::AtomIdent, case: CaseSensitivity) -> bool {
            let name: &str = name;
            self.dom
                .element(self.node)
                .map(|e| e.classes().any(|c| eq_case(c, name, case)))
                .unwrap_or(false)
        }

        fn assigned_slot(&self) -> Option<Self> {
            self.dom.assigned_slot(self.node).map(|s| self.with(s))
        }

        fn has_custom_state(&self, _name: &stylo::values::AtomIdent) -> bool {
            false
        }

        fn imported_part(
            &self,
            _name: &stylo::values::AtomIdent,
        ) -> Option<stylo::values::AtomIdent> {
            None
        }

        fn is_part(&self, _name: &stylo::values::AtomIdent) -> bool {
            false
        }

        fn is_empty(&self) -> bool {
            // No child elements and no non-whitespace text.
            self.dom.children(self.node).all(|c| {
                if self.dom.is_element(c) {
                    return false;
                }
                self.dom.text_content(c).trim().is_empty()
            })
        }

        fn is_root(&self) -> bool {
            // The root element (<html>) whose parent is the Document node.
            match self.dom.parent(self.node) {
                Some(p) => p == self.dom.root() && self.dom.is_element(self.node),
                None => false,
            }
        }

        fn add_element_unique_hashes(&self, _filter: &mut BloomFilter) -> bool {
            false // opt out of the ancestor bloom-filter fast path
        }
    }

    // Keep `prev_sibling` reachable from this module for the sibling walks above.
    #[allow(unused_imports)]
    use prev_sibling as _prev_sibling;
}

#[cfg(test)]
mod tests {
    use super::*;
    use stylo::invalidation::element::restyle_hints::RestyleHint;

    #[test]
    fn element_data_attaches_per_node_with_borrow_semantics() {
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        let p = dom.create_element("p");
        dom.append_child(dom.root(), body);
        dom.append_child(body, p);

        let mut store = ElementDataStore::new();
        assert!(store.is_empty());
        store.ensure(body);
        store.ensure(p);
        assert_eq!(store.len(), 2);

        // Mutate p's ElementData through the cell, read it back.
        {
            let mut d = store.borrow_mut(p).unwrap();
            d.hint.insert(RestyleHint::RESTYLE_SELF);
        }
        assert!(store
            .borrow(p)
            .unwrap()
            .hint
            .contains(RestyleHint::RESTYLE_SELF));
        // A node without a cell borrows to None.
        assert!(store.borrow(dom.root()).is_none());

        // The handle navigates the arena tree and reaches its ElementData.
        let el = StyloElement::new(&dom, p, &store);
        assert_eq!(el.parent_element().map(|e| e.node), Some(body));
        assert!(el.data().is_some());

        store.clear(p);
        assert!(store.borrow(p).is_none());
    }

    /// End-to-end proof: Stylo's *real* selector matcher (`selectors::matching::
    /// matches_selector`), driven by Servo's `SelectorImpl` and a Servo-parsed
    /// selector, runs over our arena DOM through the `selectors::Element` impl.
    #[test]
    fn stylo_selector_matcher_runs_over_arena_dom() {
        use selectors::context::{
            MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
            SelectorCaches,
        };
        use selectors::matching::matches_selector;
        use stylo::selector_parser::SelectorParser;
        use stylo::servo_arc::Arc as ServoArc;
        use stylo::stylesheets::UrlExtraData;

        // <body><div id="main" class="box wide"><a href="/x">hi</a></div><p></p></body>
        let mut dom = Dom::new();
        let body = dom.create_element("body");
        let div = dom.create_element("div");
        dom.set_attr(div, "id", "main");
        dom.set_attr(div, "class", "box wide");
        let a = dom.create_element("a");
        dom.set_attr(a, "href", "/x");
        let txt = dom.create_text("hi");
        let p = dom.create_element("p");
        dom.append_child(dom.root(), body);
        dom.append_child(body, div);
        dom.append_child(div, a);
        dom.append_child(a, txt);
        dom.append_child(body, p);

        let store = ElementDataStore::new();
        let url = ::url::Url::parse("about:manuk-match").unwrap();
        let url_data = UrlExtraData(ServoArc::new(url));

        // Match one selector string against one arena node, expecting `want`.
        let check = |sel: &str, node: NodeId, want: bool| {
            let list = SelectorParser::parse_author_origin_no_namespace(sel, &url_data).unwrap();
            let el = StyloElement::new(&dom, node, &store);
            let mut caches = SelectorCaches::default();
            let mut ctx = MatchingContext::new(
                MatchingMode::Normal,
                None,
                &mut caches,
                QuirksMode::NoQuirks,
                NeedsSelectorFlags::No,
                MatchingForInvalidation::No,
            );
            let got = list
                .slice()
                .iter()
                .any(|s| matches_selector(s, 0, None, &el, &mut ctx));
            assert_eq!(got, want, "selector {sel:?} on node {node:?}");
        };

        // Type, id, class, attribute, descendant, child, and negative cases.
        check("div", div, true);
        check("p", div, false);
        check("#main", div, true);
        check("#other", div, false);
        check(".box", div, true);
        check(".wide.box", div, true);
        check(".missing", div, false);
        check("div#main.box", div, true);
        check("a[href]", a, true);
        check("a[href=\"/x\"]", a, true);
        check("a[href=\"/y\"]", a, false);
        check("body div a", a, true); // descendant combinator walks parents
        check("div > a", a, true); // child combinator
        check("body > a", a, false); // a is not a direct child of body
        check("p:empty", p, true); // structural pseudo over the arena
        check("div:empty", div, false);
    }
}
