//! FL.H1.10 — `:lang()` never matched, in the cascade or in `querySelector`. maps.apple.com sets its
//! logo with `.mw-brand:lang(en-US) { background-image: … }`, so the logo did not paint.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html lang="en-US"><head><style>
  div { width: 10px; height: 10px }
  #exact:lang(en-US) { width: 20px }
  #prefix:lang(en) { width: 30px }
  #other:lang(fr) { width: 40px }
  #inherited div:lang(de-at) { width: 50px }
  #partial:lang(e) { width: 60px }
</style></head><body style="margin:0">
<div id="exact"></div><div id="prefix"></div><div id="other"></div>
<section id="inherited" lang="de-AT"><div></div></section>
<div id="partial"></div>
</body></html>"##;

#[test]
fn lang_matches_the_nearest_lang_attribute_by_prefix() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h110-lang.test/", &fonts, 800.0);
    let rects = page.node_rects();
    let q = |sel: &str| manuk_css::query_selector_all(page.dom(), page.dom().root(), sel);
    let width = |sel: &str| rects[&q(sel)[0]].width;
    assert_eq!(width("#exact"), 20.0, ":lang(en-US) on an inherited lang");
    assert_eq!(width("#prefix"), 30.0, ":lang(en) matches en-US");
    assert_eq!(width("#other"), 10.0, ":lang(fr) must not match");
    assert_eq!(
        width("#inherited div"),
        50.0,
        "the nearest lang attribute wins, ignoring case"
    );
    assert_eq!(width("#partial"), 10.0, ":lang(e) is not a subtag prefix");
    assert_eq!(q("div:lang(en)").len(), 4, "querySelector agrees");
}
