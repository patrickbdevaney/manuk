//! **W7.H5.2 — a box's own text is clipped by its own `overflow`.**
//!
//! `overflow: hidden` clipped every descendant BOX, but the text runs a box lays out itself rode in
//! the box's own paint group, whose clip is the one it inherits from its ancestors. So bare text in
//! `<div style="overflow:hidden">` (and in an anonymous block inside one) painted in full: a truncated
//! title showed its whole tail, and the `.sr-only` / `.visually-hidden` idiom (an absolutely positioned
//! 1x1 box with `overflow: hidden`) put screen-reader labels on the page ("Main navigation" over
//! irs.gov's menu, "Read the announcement" ghosted over gitlab.com's hero, "Search video" over
//! vimeo's search field).
//!
//! ```text
//! #trunc  100x24 overflow:hidden, nowrap text   → ink INSIDE the box (vacuity guard), NONE right of it
//! #sr     abspos 1x1 overflow:hidden (sr-only)  → no ink at all in its band
//! #free   same text, overflow visible           → ink right of 100px (control: clipping is not global)
//! ```
//! Red with the fix off (`MANUK_NO_TEXT_OVERFLOW_CLIP=1`, the pre-fix path): #trunc and #sr paint.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
body{margin:0;background:#fff;font:20px sans-serif;color:#000}
#trunc{position:absolute;top:0;left:0;width:100px;height:24px;overflow:hidden;white-space:nowrap}
#sr{position:absolute;top:40px;left:0;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;white-space:nowrap;border:0}
#free{position:absolute;top:80px;left:0;width:100px;height:24px;white-space:nowrap}
</style></head><body>
<div id="trunc">AAAA-BBBB-CCCC-DDDD-EEEE</div>
<span id="sr">SCREEN READER ONLY LABEL</span>
<div id="free">AAAA-BBBB-CCCC-DDDD-EEEE</div>
</body></html>"##;

const W: u32 = 400;
const H: u32 = 120;

fn ink(b: &[u8], x0: u32, x1: u32, y0: u32, y1: u32) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * W + x) * 4) as usize;
            if b[i] < 128 && b[i + 1] < 128 && b[i + 2] < 128 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_box_s_own_text_is_clipped_by_its_own_overflow() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://w7h52.test/", &fonts, W as f32);
    let c = page.paint(&fonts, W, H);
    let b = c.rgba_bytes();
    let trunc_in = ink(b, 0, 100, 0, 24);
    let trunc_out = ink(b, 102, W, 0, 30);
    let sr = ink(b, 0, W, 30, 70);
    let free_out = ink(b, 102, W, 80, 110);
    eprintln!("trunc_in={trunc_in} trunc_out={trunc_out} sr={sr} free_out={free_out}");
    assert!(
        trunc_in > 50,
        "vacuity: the clipped box must still show its text ({trunc_in})"
    );
    assert!(
        free_out > 50,
        "control: unclipped overflow must still paint ({free_out})"
    );
    assert_eq!(trunc_out, 0, "overflow:hidden text painted past its box");
    assert_eq!(
        sr, 0,
        "a 1x1 overflow:hidden (sr-only) label painted on the page"
    );
}
