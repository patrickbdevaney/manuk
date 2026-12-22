//! **G_H33B_NEG_MARGIN_AFTER_BLOCK — a block-level `::after` with a NEGATIVE `margin-top` pulls the
//! parent's bottom edge up by that much (CSS 2.1 §8.3.1: adjoining margins sum when signs differ).**
//!
//! irs.gov ships `#header::after{content:"";position:relative;display:block;margin-top:-30px;
//! height:50px;background:#002346}` so the header grows by 20px, and its `#main-wrapper` then
//! overlaps by `margin-top:-20px`. The placement of that generated block used `prev_margin.max(mt)`,
//! which drops a negative margin: the header grew by the full 50px and the whole page sat 30px low
//! (Chrome 145 header h=190, ours 220). Numbers below are Chrome 145.0.7632.116 on the same markup
//! (mirror of irs.gov, `getBoundingClientRect`).
//!
//! RED proof: restoring `prev_margin.max(mt)` gives `#w1` 100 and `#w2` 100, Chrome 70 and 80.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
 body{margin:0}
 .a{height:50px;background:#f88}
 .h::after{content:"";position:relative;display:block;margin-top:-30px;height:50px;background:#00f}
 .m10{margin-bottom:10px}
 .w{height:10px}
</style></head><body>
<div class="h" id="h1"><div class="a"></div></div><div class="w" id="w1"></div>
<div class="h" id="h2"><div class="a m10"></div></div><div class="w" id="w2"></div>
<div id="h3"><div class="a"></div><div style="margin-top:20px;height:5px"></div></div><div class="w" id="w3"></div>
</body></html>"##;

fn y_of(page: &manuk_page::Page, id: &str) -> f32 {
    let dom = page.dom();
    let n = manuk_css::query_selector_all(dom, dom.root(), &format!("#{id}"))
        .first()
        .copied()
        .unwrap_or_else(|| panic!("#{id} matched nothing"));
    page.root_box
        .node_rects(dom)
        .get(&n)
        .unwrap_or_else(|| panic!("#{id} has no box — it was not laid out at all"))
        .y
}

#[test]
fn a_negative_margin_top_on_a_block_after_pulls_the_parent_edge_up() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://negmargin.test/", &fonts, 1200.0);
    let d = |a: &str, b: &str| (y_of(&page, b) - y_of(&page, a)).round() as i64;
    assert_eq!(
        d("h1", "w1"),
        70,
        "50px child + (-30px margin + 50px box) = 70; negative margin was dropped (100)"
    );
    assert_eq!(
        d("h2", "w2"),
        80,
        "child margin-bottom 10 collapses with -30 to -20: 50 - 20 + 50 = 80"
    );
    // Control: a positive margin-top on an ordinary block is untouched by the fix.
    assert_eq!(d("h3", "w3"), 75, "50 + 20 + 5");
}
