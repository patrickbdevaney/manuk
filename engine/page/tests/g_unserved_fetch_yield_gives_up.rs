//! **G_UNSERVED_FETCH_YIELD_GIVES_UP — a drain that yields for a fetch the host never takes is a
//! give-up.** (USABLE.1.d.a; bestbuy.com settle took 41 s of its 8 s budget until this.)
//!
//! `run_deferred` yields to the host after 1000 tasks when a fetch is queued (USABLE.0.a), so the host
//! can perform it. bestbuy's React scheduler posts itself forever, and settle re-entered JS 16 times
//! (stylesheet link events, clock evals) before its fetch pump took the request: 16 drains of exactly
//! 1000 tasks, none of them recorded as a give-up, so none was shortened. Now the second yield in a
//! row that the host did not serve (no `take_fetches` in between) records the give-up, and the later
//! drains get the short ceiling. A yield the host DID serve stays a plain yield (the dailymotion case).
//!
//! **To watch it go RED:** `MANUK_YIELD_UNSERVED_OFF=1` (the old behaviour: every yield is free).
use manuk_text::FontContext;

const PAGE: &str = r##"<!doctype html><html><body><div id="out">x</div><script>
    fetch("/data").then(function(){});
    (function spin(){ setTimeout(spin, 0); })();
</script></body></html>"##;

fn load() -> manuk_page::Page {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(manuk_page::Page::load_async(
        PAGE,
        "http://127.0.0.1:9/index.html",
        &fonts,
        800.0,
    ))
}

#[test]
fn a_second_unserved_fetch_yield_is_a_give_up_and_a_served_one_is_not() {
    let mut p = load();

    // Served: the host takes the queued fetch between the two drains, so neither yield gives up.
    manuk_js::event_loop::clear_convergence_state();
    p.eval_for_test("fetch('/again').then(function(){});");
    assert!(
        !p.take_fetches().is_empty(),
        "the spinning page queued a fetch"
    );
    p.eval_for_test("fetch('/more').then(function(){});");
    assert!(
        !manuk_js::event_loop::page_stopped_converging(),
        "a yield the host served must not count as a give-up (USABLE.0.a's poller would starve)"
    );

    // Unserved: a pumping host, then two JS entries in a row with the fetch still queued -> the second yield is a give-up.
    // FL.H1.3.c: only a host that HAS taken fetches can leave one unserved — so this one does first.
    manuk_js::event_loop::clear_convergence_state();
    p.take_fetches();
    p.eval_for_test("fetch('/unserved').then(function(){});");
    p.eval_for_test("0");
    assert!(
        manuk_js::event_loop::page_stopped_converging(),
        "two yields for a fetch nobody took: the page is not converging, and every later drain \
         must get the short ceiling instead of another 1000 tasks"
    );
}
