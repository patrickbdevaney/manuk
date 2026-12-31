//! FL.H1.6.c — a form control at `display: inline` is still an atomic box. pypi.org sets
//! `display: inline` on its search field; the field painted nothing and took no room.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><body style="margin:0">
<div><input id="t" style="display:inline;width:300px;height:50px;box-sizing:border-box"></div>
<div><textarea id="a" style="display:inline;width:200px;height:40px;box-sizing:border-box"></textarea></div>
<div><select id="s" style="display:inline;width:120px;height:30px;box-sizing:border-box"><option>x</option></select></div>
<div><button id="b" style="display:inline;width:90px;height:30px;box-sizing:border-box">go</button></div>
</body>"##;

#[test]
fn an_inline_form_control_keeps_its_box() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h16c.test/", &fonts, 800.0);
    let rects = page.node_rects();
    for (sel, w, h) in [
        ("#t", 300.0, 50.0),
        ("#a", 200.0, 40.0),
        ("#s", 120.0, 30.0),
        ("#b", 90.0, 30.0),
    ] {
        let n = manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0];
        let r = rects.get(&n).unwrap_or_else(|| panic!("{sel} has no box"));
        assert_eq!((r.width, r.height), (w, h), "{sel}");
    }
    // pypi.org's web font: `font-family:Source Sans\ 3` in `@font-face` must register as the name
    // the `font-family` property computes, or the face is never used.
    let sheet =
        manuk_css::Stylesheet::parse(r"@font-face{font-family:Source Sans\ 3;src:url(a.woff2)}");
    assert_eq!(sheet.font_faces()[0].family, "source sans 3");
    // pypi.org's donation banner: a transition started from `requestAnimationFrame` is shown at its
    // end by a one-shot paint.
    let mut slide = manuk_page::Page::load(SLIDE, "https://fl-h16c-slide.test/", &fonts, 800.0);
    slide.show_finished_animations(&fonts, 800.0);
    let n = manuk_css::query_selector_all(slide.dom(), slide.dom().root(), "#d")[0];
    assert_eq!(
        slide.node_rects()[&n].x,
        0.0,
        "the slide-in is still at its first frame"
    );
    let centred = manuk_page::Page::load(CENTRED, "https://fl-h16c-mid.test/", &fonts, 800.0);
    let n = manuk_css::query_selector_all(centred.dom(), centred.dom().root(), "#c")[0];
    assert_eq!(
        centred.node_rects()[&n].x,
        300.0,
        "max-width did not centre"
    );
    let art = manuk_page::Page::load(SHADOW_SVG, "https://fl-h16c-svg.test/", &fonts, 800.0);
    let canvas = art.paint(&fonts, 40, 40);
    let px = &canvas.rgba_bytes()[(5 * 40 + 5) * 4..][..3];
    assert_eq!(px, [255, 0, 0], "the shadow tree's svg did not paint");
    let logo = manuk_page::Page::load(CSS_FILL, "https://fl-h16c-fill.test/", &fonts, 800.0);
    let canvas = logo.paint(&fonts, 40, 40);
    let px = |x: usize| canvas.rgba_bytes()[(5 * 40 + x) * 4..][..3].to_vec();
    assert_eq!(px(5), [255, 0, 0], "the sheet's fill did not reach the svg");
    assert_eq!(
        px(15),
        [0, 0, 255],
        "a sheet's fill must beat the attribute"
    );
}

// Both insets, `max-width`, auto margins: centred (Chrome 145: x = 300 in an 800px window).
const CENTRED: &str = r##"<!doctype html><body style="margin:0">
<div id="c" style="position:fixed;left:16px;right:16px;bottom:16px;max-width:200px;margin:0 auto;height:20px"></div>
</body>"##;

// An `<svg>` written into a shadow root is decoded and painted.
const SHADOW_SVG: &str = r##"<!doctype html><body style="margin:0"><div id="h"></div><script>
  document.getElementById('h').attachShadow({mode:'open'}).innerHTML =
    '<svg width="20" height="20" viewBox="0 0 20 20"><rect width="20" height="20" fill="#f00"/></svg>';
</script></body>"##;

// fastmail.com's wordmark: `fill: var(--x)` from a style rule, on the `<svg>` and over a path's
// presentation attribute.
const CSS_FILL: &str = r##"<!doctype html><style>
  body { margin:0; --c:#f00 } svg { display:block } .logo { fill: var(--c) } .p { fill:#00f }
</style><body><svg class="logo" width="20" height="10" viewBox="0 0 20 10">
<rect width="10" height="10"/><rect class="p" x="10" width="10" height="10" fill="#0f0"/></svg></body>"##;

const SLIDE: &str = r##"<!doctype html><body style="margin:0"><style>
  #d { width:10px; height:10px; position:absolute; top:0; left:500px; transition:left 0.3s }
  #d.shown { left:0 }
</style><div id="d"></div><script>
  requestAnimationFrame(() => requestAnimationFrame(() =>
    document.getElementById('d').classList.add('shown')));
</script></body>"##;
