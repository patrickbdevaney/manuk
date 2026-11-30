//! **G_H7_SCROLL_CULL — culling off-screen paint items never changes a pixel.**
//!
//! W7.H7 skips display items (and whole groups) that lie wholly outside the viewport. The claim that
//! makes that safe: the same scrolled paint with the cull off is byte-identical. Shadows, gradients, rounded overflow-clipped cards
//! and text straddling the viewport edge are all in the page; any too-eager cull shows as a
//! missing edge-bleed row.
use manuk_text::FontContext;

fn html() -> String {
    let mut s = String::from(
        "<!doctype html><body style='margin:0;font:16px sans-serif'><style>.c{margin:10px;padding:12px;border-radius:14px;box-shadow:0 6px 18px rgba(0,0,0,.35);width:300px;height:120px;overflow:hidden;background:linear-gradient(#8cf,#fc8)}</style>",
    );
    for i in 0..40 {
        s.push_str(&format!(
            "<div class=c><h3>card {i}</h3><p>lorem ipsum dolor sit amet</p><u>under</u></div>"
        ));
    }
    s
}

#[test]
fn culling_offscreen_items_never_changes_a_pixel() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html(), "https://h7.test/", &fonts, 400.0);
    let (w, vh) = (400u32, 300u32);
    let mut bad = 0;
    for &y in &[0u32, 37, 118, 250, 601, 777, 1313, 2200, 3001] {
        manuk_paint::set_viewport_cull(true);
        let culled = page.paint_scrolled(&fonts, w, vh, y as f32);
        manuk_paint::set_viewport_cull(false);
        let full = page.paint_scrolled(&fonts, w, vh, y as f32);
        manuk_paint::set_viewport_cull(true);
        if culled.rgba_bytes() != full.rgba_bytes() {
            bad += 1;
            eprintln!("DIFF y={y}");
        }
    }
    assert_eq!(
        bad, 0,
        "{bad} scroll offsets paint differently with the cull on"
    );
}
