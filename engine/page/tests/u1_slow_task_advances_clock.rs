//! **USABLE.1.b.a.a.a.d.b.a.a — time passes while a slow task runs, so a slow poller cannot starve a
//! page's anti-flicker timeout.**
//!
//! apnews (BlueConic) hides `body` behind a `<style>` and removes it with `setTimeout(.., 1250)`. Its
//! pollers re-arm every 50 ms and each run cost ~1 s of forced reflow on a loaded machine; the virtual
//! clock only jumped to due times, so it crept 50 ms per poll, every drain ended on its wall budget
//! after a poll or two, and the clock sat at ~1250 ms at paint: a white viewport (7/25 trapped runs).
//! A browser's clock is wall time — the 1250 ms timer is overdue when the slow poll returns.
//!
//! Fixture: the same shape, hermetic. A cover style removed at 1250 ms, a 5 ms poller that busy-waits
//! ~80 ms of wall per run, a 300 ms drain budget, the load event, then a few drains (each a host
//! re-entry, as the render path's later phases are). Each drain runs ~4 polls: without the fix the
//! clock gains ~20 ms per drain and the cover is still there; with it each poll charges its wall time.
//! RED, run: `MANUK_TASK_CLOCK_OFF=1 cargo test -p manuk-page --test u1_slow_task_advances_clock`.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head>
<style id="cover">body{opacity:0}</style></head><body><div id="d">x</div><script>window.__booted = 1;</script></body></html>"##;

#[test]
fn a_slow_poller_does_not_starve_the_anti_flicker_timeout() {
    let tmp = std::env::temp_dir().join(format!("manuk-slowtask-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    unsafe { std::env::set_var("MANUK_STATE", &tmp) };
    unsafe { std::env::set_var("MANUK_MAX_DRAIN_MS", "300") };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let fonts = FontContext::new();
    let (cover_left, polls, now) = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(HTML, "http://127.0.0.1:9/index.html", &fonts, 800.0)
                .await;
        // The load event first: it opens the post-load clock window (`__timeBudget = now + 6 s`), as
        // apnews' BlueConic timer and pollers sit in that window at paint.
        p.fire_lifecycle("load", &fonts, 800.0);
        // Calibrate the poll's busy loop to ~80 ms of wall on THIS machine, timing the same function the
        // poller will call (the virtual clock cannot time it, and the JIT tiers up, so measure warm).
        p.eval_for_test(
            "window.__busy = function (n) { var x = 0; for (var i = 0; i < n; i++) { x += Math.sqrt(i) * (i % 7); } return x; };",
        );
        let mut n = 1_000_000u64;
        for _ in 0..4 {
            let t0 = std::time::Instant::now();
            p.eval_for_test(&format!("window.__x = __busy({n});"));
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            n = ((n as f64) * 80.0 / ms.max(0.5)).clamp(1e4, 1e10) as u64;
        }
        p.eval_for_test(&format!(
            "setTimeout(function () {{ var s = document.getElementById('cover'); s.parentNode.removeChild(s); }}, 1250); \
             window.__polls = 0; (function poll() {{ window.__polls++; setTimeout(poll, 5); window.__x = __busy({n}); }})();"
        ));
        for _ in 0..6 {
            p.eval_for_test("void 0");
        }
        p.eval_for_test(
            "document.getElementById('d').setAttribute('data-r', window.__polls + ',' + Math.round(__now));",
        );
        let dom = p.dom();
        let cover = dom.get_element_by_id(dom.root(), "cover").is_some();
        let d = dom.get_element_by_id(dom.root(), "d").expect("#d");
        let r = dom
            .element(d)
            .and_then(|e| e.attr("data-r").map(str::to_string))
            .unwrap_or_default();
        let mut it = r.split(',');
        let polls: u64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let now: u64 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        (cover, polls, now)
    });
    println!("SLOW TASK PROBE: cover_left={cover_left} polls={polls} vclock_ms={now}");
    // Precondition: the poller really ran and really was slow enough that a drain ended on its budget
    // (fewer polls than the 250 it would take 5 ms steps to reach 1250 ms on their own).
    assert!(
        polls >= 3,
        "the fixture's poller did not run ({polls} polls)"
    );
    assert!(
        polls < 200,
        "the fixture's poller was not slow ({polls} polls): the clock could reach 1250 ms on 5 ms \
         steps alone, so this run cannot tell the fix from its absence"
    );
    assert!(
        !cover_left,
        "the anti-flicker cover is still in the DOM after {polls} slow polls (virtual clock {now} ms): \
         the clock advanced only by the poller's 5 ms re-arms, never by the wall time each poll took, \
         so the page's own 1250 ms reveal was starved and `body{{opacity:0}}` would be painted"
    );
}
