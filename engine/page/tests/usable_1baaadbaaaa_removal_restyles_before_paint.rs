//! **USABLE.1.b.a.a.a.d.b.a.a.a.a — a style source removed after the last cascade must restyle before paint.**
//!
//! apnews.com blanked intermittently: BlueConic's anti-flicker `<style>html>body{opacity:0}</style>` is
//! removed by a timer AFTER the last stylesheet pass. The tree did not grow, so `relayout` laid out the
//! stale cascade and the page painted at body opacity 0 (1 colour). The removal here happens after the
//! load's own passes, then the host relayouts and paints exactly as the shell does.
//!
//! RED on the old code: the `relayout` below keeps body opacity 0 and paints one colour.
//! One `#[test]` only: the SpiderMonkey runtime is bound to the first thread that creates it.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style id="cover">html>body{opacity:0}</style>
<style>body{margin:0}#a{background:#c00;height:80px}#b{background:#06c;height:80px}p{color:#0a0}</style>
</head><body><div id="a">red</div><div id="b">blue</div><p>some green text here</p></body></html>"##;

fn colours(c: &manuk_paint::Canvas) -> usize {
    let mut s = std::collections::HashSet::new();
    for px in c.rgba_bytes().chunks_exact(4) {
        s.insert([px[0], px[1], px[2]]);
    }
    s.len()
}

#[test]
fn removed_cover_style_is_restyled_before_paint() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 800.0);
    let before = colours(&page.paint(&fonts, 800, 600));
    assert!(
        before <= 1,
        "precondition: the cover hides the page ({before} colours)"
    );
    // The script's removal, after the last stylesheet pass.
    let dom = page.dom_mut();
    let root = dom.root();
    let cover = manuk_css::query_selector_all(dom, root, "#cover")[0];
    dom.detach(cover);
    page.relayout(&fonts, 800.0);
    let after = colours(&page.paint(&fonts, 800, 600));
    assert!(
        after > 1,
        "stale cascade painted: {after} colour(s) after the cover was removed"
    );
}
