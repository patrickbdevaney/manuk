//! # W7.H5.4 — stacking contexts order the paint, and `::before`/`::after` boxes are painted
//!
//! The painter sorted the whole page by one flat layer number, so a `z-index: -1` backdrop sank
//! behind its own section, a nested `z-index: 100` escaped its `z-index: 1` parent, and `z-index`
//! on a flex item did nothing (irs.gov's banner, nasa.gov's hero text). And an out-of-flow
//! generated box was never laid out at all, so every scrim, badge, underline and icon the web draws
//! with a pseudo-element was missing. Each case was read off Chrome 145.0.7632.116.
//!
//! RED: `MANUK_FLAT_Z=1` (the old layer map) fails the negative-child, flex-item and both pseudo
//! cases; `MANUK_NO_ABS_PSEUDO=1` (the old "not painted") fails both pseudo cases. The nested-z and
//! no-content cases are controls, green either way.
use manuk_text::FontContext;

const W: u32 = 300;
const H: u32 = 120;
const GREEN: [u8; 3] = [0, 160, 0];
const RED: [u8; 3] = [160, 0, 0];
const BLUE: [u8; 3] = [0, 0, 160];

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
}

#[test]
fn a_negative_child_paints_over_its_own_contexts_background() {
    for ctx in [
        "position:relative;z-index:1",
        "isolation:isolate",
        "transform:translateX(0)",
        "position:sticky;top:0",
    ] {
        let s = Shot::of(
            &format!(
                ".c{{{ctx};width:200px;height:50px;background:#ddd}}
                 .n{{position:absolute;width:100px;height:50px;background:#00a000;z-index:-1}}
                 .t{{width:20px;height:20px;background:#a00000}}"
            ),
            "<div class=c><div class=n></div><div class=t></div></div>",
        );
        assert_eq!(
            s.at(60, 40),
            GREEN,
            "{ctx}: z-index:-1 is above the context's background"
        );
        assert_eq!(s.at(10, 10), RED, "{ctx}: and below its in-flow content");
        assert_eq!(
            s.at(150, 25),
            [221, 221, 221],
            "{ctx}: whose background is still drawn"
        );
    }
}

#[test]
fn a_nested_z_index_stays_inside_its_parent_context() {
    let s = Shot::of(
        ".a{position:relative;z-index:1;width:200px;height:50px}
         .a div{position:absolute;inset:0;background:#00a000;z-index:100}
         .b{position:relative;z-index:2;width:200px;height:30px;margin-top:-30px;background:#0000a0}",
        "<div class=a><div></div></div><div class=b></div>",
    );
    assert_eq!(s.at(50, 10), GREEN);
    assert_eq!(
        s.at(50, 40),
        BLUE,
        "z-index:2 beats the 100 nested in z-index:1"
    );
}

#[test]
fn z_index_orders_flex_items() {
    let s = Shot::of(
        ".f{display:flex}.f div{width:100px;height:50px;flex:none}
         .x{z-index:1;background:#00a000;margin-right:-50px}.y{background:#a00000}",
        "<div class=f><div class=x></div><div class=y></div></div>",
    );
    assert_eq!(
        s.at(75, 25),
        GREEN,
        "an unpositioned flex item honours z-index"
    );
    assert_eq!(s.at(120, 25), RED);
}

const HOST: &str = ".h{position:relative;width:200px;height:60px;background:#ddd}";

#[test]
fn an_out_of_flow_pseudo_is_painted_where_its_insets_put_it() {
    let s = Shot::of(
        &format!("{HOST}.h::before{{content:'';position:absolute;right:10px;bottom:5px;width:40px;height:20px;background:#00a000}}"),
        "<div class=h></div>",
    );
    assert_eq!(s.at(151, 36), GREEN, "top-left of [150,35 40x20]");
    assert_eq!(s.at(188, 53), GREEN, "bottom-right of it");
    assert_eq!(s.at(148, 45), [221, 221, 221]);
    assert_eq!(s.at(195, 45), [221, 221, 221]);
    // `inset` on all sides fills the padding box; the gradient is recovered for a pseudo too.
    let s = Shot::of(
        &format!("{HOST}.h::after{{content:'';position:absolute;inset:0;background:linear-gradient(#00a000,#00a000)}}"),
        "<div class=h></div>",
    );
    assert_eq!(s.at(2, 2), GREEN);
    assert_eq!(s.at(197, 57), GREEN);
    // Centring by transform, the icon idiom.
    let s = Shot::of(
        &format!("{HOST}.h::before{{content:'';position:absolute;left:50%;top:50%;width:20px;height:20px;transform:translate(-50%,-50%);background:#a00000}}"),
        "<div class=h></div>",
    );
    assert_eq!(s.at(92, 22), RED);
    assert_eq!(s.at(108, 38), RED);
    assert_eq!(s.at(112, 30), [221, 221, 221]);
}

#[test]
fn a_negative_pseudo_is_the_backdrop_and_overflow_clips_it() {
    let s = Shot::of(
        &format!("{HOST}.h{{z-index:0;overflow:hidden}}.t{{width:20px;height:20px;background:#a00000}}.h::before{{content:'';position:absolute;left:0;top:0;width:280px;height:60px;background:#00a000;z-index:-1}}"),
        "<div class=h><div class=t></div></div>",
    );
    assert_eq!(s.at(100, 30), GREEN, "over the host's background");
    assert_eq!(s.at(10, 10), RED, "under its content");
    assert_eq!(s.at(240, 30), [255, 255, 255], "cut by the host's overflow");
}

#[test]
fn a_pseudo_without_content_generates_nothing() {
    for extra in ["", "content:none;", "content:'';display:none;"] {
        let s = Shot::of(
            &format!("{HOST}.h::before{{{extra}position:absolute;inset:0;background:#00a000}}"),
            "<div class=h></div>",
        );
        assert_eq!(s.at(50, 30), [221, 221, 221], "{extra:?} must paint no box");
    }
}
