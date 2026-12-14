//! W7.H5.2.a.b — vimeo.com reserves its fixed header's height with
//! `#root:not(:has(.blog-page)){padding-top:84px}`. Stylo's servo build discards any rule holding
//! `:has()`, and the supplement that re-applies them only looked for a `:has()` sitting directly on a
//! compound, so the rule vanished and the hero headline painted underneath the nav bar.

use manuk_page::Page;
use manuk_text::FontContext;

const HTML: &str = r#"<!doctype html><html><head><style>
  body { margin: 0 }
  div { height: 10px; width: 10px }
  #not:not(:has(.blog)) { height: 84px }
  #is:is(:has(.mark)) { height: 30px }
  #where:where(:not(:has(.blog))) { height: 40px }
  #deep:not(.off:has(.mark)) { height: 50px }
  #blocked:not(:has(.blog)) { height: 84px }
</style></head><body>
<div id="not"></div>
<div id="is"><span class="mark"></span></div>
<div id="where"></div>
<div id="deep"></div>
<div id="blocked"><span class="blog"></span></div>
</body></html>"#;

#[test]
fn w7h52ab_has_nested_in_not_is_where_reaches_the_cascade() {
    let fonts = FontContext::new();
    let page = Page::load(HTML, "https://t.test/", &fonts, 800.0);
    let dom = page.dom();
    let height = |id: &str| {
        let node = dom
            .descendants(dom.root())
            .find(|&n| dom.element(n).and_then(|e| e.id()) == Some(id))
            .unwrap();
        page.root_box.find(node).unwrap().rect.height.round() as i32
    };
    let got = ["not", "is", "where", "deep", "blocked"].map(height);
    assert_eq!(got, [84, 30, 40, 50, 10]);
}
