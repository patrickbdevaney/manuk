//! FL.H1.6.c — an out-of-flow box inside an inline element is not also laid out in the line. The
//! PSF banner on pypi.org nests `.visually-hidden` spans inside spans and links; their text showed.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><body style="margin:0;font:20px/20px monospace">
<div><span id="o">ab <span id="h" style="position:absolute;width:1px;height:1px;overflow:hidden">XXXXXXXX</span></span>cd</div>
<div id="w"><span>ab</span>cd</div>
<div><span id="p">ab <span id="s" style="position:absolute">S</span></span></div>
<div><span id="q">ab </span></div>
<div><span>ab <span id="u" style="position:absolute">S</span></span>cd</div>
</body>"##;

#[test]
fn a_nested_abspos_takes_no_room_in_the_line() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://fl-h16c-abs.test/", &fonts, 800.0);
    let rects = page.node_rects();
    let rect = |sel: &str| {
        let n = manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0];
        *rects.get(&n).unwrap_or_else(|| panic!("{sel} has no box"))
    };
    // The inline that holds the hidden text is as wide as its in-flow "ab " (1.5x "ab"), not the
    // eight hidden characters after it (Chrome 145: 36 px against 24 px for "ab").
    let ab = rect("#q").width;
    assert!(rect("#o").width < ab * 1.6, "#o {}", rect("#o").width);
    // Nested with text following the inline: at least past "ab". (Chrome 145 also keeps the space,
    // 36; a text node's own trailing space is not counted here, as for a direct child.)
    assert!(rect("#u").x > ab - 1.0, "static x {}", rect("#u").x);
    // An insetless one still starts where the line had got to (Chrome 145: after "ab").
    let (s, q) = (rect("#s"), rect("#q"));
    assert!(
        (s.x - q.width).abs() < 1.0,
        "static x {} want {}",
        s.x,
        q.width
    );
    // The third line of 20px lines.
    assert!((s.y - 40.0).abs() < 1.0, "static y {}", s.y);
}
