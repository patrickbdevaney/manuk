//! # W7.H5.4.a — an in-flow decorated `::before`/`::after` paints its own box
//!
//! An `inline-block` icon and a `display:block` bar took their space but painted no background.
use manuk_text::FontContext;

const W: u32 = 300;
const H: u32 = 120;
const RED: [u8; 3] = [160, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

struct Shot(Vec<u8>);
impl Shot {
    fn of(css: &str, body: &str) -> Shot {
        let html = format!(
            "<!doctype html><style>body{{margin:0;background:#fff}}{css}</style><body>{body}</body>"
        );
        let fonts = FontContext::new();
        let page = manuk_page::Page::load(&html, "https://z.test/", &fonts, W as f32);
        Shot(page.paint(&fonts, W, H).rgba_bytes().to_vec())
    }
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * W + x) * 4) as usize;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }
    fn red_bbox(&self) -> Option<(u32, u32, u32, u32)> {
        let mut r: Option<(u32, u32, u32, u32)> = None;
        for y in 0..H {
            for x in 0..W {
                if self.at(x, y) == RED {
                    r = Some(match r {
                        None => (x, y, x, y),
                        Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
                    });
                }
            }
        }
        r
    }
}

#[test]
fn an_inline_block_before_paints_its_background() {
    let s = Shot::of(
        ".h{width:200px}.h::before{content:'';display:inline-block;width:20px;height:20px;background:#a00000}",
        "<div class=h>hello</div>",
    );
    let (x0, _, x1, _) = s.red_bbox().expect("red icon painted");
    assert_eq!((x0, x1), (0, 19), "20px wide at the line start");
    assert_eq!(s.at(30, 5), WHITE);
}

#[test]
fn a_block_after_bar_paints_its_background() {
    let s = Shot::of(
        ".h{width:200px;height:50px}.h::after{content:'';display:block;width:100px;height:6px;background:#a00000}",
        "<div class=h>hi</div>",
    );
    let (x0, y0, x1, y1) = s.red_bbox().expect("red bar painted");
    assert_eq!((x0, x1), (0, 99));
    assert_eq!(y1 - y0 + 1, 6);
}

#[test]
fn an_inline_block_after_paints_after_the_text() {
    let s = Shot::of(
        ".h{width:200px}.h::after{content:'';display:inline-block;width:10px;height:10px;margin-left:5px;border:2px solid #a00000}",
        "<div class=h>hello</div>",
    );
    assert!(s.red_bbox().is_some(), "border painted");
}
