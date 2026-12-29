//! FL.H1.6 — `var()` in a background paints. fastmail.com's dark hero is
//! `background-image: var(--gradient-dark)`; it painted nothing, leaving white text on white.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  :root { --a:#0067b9; --b:#243959; --hero:linear-gradient(90deg, var(--a) 0.15%, var(--b) 54.6%) }
  div { width:10px; height:10px }
  #whole { background-image: var(--hero) }
  #stops { background-image: linear-gradient(90deg, var(--a), var(--b)) }
  #short { background: var(--hero) no-repeat }
  #fallback { background-image: var(--absent, linear-gradient(90deg, var(--a), var(--b))) }
  #gen::before { content:""; display:block; width:10px; height:10px; background-image: var(--hero) }
  #later { background-image: var(--hero) } #later { background-image: none }
  #invalid { background-image: var(--absent) }
</style></head><body>
<div id="whole"></div><div id="stops"></div><div id="short"></div><div id="fallback"></div>
<div id="gen"></div><div id="later"></div><div id="invalid"></div>
</body></html>"##;

#[test]
fn a_var_background_is_resolved() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h16-var.test/", &fonts, 800.0);
    let style = |sel: &str| {
        page.styles_of(manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0])
            .expect("style")
            .clone()
    };
    for sel in ["#whole", "#stops", "#short", "#fallback"] {
        assert_eq!(
            style(sel).background_images.len(),
            1,
            "{sel} paints nothing"
        );
    }
    let gen = style("#gen").before.clone().expect("::before");
    assert_eq!(gen.background_images.len(), 1, "::before paints nothing");
    assert!(
        style("#later").background_images.is_empty(),
        "a later `none` lost"
    );
    assert!(style("#invalid").background_images.is_empty());
}
