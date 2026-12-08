//! **W7.I1.b — `replaceChild` / `insertAdjacentElement` must ROOT the node object they return,
//! because `record_mutation` ALLOCATES.** The fourth and fifth copies of the rule
//! `g_dom_mutation_rooting` states for `appendChild` / `insertBefore` / `removeChild`.
//!
//! www.heart.org crashed (SIGSEGV, 3 of 3 release runs, CRASH in all three W7.I1 sweep runs) in
//! `js::ToBooleanSlow`, under manuk's own `mutation.js:168` — the `replaceChild` wrapper's
//! `out || a[1]`. `el_replace_child` read the old child's reflector out of the argument vector as a
//! raw `*mut JSObject`, called `record_mutation` (which can trigger a moving nursery GC), and
//! returned the stale pointer. `insertAdjacentElement` had the same shape.
//!
//! **How this goes RED:** delete either `rooted!` line. The assertion is on object IDENTITY on every
//! iteration (`p.replaceChild(n, o) === o`), so a relocated pointer is caught whether it crashes or
//! stays mapped with the wrong contents. ⚠ The RED is probabilistic (a GC must land inside
//! `record_mutation`); the measured rate is published below, as the sibling gate does.

use manuk_text::FontContext;

/// Measured on the reverted tree in this crate's own (debug test) build — W7.I1.b.
const MEASURED_RED_RATE: &str = "10/10 reverted (all identity:false, 0 SIGSEGV), 0/10 fixed";

const HTML: &str = r##"<!doctype html><html><body>
<div id="c"><span></span></div><div id="out">-</div>
<script>
var out = [];
try {
  var c = document.getElementById('c');
  var N = 20000;
  var badReplace = 0;
  for (var i = 0; i < N; i++) {
    var old = c.firstChild;
    var nu = document.createElement('span');
    var r = c.replaceChild(nu, old);
    if (r !== old || !(r || 0)) badReplace++;
  }
  out.push('replaceIdentity:' + (badReplace === 0));
  var badAdj = 0;
  for (var j = 0; j < N; j++) {
    var e = document.createElement('i');
    if (c.insertAdjacentElement('afterbegin', e) !== e) badAdj++;
    c.removeChild(e);
  }
  out.push('adjacentIdentity:' + (badAdj === 0));
} catch (err) { out.push('threw:' + err); }
document.getElementById('out').textContent = out.join(' ');
</script></body></html>"##;

#[test]
fn replace_child_and_insert_adjacent_element_root_the_node_they_return() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://replroot.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    println!("W7I1B-REPLACE RESULT: {got}");
    for claim in ["replaceIdentity:true", "adjacentIdentity:true"] {
        assert!(
            got.contains(claim),
            "expected `{claim}`, got: {got}. A stale `*mut JSObject` returned across \
             `record_mutation` (RED rate on the reverted tree: {MEASURED_RED_RATE})."
        );
    }
}
