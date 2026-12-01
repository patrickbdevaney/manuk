//! **G_ANIMATION_EVENTS — a `@keyframes` animation RUNS on a ticking host and fires
//! `animationstart`, `animationiteration` (per completed iteration, not the last) and
//! `animationend` (animationName, elapsedTime) once each; an element with no animation fires none;
//! and mid-run the computed value is between the keyframes (the clock moved).**
//!
//! RED, run: drop the `ev.push(("animationend", ..))` in `animation::live_now`, or make
//! `tick_transitions` skip `set_live(true)` — the log never gets `end:` / the midpoint stays 0.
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

#[test]
fn keyframes_run_and_fire_start_iteration_end() {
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
