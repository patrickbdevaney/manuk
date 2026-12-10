//! # W7.H5.4 — rounded corners and text fields look like Chrome's
//!
//! The human view painted every border as four straight strips, so an outlined pill, a search box or
//! a card showed SQUARE corners over its rounded background; `border-radius: 50%` was dropped
//! entirely (square avatars); a hard inset ring (an outlined button) painted nothing; and a text
//! field taller than its line had its text against the top edge, the placeholder in the value's
//! colour. Each case below was read off Chrome 145.0.7632.116.
//!
//! RED: (a) `round_border` forced to `None` (engine/paint) → `a_border_follows_its_radius`;
//! (b) `border_radius_pct` forced to 0 (engine/css/src/stylo_map.rs) → `a_percentage_radius_*`;
//! (c) `is_text_field` dropped from the centring test or `shows_placeholder` from the colour
//! (engine/layout) → `a_placeholder_*`.
use manuk_text::FontContext;

const W: u32 = 240;
const H: u32 = 120;

fn paint(body: &str) -> Vec<[u8; 3]> {
    let html = format!(r##"<!doctype html><body style="margin:0;background:#fff">{body}</body>"##);
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html, "https://r.test/", &fonts, W as f32);
    let canvas = page.paint(&fonts, W, H);
    let px = canvas.rgba_bytes();
    (0..(W * H) as usize)
        .map(|i| [px[i * 4], px[i * 4 + 1], px[i * 4 + 2]])
        .collect()
}
fn at(p: &[[u8; 3]], x: u32, y: u32) -> [u8; 3] {
    p[(y * W + x) as usize]
}
const WHITE: [u8; 3] = [255, 255, 255];

#[test]
fn a_border_follows_its_radius() {
    let p = paint(
        r#"<div style="box-sizing:border-box;width:200px;height:80px;border:4px solid #00f;border-radius:40px"></div>"#,
    );
    assert_eq!(at(&p, 1, 1), WHITE, "the corner is outside the curve");
    assert_eq!(at(&p, 198, 78), WHITE, "and so is the opposite one");
    assert_eq!(at(&p, 100, 2), [0, 0, 255], "the top edge is drawn");
    assert_eq!(at(&p, 2, 40), [0, 0, 255], "the left edge is drawn");
    assert_eq!(at(&p, 13, 13), [0, 0, 255], "the arc itself is drawn");
    assert_eq!(at(&p, 100, 40), WHITE, "the frame is hollow");
    // CONTROL: no radius keeps a square corner.
    let p = paint(
        r#"<div style="box-sizing:border-box;width:200px;height:80px;border:4px solid #00f"></div>"#,
    );
    assert_eq!(at(&p, 1, 1), [0, 0, 255]);
}

#[test]
fn a_one_sided_border_paints_only_its_side() {
    let p = paint(
        r#"<div style="width:200px;height:60px;border-radius:20px;border-bottom:4px solid #00f"></div>"#,
    );
    assert_eq!(at(&p, 100, 62), [0, 0, 255], "the bottom edge is drawn");
    for y in 0..30 {
        for x in 0..210 {
            assert_eq!(
                at(&p, x, y),
                WHITE,
                "ink at ({x},{y}) on a side with no border"
            );
        }
    }
}

#[test]
fn a_percentage_radius_rounds_a_box_and_an_inset_ring_is_drawn() {
    let p =
        paint(r#"<div style="width:80px;height:80px;border-radius:50%;background:#f00"></div>"#);
    assert_eq!(at(&p, 3, 3), WHITE, "a 50% radius is a circle");
    assert_eq!(at(&p, 40, 40), [255, 0, 0]);
    let p = paint(r#"<div style="width:80px;height:80px;box-shadow:inset 0 0 0 3px #f00"></div>"#);
    assert_eq!(at(&p, 1, 40), [255, 0, 0], "the inset ring is drawn");
    assert_eq!(at(&p, 40, 40), WHITE, "and is hollow");
}

/// Vertical centre of the ink and its darkest channel value.
fn ink(p: &[[u8; 3]]) -> (f32, u8) {
    let (mut lo, mut hi, mut dark) = (u32::MAX, 0, 255);
    for y in 0..H {
        for x in 0..W {
            let v = at(p, x, y)[0];
            if v < 200 {
                lo = lo.min(y);
                hi = hi.max(y);
                dark = dark.min(v);
            }
        }
    }
    assert!(lo != u32::MAX, "nothing painted");
    ((lo + hi) as f32 / 2.0, dark)
}

#[test]
fn a_placeholder_is_grey_and_mid_height() {
    let field = |attr: &str| {
        paint(&format!(
            r#"<input {attr} style="display:block;box-sizing:border-box;width:200px;height:100px;border:0;padding:0;color:#000;font:20px sans-serif">"#
        ))
    };
    let (mid, dark) = ink(&field(r#"placeholder="XXXX""#));
    assert!(
        (mid - 50.0).abs() <= 6.0,
        "placeholder ink centre {mid}, want ~50 of 100"
    );
    assert!(
        (100..=130).contains(&dark),
        "placeholder ink {dark}, want Chrome's 117 grey"
    );
    let (mid, dark) = ink(&field(r#"value="XXXX" placeholder="y""#));
    assert!(
        (mid - 50.0).abs() <= 6.0,
        "value ink centre {mid}, want ~50 of 100"
    );
    assert!(
        dark < 60,
        "a typed value keeps the field's own colour, got {dark}"
    );
}
