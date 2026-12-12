//! **G_STATIC_NODELIST_ITEM — `item(i)` on the static node collections.** (W7.H1.b.a.a)
//!
//! `querySelectorAll`, `document.forms`, `getElementsByName`, … are native Arrays here and had no
//! `item()`. Griffel, the styling runtime under Microsoft's Fluent UI, picks the insertion point for
//! a new `<style>` with `head.querySelectorAll('[data-make-styles-bucket]').item(i)`. The TypeError
//! unmounted the React tree, and `login.live.com` stayed an empty `#root` with no window error (the
//! error boundary only wrote it to `console.error`).

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head>
<style data-b="a"></style><style data-b="b"></style></head><body>
<form><input name="n"><select id="s"><option>1</option></select></form>
<a href="#x">x</a><img src="data:,">
<div id="out">-</div>
<script>
  var R = [], push = function (k, v) { R.push(k + '=' + v); };
  // The Griffel shape: walk a querySelectorAll result backwards with item().
  var d = document.head.querySelectorAll('[data-b]'), seen = [];
  for (var y = d.length - 1; y >= 0; y--) seen.push(d.item(y).getAttribute('data-b'));
  push('griffel', seen.join(''));
  push('bounds', (d.item(2) === null) + ',' + (d.item(-1) === null) + ',' + (d.item('1') === d[1]));
  var frag = document.createDocumentFragment();
  frag.appendChild(document.createElement('i'));
  var lists = {
    doc: document.querySelectorAll('style'), frag: frag.querySelectorAll('i'),
    forms: document.forms, images: document.images, links: document.links, scripts: document.scripts,
    byname: document.getElementsByName('n'), options: document.getElementById('s').options
  };
  var bad = [];
  for (var k in lists) { var l = lists[k]; if (typeof l.item !== 'function' || l.item(0) !== l[0] || !l[0]) bad.push(k); }
  push('lists', bad.length ? bad.join(',') : 'ok');
  // `item` must not show up as a member: `for in` / Object.keys over a list yield indices only.
  var keys = [];
  for (var p in d) keys.push(p);
  push('keys', keys.join(',') + '|' + Object.keys(d).join(','));
  document.getElementById('out').textContent = R.join(' ');
</script></body></html>"##;

#[test]
fn static_node_collections_have_item() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://item.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);

    for claim in [
        "griffel=ba",
        "bounds=true,true,true",
        "lists=ok",
        "keys=0,1|0,1",
    ] {
        assert!(
            got.contains(claim),
            "G_STATIC_NODELIST_ITEM: expected `{claim}`\n  got: {got}"
        );
    }
}
