//! **G_PREEMPTED_PROMISE_JOB_STAYS_BOUNDED — after the watchdog cuts a promise job, nothing else runs
//! unarmed (USABLE.1.a.b).**
//!
//! `login.yahoo.com` ran >2 min at 100 % CPU in ~2 of 9 renders, AFTER the drain's PREEMPT, with no
//! armed deadline (docs/sprint/USABLE1a.md item 4). Two things combined:
//!
//! 1. `watchdog::interrupt_cb` **disarmed** the deadline at the moment it cut a script;
//! 2. `job_queue::run_jobs` treats a failed promise job as a throw: it clears the (absent) exception
//!    and **runs the rest of the queue**, and the checkpoint then drains `queueMicrotask`.
//!
//! So a cut that landed inside a promise job left every later job, and any self-rescheduling
//! microtask chain one of them started, running with no clock at all. React's scheduler is exactly
//! such a chain.
//!
//! The fixture: promise job A spins (it is the one the 500 ms budget cuts); promise job B, queued
//! right behind it, starts a `queueMicrotask` chain. The chain is bounded at `CHAIN_MS` of wall clock
//! only so that the RED arm terminates; on the old code the whole load takes at least that long.
//!
//! **To watch it go RED:** restore `DEADLINE.store(0, …)` in `watchdog::interrupt_cb` and delete the
//! `fired()` break in `job_queue::run_jobs` and the `fired()` check in
//! `event_loop::microtask_checkpoint` — `Page::load` then takes ~`CHAIN_MS`.

use manuk_text::FontContext;

const CHAIN_MS: u64 = 12_000;

const PAGE: &str = r##"<!doctype html><html><body>
<div id="sink">hello</div>
<div id="a">A-DID-NOT-RUN</div>
<div id="b">B-DID-NOT-RUN</div>
<script>
  Promise.resolve().then(function () {
    document.getElementById('a').textContent = 'A-STARTED';
    var t = Date.now();
    while (Date.now() - t < CHAIN_MS) { /* the job the budget must cut */ }
  });
  Promise.resolve().then(function () {
    document.getElementById('b').textContent = 'B-RAN';
    var t = Date.now();
    (function spin() { if (Date.now() - t < CHAIN_MS) queueMicrotask(spin); })();
  });
</script></body></html>"##;

fn text_of(page: &manuk_page::Page, sel: &str) -> String {
    let root = page.dom().root();
    let hits = manuk_css::query_selector_all(page.dom(), root, sel);
    assert!(!hits.is_empty(), "fixture is missing {sel}");
    page.dom().text_content(hits[0])
}

#[test]
fn a_preempted_promise_job_does_not_leave_the_rest_of_the_queue_unarmed() {
    let fonts = FontContext::new();
    std::env::set_var("MANUK_MAX_DRAIN_MS", "500");
    let fixture = PAGE.replace("CHAIN_MS", &CHAIN_MS.to_string());
    let t0 = std::time::Instant::now();
    let page = manuk_page::Page::load(&fixture, "https://preempt-job.test/", &fonts, 800.0);
    let took = t0.elapsed();
    std::env::remove_var("MANUK_MAX_DRAIN_MS");

    assert_eq!(
        text_of(&page, "#a"),
        "A-STARTED",
        "VACUITY: promise job A never ran, so nothing was preempted and this measures nothing"
    );
    assert_eq!(
        text_of(&page, "#b"),
        "B-RAN",
        "the jobs queued behind a cut job must not be LOST — they run at a later checkpoint under \
         a fresh budget"
    );
    assert_eq!(
        text_of(&page, "#sink"),
        "hello",
        "the document must survive the cut"
    );
    assert!(
        took.as_millis() < (CHAIN_MS / 2) as u128,
        "Page::load took {took:?} under a 500 ms budget: after the watchdog cut promise job A, the \
         rest of the job queue and B's queueMicrotask chain ran with NO armed deadline (the \
         post-PREEMPT spin of USABLE.1.a.b)"
    );
    println!("preempted promise job: load {took:?} (chain bound {CHAIN_MS} ms)");
}
