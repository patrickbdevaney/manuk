//! # W7.H5.4.b — hit-testing follows the painter's stacking contexts
//!
//! Hit-testing and the a11y tree used the flat `z_index_map` while the painter used real stacking
//! contexts, so a nested `z-index:100` inside a `z-index:1` parent (under a `z-index:2` sibling)
//! was "on top" for the click but painted underneath: a click landed on a box the user cannot see.
//! Expected values are the CSS 2.1 Appendix E / Chrome answers (chrome_ver=145.0.7632.116).
//!
//! RED: `MANUK_FLAT_Z=1` restores the flat map and fails the nested-z assertion.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><style>
body{margin:0}
#back{position:absolute;left:0;top:0;width:400px;height:300px;z-index:-1;background:#ccc}
#p{position:absolute;left:0;top:0;width:200px;height:100px;z-index:1;background:#0a0}
#c{position:absolute;left:0;top:0;width:200px;height:100px;z-index:100;background:#a00}
#a{position:absolute;left:0;top:0;width:100px;height:100px;z-index:2;background:#00a}
#p2{position:absolute;left:0;top:400px;width:200px;height:100px;z-index:1;background:#0a0}
#c2{position:absolute;left:0;top:0;width:200px;height:100px;z-index:100;background:#a00}
#a2{position:absolute;left:0;top:400px;width:100px;height:100px;z-index:1;background:#00a}
</style><body><div id=back></div><div id=p><div id=c></div></div><div id=a></div>
<div id=p2><div id=c2></div></div><div id=a2></div><div id=flow style="margin-top:150px;height:40px;width:50px;background:#eee">x</div></body>"##;

fn id_at(page: &manuk_page::Page, x: f32, y: f32) -> String {
    let tree = page.a11y_tree();
    tree.hit_test(x, y)
        .and_then(|h| {
            page.dom()
                .element(h.node)
                .and_then(|e| e.attr("id").map(str::to_string))
        })
        .unwrap_or_else(|| "none".into())
}

#[test]
fn the_click_lands_on_the_box_that_is_painted_there() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://z.test/", &fonts, 400.0);
    // z:2 sibling covers the nested z:100 (which is trapped inside the z:1 context).
    assert_eq!(
        id_at(&page, 50.0, 50.0),
        "a",
        "z:2 sibling paints over the trapped z:100 child"
    );
    // Equal z-index contexts stack in tree order: the later z:1 sibling covers the earlier z:1
    // parent's trapped z:100 child (the flat map ranked the child above it).
    assert_eq!(id_at(&page, 50.0, 450.0), "a2");
    assert_eq!(id_at(&page, 150.0, 450.0), "c2");
    // Where the sibling is absent the nested child is the topmost.
    assert_eq!(id_at(&page, 150.0, 50.0), "c");
    // The z:-1 backdrop is visible only where nothing else is painted, and under in-flow content.
    assert_eq!(id_at(&page, 300.0, 250.0), "back");
    assert_eq!(
        id_at(&page, 10.0, 160.0),
        "flow",
        "in-flow content paints over a z:-1 backdrop"
    );
}
