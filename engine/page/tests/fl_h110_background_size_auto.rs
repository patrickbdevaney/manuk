//! FL.H1.10 — `background-size` with an `auto` axis keeps the image's ratio. maps.apple.com draws its
//! logo `auto 30px`; the height-only value painted a 30x30 square.

#![cfg(feature = "spidermonkey")]

use manuk_text::FontContext;

// A 90x30 red SVG, inline, so nothing is fetched from the network.
const HTML: &str = r##"<!doctype html><html><head><style>
  div { width:100px; height:40px; background-repeat:no-repeat;
        background-image:url("data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='90' height='30'><rect width='90' height='30' fill='red'/></svg>") }
  #h { background-size:auto 20px }
  #w { background-size:45px }
</style></head><body style="margin:0;background:#fff"><div id="h"></div><div id="w"></div></body></html>"##;

#[test]
fn an_auto_background_axis_keeps_the_image_ratio() {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(HTML, "https://fl-h110-bg.test/", &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p.fetch_and_apply_background_images().await;
        p
    });
    let canvas = page.paint(&fonts, 200, 100);
    let rgba = canvas.rgba_bytes();
    let red = |x: u32, y: u32| {
        let i = ((y * 200 + x) * 4) as usize;
        rgba[i] > 200 && rgba[i + 1] < 60
    };
    // `auto 20px` is 60x20.
    assert!(red(55, 10) && !red(65, 10) && !red(30, 25), "auto 20px");
    // `45px` is 45x15, in the second box (y 40..).
    assert!(red(40, 50) && !red(50, 50) && !red(20, 60), "45px");
}
