//! FL.H1.10 — two gaps from the shape-dump census of degraded daily-driver sites.
//!
//! 1. A closed `<details>` hides its body even when the author gives a child a `display`
//!    (office.com's nav menus painted over the first screen).
//! 2. `window` has its event-handler attributes: `'onload' in window`, `window.onscroll === null`,
//!    and a strict-mode `onload = fn` assigns instead of throwing (bing.com).

#![cfg(feature = "spidermonkey")]

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
  .menu { display: flex; }
</style></head><body style="margin:0">
<details><summary id="s">Products</summary><ul class="menu" id="flex"><li>Word</li></ul><div id="block" style="display:block">Excel</div></details>
<details open><summary>Open</summary><ul class="menu" id="shown"><li>PowerPoint</li></ul></details>
<p id="out">not run</p>
<script>
(function () {
  'use strict';
  var r = [];
  r.push('in=' + ['onload', 'onresize', 'onscroll', 'onclick', 'onmessage', 'onbeforeunload']
    .every(function (n) { return n in window && window[n] === null; }));
  r.push('touch=' + ('ontouchstart' in window));
  try { onload = function () { document.getElementById('out').textContent += ' loaded'; }; r.push('assign=ok'); }
  catch (e) { r.push('assign=' + e.name); }
  document.getElementById('out').textContent = r.join(' ');
})();
</script>
</body></html>"##;

fn find(page: &manuk_page::Page, sel: &str) -> manuk_dom::NodeId {
    manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0]
}

fn is_rendered(page: &manuk_page::Page, sel: &str) -> bool {
    page.node_rects()
        .get(&find(page, sel))
        .is_some_and(|r| r.height > 0.0)
}

#[test]
fn closed_details_beats_author_display_and_window_has_handler_attributes() {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(HTML, "https://fl-h110.test/", &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });

    assert!(is_rendered(&page, "#s"), "the summary still renders");
    assert!(
        !is_rendered(&page, "#flex"),
        "author `display:flex` revealed a closed <details> body"
    );
    // Known limit: an author `!important` still wins here (this cascade merge does not rank UA
    // important above author important), where Chrome keeps the body hidden.
    assert!(
        !is_rendered(&page, "#block"),
        "inline `display:block` revealed a closed <details> body"
    );
    assert!(
        is_rendered(&page, "#shown"),
        "an open <details> shows its body"
    );

    let out = page.dom().text_content(find(&page, "#out"));
    assert_eq!(out, "in=true touch=false assign=ok loaded");
}
