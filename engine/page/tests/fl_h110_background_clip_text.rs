//! FL.H1.10 — `background-clip: text`. office.com's headline is a gradient clipped to its glyphs
//! with a transparent `color`; painting the gradient as a box covered the headline in black.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  h1 { font-size: 48px; color: transparent; -webkit-background-clip: text; background-clip: text;
       background-image: linear-gradient(#000, #000); }
  #plain { background-color: #0000ff; }
</style></head><body style="margin:0;background:#fff">
<h1 id="h" style="margin:0;height:100px;width:600px">Work <i>smarter</i></h1>
<div id="plain" style="height:20px;width:600px"></div>
</body></html>"##;

#[test]
fn a_background_clipped_to_text_paints_glyphs_not_a_box() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h110-clip.test/", &fonts, 800.0);
    let canvas = page.paint(&fonts, 800, 200);
    let rgba = canvas.rgba_bytes();
    let px = |x: u32, y: u32| {
        let i = ((y * 800 + x) * 4) as usize;
        (rgba[i], rgba[i + 1], rgba[i + 2])
    };
    // Right of the text, inside the h1: page white, not the black gradient.
    assert_eq!(
        px(590, 90),
        (255, 255, 255),
        "the clipped background painted a box"
    );
    // The glyphs are there, in the gradient's colour although `color` is transparent.
    let dark = (0..600)
        .flat_map(|x| (0..100).map(move |y| (x, y)))
        .filter(|&(x, y)| px(x, y).0 < 80)
        .count();
    assert!(
        dark > 500,
        "the clipped headline is invisible ({dark} dark pixels)"
    );
    // Control: an ordinary background still paints.
    assert_eq!(px(590, 110), (0, 0, 255));
}
