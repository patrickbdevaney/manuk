//! **G_HIDPI (W7.H6.2) — a 2x display gets a 2x surface and `devicePixelRatio == 2`.**
//!
//! The shell used to ignore `scale_factor`: on a 2x monitor every CSS px was 1 physical px, so the
//! page was drawn half-size and `devicePixelRatio` answered 1. The shell now lays out at
//! `user_zoom * dpr` and publishes the ratio; this pins the engine contract it relies on:
//! a 50x50 CSS px red box paints as a 100x100 physical-px square at ratio 2 (and 50x50 at 1),
//! and JS reads the ratio. One `#[test]` because the ratio is a process global.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  html, body { margin: 0; background: #fff }
  #b { width: 50px; height: 50px; background: rgb(255,0,0) }
</style></head><body><div id="b"></div><div id="out">js-off</div>
<script>document.getElementById('out').textContent = 'dpr=' + window.devicePixelRatio;</script>
</body></html>"##;

/// Width and height in physical px of the bounding box of pure-red pixels.
fn red_box(c: &manuk_paint::Canvas) -> (u32, u32) {
    let (w, px) = (c.width() as usize, c.rgba_bytes());
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
    for (i, p) in px.chunks_exact(4).enumerate() {
        if p[0] == 255 && p[1] == 0 && p[2] == 0 {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    ((x1 + 1 - x0) as u32, (y1 + 1 - y0) as u32)
}

fn render(dpr: f32) -> ((u32, u32), (u32, u32), String) {
    manuk_css::values::set_device_pixel_ratio(dpr);
    let fonts = FontContext::new();
    let (w, h) = ((400.0 * dpr) as u32, (300.0 * dpr) as u32);
    manuk_css::values::set_viewport(w as f32, h as f32);
    let mut page = manuk_page::Page::load(HTML, "https://hidpi.test/", &fonts, w as f32);
    page.relayout_zoomed(&fonts, w as f32, dpr);
    let canvas = page.paint(&fonts, w, h);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    (
        (canvas.width(), canvas.height()),
        red_box(&canvas),
        page.dom().text_content(out),
    )
}

#[test]
fn two_x_display_renders_two_x_surface_and_reports_dpr() {
    let (s1, b1, t1) = render(1.0);
    assert_eq!((s1, b1), ((400, 300), (50, 50)), "1x control");
    assert_eq!(t1, "dpr=1");
    let (s2, b2, t2) = render(2.0);
    assert_eq!(s2, (800, 600), "2x surface is 2x physical size");
    assert_eq!(
        b2,
        (100, 100),
        "a 50 CSS px box is 100 physical px at dpr 2"
    );
    assert_eq!(
        t2, "dpr=2",
        "window.devicePixelRatio reflects the host ratio"
    );
    manuk_css::values::set_device_pixel_ratio(1.0);
}
