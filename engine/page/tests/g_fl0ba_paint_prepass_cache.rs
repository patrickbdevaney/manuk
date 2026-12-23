//! **G_FL0BA_PAINT_PREPASS_CACHE — the cached paint pre-pass (stacking layers + overflow clip map) never changes a pixel.**
//!
//! FL.0.b.a cached the per-frame `paint_layers` + `clip_map` (12 ms of an apnews scrolled frame). The claim that makes
//! that safe: (1) scrolling the same page with the cache on and off is byte-identical; (2) after the DOM moves a
//! clip box the next paint equals a freshly loaded page of the changed document (a stale cache would still clip to
//! the old box). `MANUK_PAINT_PREPASS_CACHE_MUTATE=stale` pins the key and must turn (2) red.
use manuk_text::FontContext;

fn html(clip_h: u32) -> String {
    let mut s = format!(
        "<!doctype html><body style='margin:0;font:16px sans-serif'><div id=c style='overflow:hidden;height:{clip_h}px;width:300px;background:#cde'>"
    );
    for i in 0..30 {
        s.push_str(&format!(
            "<p style='margin:4px;background:#fc8'>row {i} lorem ipsum</p>"
        ));
    }
    s.push_str(
        "</div><div style='position:relative;z-index:3;height:80px;background:#8c8'>top</div>",
    );
    s
}

fn paint(p: &manuk_page::Page, f: &FontContext, y: f32) -> Vec<u8> {
    p.paint_scrolled(f, 400, 300, y).rgba_bytes().to_vec()
}

#[test]
fn cache_on_equals_cache_off_across_scrolls() {
    let f = FontContext::new();
    let p = manuk_page::Page::load(&html(200), "https://fl0ba.test/", &f, 400.0);
    for &y in &[0.0f32, 40.0, 130.0, 410.0] {
        std::env::remove_var("MANUK_NO_PAINT_PREPASS_CACHE");
        let on = paint(&p, &f, y);
        let on2 = paint(&p, &f, y);
        std::env::set_var("MANUK_NO_PAINT_PREPASS_CACHE", "1");
        let off = paint(&p, &f, y);
        std::env::remove_var("MANUK_NO_PAINT_PREPASS_CACHE");
        assert!(on == off && on2 == off, "cache changed pixels at y={y}");
    }
}

#[test]
fn a_dom_change_invalidates_the_cached_clip_map() {
    let f = FontContext::new();
    let mut p = manuk_page::Page::load(&html(200), "https://fl0ba.test/", &f, 400.0);
    let before = paint(&p, &f, 0.0); // fills the cache
    let c = p.dom().get_element_by_id(p.dom().root(), "c").unwrap();
    p.dom_mut().set_attr(
        c,
        "style",
        "overflow:hidden;height:60px;width:300px;background:#cde",
    );
    p.relayout_incremental(&f, 400.0);
    let after = paint(&p, &f, 0.0);
    let fresh = paint(
        &manuk_page::Page::load(&html(60), "https://fl0ba.test/", &f, 400.0),
        &f,
        0.0,
    );
    assert_ne!(
        before, after,
        "the script change did not reach the paint at all"
    );
    assert!(
        after == fresh,
        "stale pre-pass: repaint differs from a fresh load of the changed page"
    );
}
