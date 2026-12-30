//! FL.H1.10.a — an outer `box-shadow` is drawn only OUTSIDE the border box (CSS Backgrounds §7.1.1).
//! MDN's table-of-contents links carry `box-shadow: -2px 0 0 <color>` and no background; painting the
//! whole offset rect under them turned every link into a grey block.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body style="margin:0;background:#fff">
<div style="position:absolute;left:10px;top:10px;width:100px;height:40px;box-shadow:-4px 0 0 #ff0000"></div>
<div style="position:absolute;left:200px;top:10px;width:100px;height:40px;box-shadow:0 0 10px 2px #000000"></div>
</body></html>"##;

#[test]
fn an_outer_box_shadow_does_not_paint_inside_a_transparent_box() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h110a-shadow.test/", &fonts, 800.0);
    let canvas = page.paint(&fonts, 800, 100);
    let rgba = canvas.rgba_bytes();
    let px = |x: u32, y: u32| {
        let i = ((y * 800 + x) * 4) as usize;
        (rgba[i], rgba[i + 1], rgba[i + 2])
    };
    assert_eq!(
        px(60, 30),
        (255, 255, 255),
        "hard shadow painted inside the box"
    );
    assert_eq!(
        px(7, 30),
        (255, 0, 0),
        "the offset strip outside the box is the shadow"
    );
    assert_eq!(
        px(250, 30),
        (255, 255, 255),
        "soft shadow painted inside the box"
    );
    assert!(
        px(197, 30).0 < 230,
        "soft shadow is missing outside the box: {:?}",
        px(197, 30)
    );
}
