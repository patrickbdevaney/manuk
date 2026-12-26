//! **G_LIVE_COLLECTION_SNAPSHOT_CACHE — the childNodes/children snapshot cache must never go stale.**
//!
//! `collections.js live()` caches the native child list per (element, accessor) keyed on
//! `__treeSeq(el)` (the arena's child-list link/unlink counter). Held collections read through the
//! cache on every `.length`/`[i]`, so EVERY way a child list can change must bump the key: append,
//! insertBefore, removeChild, replaceChild, textContent=, innerHTML=, fragment insert, moving a node
//! between parents. **How to break it:** drop the `tree_seq` bump in `Dom::detach` (engine/dom) or make
//! `snap()` ignore `seq` — the `stale:` claims below then read the pre-mutation length.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body>
<div id="out">-</div><div id="h"><b></b><i></i></div><div id="g"></div>
<script>
  var R = [], h = document.getElementById('h'), g = document.getElementById('g');
  var cn = h.childNodes, ch = h.children;
  function snapshot(tag) { R.push(tag + ':' + cn.length + '/' + ch.length + '/' + (cn[0] && cn[0].nodeName) + '/' + (ch[ch.length-1] && ch[ch.length-1].nodeName)); }
  snapshot('s0');
  h.appendChild(document.createElement('u'));            snapshot('append');
  h.insertBefore(document.createElement('s'), h.firstChild); snapshot('insbefore');
  h.removeChild(h.lastChild);                            snapshot('remove');
  h.replaceChild(document.createElement('q'), h.firstChild); snapshot('replace');
  var f = document.createDocumentFragment(); f.appendChild(document.createElement('a')); f.appendChild(document.createElement('a'));
  h.appendChild(f);                                      snapshot('fragment');
  g.appendChild(h.firstChild);                           snapshot('moveout');
  h.insertBefore(g.firstChild, null);                    snapshot('movein');
  h.innerHTML = '<p></p><p></p><p></p>';                 snapshot('innerHTML');
  h.textContent = 'x';                                   snapshot('textContent');
  h.innerHTML = '';                                      snapshot('empty');
  // a second held view of the same element must agree
  h.appendChild(document.createElement('z'));
  R.push('second:' + h.childNodes.length + '/' + cn.length + '/' + h.children.length);
  var tb = h.getElementsByTagName('z'), tb2 = document.getElementsByTagName('z');
  var t0 = tb.length + '/' + tb2.length; h.appendChild(document.createElement('z')); h.firstChild.appendChild(document.createElement('z'));
  R.push('gebtn:' + t0 + '->' + tb.length + '/' + tb2.length);
  document.getElementById('out').textContent = R.join(' ');
</script></body></html>"##;

#[test]
fn live_collection_snapshot_cache_tracks_every_mutation() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://snap.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    for claim in [
        "s0:2/2/B/I",
        "append:3/3/B/U",
        "insbefore:4/4/S/U",
        "remove:3/3/S/I",
        "replace:3/3/Q/I",
        "fragment:5/5/Q/A",
        "moveout:4/4/B/A",
        "movein:5/5/B/Q",
        "innerHTML:3/3/P/P",
        "textContent:1/0/#text/undefined",
        "empty:0/0/undefined/undefined",
        "second:1/1/1",
        "gebtn:1/1->3/3",
    ] {
        assert!(
            got.contains(claim),
            "stale snapshot: expected `{claim}`\n got: {got}"
        );
    }
}
