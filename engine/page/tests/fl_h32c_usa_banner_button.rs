//! FL.H3.2.c — usa.gov banner button text: mobile-first `position:absolute;left:-999em` is
//! overridden by `@media all and (min-width:40em){position:static;display:inline}`.
//! Chrome 145 (0.0.7632.116) at 1200px: the span sits at x=0 of its button, not -12787.
use manuk_text::FontContext;

fn x_of(page: &manuk_page::Page, sel: &str) -> f32 {
    let dom = page.dom();
    let n = manuk_css::query_selector_all(dom, dom.root(), sel)[0];
    page.node_rects()[&n].x
}

#[test]
fn media_static_override_cancels_offcanvas_offset() {
    const HTML: &str = r#"<!doctype html><style>
      body{margin:0}
      .b{position:relative;display:inline-flex;align-items:center}
      .t{position:absolute;left:-999em;right:auto}
      @media all and (min-width:40em){.t{position:static;display:inline}}
    </style><button class="b"><span id="s" class="t">Here is how</span></button>"#;
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 1200.0);
    assert!(x_of(&page, "#s") > -1.0, "x={}", x_of(&page, "#s"));
}
