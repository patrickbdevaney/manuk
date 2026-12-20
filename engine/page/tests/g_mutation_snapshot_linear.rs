//! **G_MUTATION_SNAPSHOT_LINEAR — rewriting a big container's innerHTML/textContent is linear, not quadratic.**
//! (USABLE.1; login.yahoo.com's React task of many such writes ran >5 s, was preempted, and painted 0 px.)
//!
//! `mutation.js` snapshots `childNodes` before and after each write. `childNodes` is a live proxy whose
//! every indexed read re-walks the child list, so `Array.prototype.slice.call(childNodes)` cost O(n^2).
//!
//! The page rewrites a 3000-child container 6 times then writes a marker; the whole load must finish in
//! well under the budget. **To watch it go RED:** restore `Array.prototype.slice.call(c)` in `snapKids`
//! (engine/js/src/mutation_js.rs): the same load then takes many seconds and fails the time bound.
use manuk_text::FontContext;
use std::time::Instant;

#[test]
fn rewriting_a_large_container_is_not_quadratic() {
    let fonts = FontContext::new();
    let html = r##"<!doctype html><html><body><div id="box"></div><div id="out">blank</div><script>
        document.getElementById('out').textContent='start';try {
        var s = ''; for (var i = 0; i < 3000; i++) s += '<span>' + i + '</span>';
        var box = document.getElementById('box');
        for (var r = 0; r < 6; r++) { box.innerHTML = s; box.textContent = 'x'; box.innerHTML = s; }
        document.getElementById('out').textContent = 'done:' + box.childNodes.length;
        } catch (e) { document.getElementById('out').textContent = 'err:' + e; }
    </script></body></html>"##;
    let t = Instant::now();
    let page = manuk_page::Page::load(html, "https://snap.test/", &fonts, 800.0);
    let el = t.elapsed();
    let root = page.dom().root();
    let n = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    assert_eq!(page.dom().text_content(n), "done:3000");
    assert!(
        el.as_secs_f64() < 3.0,
        "load took {el:?}: snapshotting childNodes is quadratic again"
    );
}
