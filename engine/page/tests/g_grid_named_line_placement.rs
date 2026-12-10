//! **G_GRID_NAMED_LINE_PLACEMENT — `grid-column: a / d` (custom-ident lines) places the item.**
//!
//! `grid-column: grid-start / grid-end` against `[grid-start] 0px … [grid-end]` mapped to
//! `Auto / Auto` (the ident was dropped at the `stylo_map` boundary), so the item took ONE cell: the
//! Guardian's launch-premiere loop `<video>` was 0px wide. Idents now reach taffy as
//! `NamedLine`, with the template's line names handed over.
//!
//! **To watch it go RED:** make `grid_line_ident` in `engine/css/src/stylo_map.rs` return `None`
//! → `#full` collapses from 330px to the first track (50px).

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
 .g { display: grid; width: 800px; grid-template-columns: [a] 50px [b] 100px 100px [c] 50px [d]; column-gap: 10px; }
 .g > div { height: 10px; }
</style></head><body style="margin:0">
<div class="g"><div id="full" style="grid-column: a / d"></div></div>
<div class="g"><div id="mid" style="grid-column: b / c"></div></div>
<div class="g"><div id="num" style="grid-column: 1 / -1"></div></div>
</body></html>"##;

#[test]
fn named_lines_place_like_numbered_ones() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://gridnamed.test/", &fonts, 800.0);
    let rects = page.node_rects();
    let w = |sel: &str| {
        let n = manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0];
        rects[&n].width
    };
    assert_eq!(w("#full"), 330.0, "a / d spans every track");
    assert_eq!(
        w("#mid"),
        210.0,
        "b / c spans the two 100px tracks and the gap"
    );
    assert_eq!(w("#num"), 330.0, "control: 1 / -1 is the same span");
}
