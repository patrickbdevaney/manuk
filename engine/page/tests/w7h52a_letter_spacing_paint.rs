//! # W7.H5.2.a — `letter-spacing` is PAINTED, not only measured
//!
//! gitlab.com / vimeo.com / proton.me/mail set `letter-spacing:-.02em` on their headings; the human
//! view showed `Agenticsoftwareengineeringfor`. Layout widened (narrowed) the run and moved each next
//! word by the tracking, but the page-text painter drew every glyph at its UNTRACKED pen position,
//! so the glyphs inside a word did not tighten while the next word did: the spaces absorbed the whole
//! difference. Measured here as ink extent of `IIII IIII` (sans-serif 24px, 9 characters, 8 tracking
//! steps between first and last ink), with and without `letter-spacing:10px`:
//! the extent must grow by 80px (= 8 × 10), not by 50 (only the space moved).
//!
//! RED: delete the `style.letter_spacing * gi` term in `CpuPainter::draw_text` (engine/paint) → the
//! delta reads ~10 on the wrapping path and 0 on the `pre` path.
use manuk_text::FontContext;

fn ink_extent(ls: &str, ws: &str) -> (usize, usize) {
    let html = format!(
        r##"<!doctype html><body style="margin:0;background:#fff"><p style="margin:0;padding:10px 20px;font:24px sans-serif;color:#000;white-space:{ws};letter-spacing:{ls}">IIII IIII</p></body>"##
    );
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html, "https://ls.test/", &fonts, 400.0);
    let canvas = page.paint(&fonts, 400, 60);
    let px = canvas.rgba_bytes();
    let (mut lo, mut hi) = (usize::MAX, 0usize);
    for y in 0..60 {
        for x in 0..400 {
            if px[(y * 400 + x) * 4] < 128 {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
    }
    assert!(lo != usize::MAX, "nothing painted");
    (lo, hi)
}

#[test]
fn letter_spacing_moves_painted_glyphs_inside_a_word() {
    for ws in ["normal", "pre"] {
        let (l0, h0) = ink_extent("0", ws);
        let (l1, h1) = ink_extent("10px", ws);
        let delta = (h1 - l1) as i32 - (h0 - l0) as i32;
        assert!(
            (delta - 80).abs() <= 3,
            "W7.H5.2.a: white-space:{ws}: ink extent of `IIII IIII` grew by {delta}px under \
             letter-spacing:10px, expected 80 (8 steps) — glyphs are drawn untracked"
        );
    }
}
