//! **G_GRID_IMPLICIT_AREA_LINES — `grid-column: content` means `[content-start] … [content-end]`.**
//!
//! CSS Grid §8.3: a template that names lines `content-start`/`content-end` also defines an
//! implicit area `content`, and `grid-column: content` (a bare ident) places the item between them.
//! theguardian.com's page grid is `minmax(0,1fr) [content-start] repeat(12,60px) [content-end]
//! minmax(0,1fr)` and every section says `grid-column: content`. We looked up a literal line named
//! `content`, missed, and auto-placed the item in the first track that fit — the last 1fr column,
//! x>=1170 on a 1280px page, with ~250px of blank space at the left (USABLE.2.a).
//!
//! **To watch it go RED:** delete the "implicit named lines" block in `engine/layout/src/taffy_tree.rs`
//! — `a` reads x=0 w=100 and `g` reads x=0 w=100 instead of the content span.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
 .g { display: grid; width: 600px; }
 #g1 { grid-template-columns: 100px [content-start] 300px [content-end] 200px; }
 #g2 { grid-template-columns: minmax(0,1fr) [content-start] repeat(3,60px) [content-end] minmax(0,1fr); }
 #lit{ grid-template-columns: 100px [content] 150px [content-end] 200px; }
 .c { grid-column: content; }
</style></head><body style="margin:0">
<div class="g" id="g1"><div class="c" id="a">a</div></div>
<div class="g" id="g2"><div class="c" id="b">b</div></div>
<div class="g" id="lit"><div class="c" id="d">d</div></div>
<div id="out">-</div>
<script>
  var R = [];
  ['a', 'b', 'd'].forEach(function (k) {
    var r = document.getElementById(k).getBoundingClientRect();
    R.push(k + ':' + Math.round(r.x) + ',' + Math.round(r.width));
  });
  document.getElementById('out').textContent = R.join(' ');
</script></body></html>"##;

// ⚠ ONE `#[test]` fn per JS gate binary — two live `PageContext`s on two threads fault SpiderMonkey.
#[test]
fn bare_ident_grid_column_resolves_to_implicit_area_lines() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://gridarea.test/", &fonts, 600.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    // a: 100..400. b: (600-180)/2=210 -> 210..390. d: literal line `content` wins -> starts at 100, auto end.
    assert!(
        got.contains("a:100,300"),
        "a spans content-start..content-end: {got}"
    );
    assert!(
        got.contains("b:210,180"),
        "b spans the 3 repeat columns: {got}"
    );
    assert!(
        got.contains("d:100,"),
        "a literal line named `content` still wins: {got}"
    );
}
