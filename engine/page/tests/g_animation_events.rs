//! **G_ANIMATION_EVENTS — a `@keyframes` animation RUNS on a ticking host and fires
//! `animationstart`, `animationiteration` (per completed iteration, not the last) and
//! `animationend` (animationName, elapsedTime) once each; an element with no animation fires none;
//! and mid-run the computed value is between the keyframes (the clock moved).**
//!
//! **Also (W7.J1.b):** a PAUSED animation holds its position across ticks; `display: none` mid-run fires
//! `animationcancel` once; a 0s animation fires `animationstart` then `animationend`.
//!
//! RED, run: drop the `ev.push(("animationend", ..))` in `animation::live_now`, or make
//! `tick_transitions` skip `set_live(true)` — the log never gets `end:` / the midpoint stays 0.
//! Each scenario below is RED on its own: drop the `if !paused` guard (paused drifts), drop the
//! `animationcancel` push in `animation::end_pass` (no cancel entry), restore the `dur > 0.0` guard
//! around the start/end block (zero-duration log is empty).
//!
//! ⚠ All scenarios run from ONE `#[test]`: the SpiderMonkey runtime is bound to the thread that first
//! created it, so a second test on another thread evaluates no script (its LOG stays empty).
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
 @keyframes grow { from { width: 0px } to { width: 100px } }
 #a { width: 0px; height: 10px; animation: grow 1s linear 2; }
 #b { width: 5px; height: 10px; }
</style></head><body><div id="a"></div><div id="b"></div><div id="out"></div>
<script>
  window.LOG = [];
  ['animationstart','animationiteration','animationend'].forEach(function(t){
    document.getElementById('a').addEventListener(t, function(e){ LOG.push(t + ':' + e.animationName + ':' + e.elapsedTime); });
    document.getElementById('b').addEventListener(t, function(e){ LOG.push('B:' + t); });
  });
</script></body></html>"##;

fn width_a(page: &manuk_page::Page) -> String {
    let root = page.dom().root();
    let a = manuk_css::query_selector_all(page.dom(), root, "#a")[0];
    page.node_rects()
        .get(&a)
        .map(|r| format!("{:.1}", r.width))
        .unwrap_or_default()
}

fn scenario_keyframes_run_and_fire_start_iteration_end() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 800.0);
    page.tick_transitions(&fonts, 800.0); // goes live, start
    let w0 = width_a(&page);
    manuk_css::transition::skew_realtime_ms(500.0);
    page.tick_transitions(&fonts, 800.0);
    let wmid = width_a(&page);
    manuk_css::transition::skew_realtime_ms(700.0); // 1.2s: first iteration done
    page.tick_transitions(&fonts, 800.0);
    manuk_css::transition::skew_realtime_ms(1500.0); // 2.7s: past 2 iterations
    page.tick_transitions(&fonts, 800.0);
    page.tick_transitions(&fonts, 800.0);
    page.eval_for_test("document.getElementById('out').textContent = window.LOG.join('|');");
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    println!("ANIM-EVENTS {got} w0={w0} wmid={wmid}");
    assert_eq!(
        got, "animationstart:grow:0|animationiteration:grow:1|animationend:grow:2",
        "{got}"
    );
    assert_ne!(w0, wmid, "the animation clock never moved: {w0} vs {wmid}");
}

/// Width of `#sel` as a number (px), or NaN when it has no rect.
fn width_of(page: &manuk_page::Page, sel: &str) -> f32 {
    let root = page.dom().root();
    let n = manuk_css::query_selector_all(page.dom(), root, sel)[0];
    page.node_rects()
        .get(&n)
        .map(|r| r.width)
        .unwrap_or(f32::NAN)
}

/// Text of `#out` after the page's LOG has been written into it.
fn log_text(page: &mut manuk_page::Page) -> String {
    page.eval_for_test("document.getElementById('out').textContent = window.LOG.join('|');");
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    page.dom().text_content(out)
}

const PAUSED_HTML: &str = r##"<!doctype html><html><head><style>
 @keyframes grow { from { width: 0px } to { width: 100px } }
 /* delay -500ms on a 1s linear animation: the paused position is the midpoint, width 50px. */
 #p { width: 0px; height: 10px; animation: grow 1s linear -500ms infinite paused; }
</style></head><body><div id="p"></div></body></html>"##;

