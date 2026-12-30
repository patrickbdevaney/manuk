//! **FL.P1.10** — a settle on a page with nothing queued is folded away; a page with a pending fetch and a
//! timer behind it is not.
//!
//! RED: `MANUK_SETTLE_FOLD=always` folds with work pending (the late fetch is never performed);
//! `MANUK_SETTLE_FOLD=off` disables the fold (the idle page is not folded).
//! One `#[test]` only: the SpiderMonkey runtime is bound to the first thread that creates it.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body><button id="go">go</button><h2 id="o">idle</h2><script>
document.getElementById('go').addEventListener('click', function () {
  fetch('http://127.0.0.1:9/late').then(f, f);
  function f() { setTimeout(function () { document.getElementById('o').textContent = 'LANDED'; }, 300); }
});
</script></body></html>"##;

#[test]
fn an_idle_settle_folds_and_a_pending_one_does_not() {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let budget = std::time::Duration::from_secs(4);
    let mut p = manuk_page::Page::load(HTML, "http://127.0.0.1:9/", &fonts, 800.0);
    let node = |p: &manuk_page::Page, s: &str| {
        manuk_css::query_selector_all(p.dom(), p.dom().root(), s)[0]
    };

    assert!(
        rt.block_on(p.settle_async(&fonts, 800.0, budget)),
        "an idle page's settle must be folded"
    );

    p.hold_clock(0);
    let go = node(&p, "#go");
    p.dispatch_click(go, &fonts, 800.0);
    let folded = rt.block_on(p.settle_async(&fonts, 800.0, budget));
    let o = node(&p, "#o");
    assert_eq!(p.dom().text_content(o), "LANDED", "folded={folded}");
    assert!(!folded, "a settle with a fetch owed must run in full");
    assert!(
        rt.block_on(p.settle_async(&fonts, 800.0, budget)),
        "idle again once the work has run"
    );
}
