//! FL.H1.10 — a clipped (`overflow` not `visible`) grid item in an `auto` column adds nothing to its
//! grid's min-content width. ikea.com's marquee (`p { overflow:hidden }` around a `nowrap` line, in a
//! grid inside a grid) made the hero 2261px wide in a 1265px window.
//!
//! Widths are Chrome 145's for the same page; `#kept` and `#plain` are the controls, where the
//! column's minimum is `min-content` or the item is not clipped and the text still counts.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  body { margin:0; font:20px sans-serif; width:800px }
  p { margin:0; white-space:nowrap; height:20px }
  .clip { overflow:hidden }
  .g { display:grid }
  .end { justify-self:end; width:56px; height:10px }
  .mc { display:grid; width:min-content }
</style></head><body>
<div class="g"><div class="g" id="nested"><p class="clip">WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD</p><div class="end" id="end"></div></div></div>
<div style="display:flex"><div class="g" id="framed"><p class="clip" style="padding:0 10px;border:solid 2px">WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD</p></div><div style="flex:none;width:790px"></div></div>
<div class="mc" id="kept" style="grid-template-columns:min-content"><p class="clip">WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD</p></div>
<div class="mc" id="plain"><p>WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD WORD</p></div>
</body></html>"##;

#[test]
fn a_clipped_grid_item_does_not_widen_its_grid() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h110-grid.test/", &fonts, 800.0);
    let rects = page.node_rects();
    let rect =
        |sel: &str| rects[&manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0]];
    assert_eq!(
        rect("#nested").width,
        800.0,
        "nested grid widened by clipped text"
    );
    assert_eq!(rect("#end").x, 744.0, "end-aligned item pushed off screen");
    assert_eq!(
        rect("#framed").width,
        24.0,
        "only the item's padding and border count"
    );
    assert!(
        rect("#kept").width > 800.0,
        "a min-content column still sees the text"
    );
    assert!(
        rect("#plain").width > 800.0,
        "an unclipped item still counts"
    );
}