/// **A PAUSED animation holds its position across ticks.** `animation-play-state: paused` freezes the
/// timeline; the frozen position is the one `animation-delay` gives (here the midpoint, 50px). The
/// clock moving on must not move it. RED: count the clock delta unconditionally in `live_now` (drop
/// the `if !paused` guard) and the width keeps advancing past 50px.
fn scenario_paused_animation_holds_its_value_across_ticks() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(PAUSED_HTML, "https://t.test/", &fonts, 800.0);
    page.tick_transitions(&fonts, 800.0); // goes live
    let w0 = width_of(&page, "#p");
    manuk_css::transition::skew_realtime_ms(300.0);
    page.tick_transitions(&fonts, 800.0);
    let w1 = width_of(&page, "#p");
    manuk_css::transition::skew_realtime_ms(2000.0);
    page.tick_transitions(&fonts, 800.0);
    let w2 = width_of(&page, "#p");
    println!("ANIM-PAUSED w0={w0} w1={w1} w2={w2}");
    assert!(
        (w0 - 50.0).abs() < 1.0,
        "paused position should be the delay's midpoint (50px), got {w0}"
    );
    assert!(
        (w1 - w0).abs() < 0.5 && (w2 - w0).abs() < 0.5,
        "a paused animation moved across ticks: {w0} -> {w1} -> {w2}"
    );
}

const CANCEL_HTML: &str = r##"<!doctype html><html><head><style>
 @keyframes grow { from { width: 0px } to { width: 100px } }
 #c { width: 0px; height: 10px; animation: grow 1s linear infinite; }
</style></head><body><div id="c"></div><div id="out"></div>
<script>
  window.LOG = [];
  ['animationstart','animationiteration','animationend','animationcancel'].forEach(function(t){
    document.getElementById('c').addEventListener(t, function(e){
      LOG.push(t + ':' + e.animationName + ':' + e.elapsedTime.toFixed(1)); });
  });
</script></body></html>"##;

/// **Removing a running animation's element from rendering fires `animationcancel`.** `display: none`
/// mid-run must queue `animationcancel` once, with the active time it had reached, and fire no
/// `animationend`. RED: drop the `push_event(.., "animationcancel", ..)` in `end_pass` and the log
/// has no `animationcancel` entry.
fn scenario_display_none_mid_run_fires_animationcancel() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(CANCEL_HTML, "https://t.test/", &fonts, 800.0);
    page.tick_transitions(&fonts, 800.0); // start
    manuk_css::transition::skew_realtime_ms(1500.0); // 1.5s of running time
    page.tick_transitions(&fonts, 800.0);
    page.eval_for_test("document.getElementById('c').style.display = 'none';");
    page.tick_transitions(&fonts, 800.0);
    page.tick_transitions(&fonts, 800.0); // a second tick must not cancel again
    let got = log_text(&mut page);
    println!("ANIM-CANCEL {got}");
    assert_eq!(
        got, "animationstart:grow:0.0|animationiteration:grow:1.0|animationcancel:grow:1.5",
        "display:none mid-run must cancel once, with no animationend: {got}"
    );
}

const ZERO_HTML: &str = r##"<!doctype html><html><head><style>
 @keyframes grow { from { width: 0px } to { width: 100px } }
 #z { width: 7px; height: 10px; animation: grow 0s; }
</style></head><body><div id="z"></div><div id="out"></div>
<script>
  window.LOG = [];
  ['animationstart','animationiteration','animationend'].forEach(function(t){
    document.getElementById('z').addEventListener(t, function(e){
      LOG.push(t + ':' + e.animationName + ':' + e.elapsedTime.toFixed(1)); });
  });
</script></body></html>"##;

/// **A zero-duration animation fires `animationstart` then `animationend`.** Its active interval is
/// empty, so it starts and ends in the same frame, and it never samples a keyframe value (the element
/// keeps its own `width: 7px`). RED: restore the `dur > 0.0` guard around the start/end block and the
/// log is empty.
fn scenario_zero_duration_animation_fires_start_then_end() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(ZERO_HTML, "https://t.test/", &fonts, 800.0);
    page.tick_transitions(&fonts, 800.0);
    page.tick_transitions(&fonts, 800.0);
    let got = log_text(&mut page);
    let w = width_of(&page, "#z");
    println!("ANIM-ZERO {got} w={w}");
    assert_eq!(
        got, "animationstart:grow:0.0|animationend:grow:0.0",
        "a 0s animation must fire start then end: {got}"
    );
    assert!(
        (w - 7.0).abs() < 0.5,
        "a 0s animation must not sample keyframes: width {w}"
    );
}

/// The whole W7.J1.b gate, in one test (see the module doc: one thread, one SpiderMonkey runtime).
/// Each scenario starts from a cleared animation clock so no bookkeeping leaks between pages.
#[test]
fn animation_events_gate() {
    manuk_css::animation::set_live(false);
    scenario_keyframes_run_and_fire_start_iteration_end();
    manuk_css::animation::set_live(false);
    scenario_paused_animation_holds_its_value_across_ticks();
    manuk_css::animation::set_live(false);
    scenario_display_none_mid_run_fires_animationcancel();
    manuk_css::animation::set_live(false);
    scenario_zero_duration_animation_fires_start_then_end();
}
