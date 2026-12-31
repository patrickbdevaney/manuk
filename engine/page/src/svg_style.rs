//! FL.H1.2.a: resolve CSS `var()` and `color` in inline `<svg>` markup before usvg reads it.
//!
//! The raster path hands usvg ONE serialised `<svg>`, with none of the page's cascade. So
//! `fill="var(--icon, currentColor)"`, `style="fill:var(--x)"` and `style="color:currentColor"`
//! reached usvg as text it cannot parse, and it painted black or nothing. Here the values are
//! substituted from each element's computed style; a `var()` with neither a value nor a fallback
//! drops the declaration (CSS "invalid at computed-value time": the inherited value applies).

use manuk_css::css_vars::resolve_vars;
use manuk_css::{ComputedStyle, Rgba, StyleMap};
use manuk_dom::{Dom, NodeData, NodeId};

/// Whether this markup depends on the cascade. Markup that does not is handed to usvg untouched.
pub(crate) fn needs_style(markup: &str) -> bool {
    markup.contains("var(")
        || markup
            .as_bytes()
            .windows(12)
            .any(|w| w.eq_ignore_ascii_case(b"currentcolor"))
}

/// Whether a style rule sets `fill` on the `<svg>` at `root` or anything inside it: usvg never sees
/// the page's sheets, so such markup needs [`serialize`] too.
pub(crate) fn has_css_fill(dom: &Dom, styles: &StyleMap, root: NodeId) -> bool {
    std::iter::once(root)
        .chain(dom.descendants(root))
        .any(|n| styles.get(&n).is_some_and(|s| s.svg_fill.is_some()))
}

/// Serialise the `<svg>` at `root` with its cascade-dependent values resolved.
pub(crate) fn serialize(dom: &Dom, styles: &StyleMap, root: NodeId) -> String {
    let inherited = std::iter::successors(Some(root), |&n| dom.parent(n))
        .find_map(|n| styles.get(&n))
        .map(|s| &**s);
    let mut out = String::new();
    element(dom, styles, root, inherited, None, &mut out);
    out
}

/// Resolve the `var()`s of text appended outside the tree walk (the injected `<use>` definitions).
pub(crate) fn resolve_text(dom: &Dom, styles: &StyleMap, root: NodeId, text: String) -> String {
    let props = styles.get(&root).map(|s| &s.custom_properties);
    match props.and_then(|p| resolve_vars(&text, p, 0)) {
        Some(resolved) => resolved,
        None => text,
    }
}

fn element(
    dom: &Dom,
    styles: &StyleMap,
    node: NodeId,
    style: Option<&ComputedStyle>,
    parent_color: Option<Rgba>,
    out: &mut String,
) {
    let NodeData::Element(el) = dom.data(node) else {
        return;
    };
    let is_root = parent_color.is_none();
    // The element's OWN declaration (never the inherited fallback `style`).
    let css_fill = styles.get(&node).and_then(|s| s.svg_fill.as_deref());
    let color = style.map_or(Rgba::BLACK, |s| s.color);
    let has_color_attr = el
        .attrs
        .iter()
        .any(|a| &*a.name == "color" && !needs_style(&a.value));
    // usvg resolves `currentColor` against the `color` it can see, so state the computed one where
    // the cascade set it: on the root, and on every element whose colour differs from its parent's.
    let inject = match parent_color {
        None => !has_color_attr,
        Some(p) => p != color,
    };
    let props: &[_] = style.map_or(&[], |s| &s.custom_properties);
    let resolve = |v: &str| -> Option<String> {
        let v = if v.contains("var(") {
            resolve_vars(v, props, 0).filter(|r| !r.trim().is_empty())?
        } else {
            v.to_string()
        };
        // CSS keywords are ASCII case-insensitive; usvg knows only this spelling.
        Some(if v.trim().eq_ignore_ascii_case("currentcolor") {
            "currentColor".to_string()
        } else {
            v
        })
    };

    out.push('<');
    out.push_str(&el.name);
    if is_root && !el.attrs.iter().any(|a| &*a.name == "xmlns") {
        out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    // A style rule beats a presentation attribute and loses to `style=""`: it goes first in `style`.
    let fill_decl = css_fill.and_then(resolve).map(|v| format!("fill:{v};"));
    let mut styled_attr = false;
    for attr in &el.attrs {
        let name: &str = &attr.name;
        let value = match name {
            "color" if inject || needs_style(&attr.value) => continue,
            "style" => {
                styled_attr = true;
                let own = declarations(&attr.value, &resolve);
                Some(format!("{}{own}", fill_decl.as_deref().unwrap_or("")))
            }
            _ => resolve(&attr.value),
        };
        let Some(value) = value else { continue };
        push_attr(name, &value, out);
    }
    if let Some(decl) = fill_decl.as_deref().filter(|_| !styled_attr) {
        push_attr("style", decl, out);
    }
    if inject {
        let Rgba { r, g, b, a } = color;
        let value = format!("rgba({r},{g},{b},{})", f32::from(a) / 255.0);
        push_attr("color", &value, out);
    }
    out.push('>');
    let is_css = &*el.name == "style";
    for child in dom.children(node) {
        match dom.data(child) {
            NodeData::Element(_) => {
                let cs = styles.get(&child).map(|s| &**s).or(style);
                element(dom, styles, child, cs, Some(color), out);
            }
            NodeData::Text(t) => {
                let text = if is_css { resolve(t) } else { None };
                push_escaped(text.as_deref().unwrap_or(t), out);
            }
            _ => {}
        }
    }
    out.push_str("</");
    out.push_str(&el.name);
    out.push('>');
}

/// A `style` attribute with its `var()`s resolved. `color` and custom properties are removed: the
/// computed colour is stated as an attribute, and custom properties are already substituted.
fn declarations(css: &str, resolve: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let (mut depth, mut quote, mut start) = (0u32, None, 0);
    for (i, c) in css.char_indices().chain([(css.len(), ';')]) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) if i < css.len() => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (_, ';') if depth == 0 || i == css.len() => {
                if let Some((prop, value)) = css[start..i].split_once(':') {
                    let prop = prop.trim();
                    if !prop.starts_with("--") && !prop.eq_ignore_ascii_case("color") {
                        if let Some(value) = resolve(value) {
                            out.push_str(prop);
                            out.push(':');
                            out.push_str(value.trim());
                            out.push(';');
                        }
                    }
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn push_attr(name: &str, value: &str, out: &mut String) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    push_escaped(value, out);
    out.push('"');
}

fn push_escaped(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}
