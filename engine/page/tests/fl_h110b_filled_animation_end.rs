//! **FL.H1.10.b — a one-shot paint shows where a short, forwards-filled animation ends.**
//!
//! office.com's headline: base `transform: translateY(40px)` plus three animations, one of which
//! (`both`, 200ms delay) raises it to `translateY(0)`. A render with no frame loop painted the
//! first frame, 40px low over its subtitle. The load-time view must keep that first frame: it is
//! what the page's own scripts observe in Chrome (FL.P1.8.b).
//!
//! RED, run: make `settles_shortly` in `engine/css/src/animation.rs` return `false`.
use manuk_text::FontContext;

const HTML: &str = r#"<html><body style="margin:0">
  <style>
    @keyframes op { from { opacity: 0 } to { opacity: 1 } }
    @keyframes pos { from { transform: translateY(40px) } to { transform: translateY(0) } }
    @keyframes sh { from { background-position: 0 0 } to { background-position: 10px 0 } }
    div { width: 100px; height: 20px; }
    .base { opacity: 0; transform: translateY(40px); }
    #office { animation: op 200ms linear 200ms both, pos 400ms cubic-bezier(0,0,0,1) 200ms both,
                         sh 6s ease-in-out 800ms forwards; }
    #forwards { animation: pos 1s forwards; }
    /* No end state to show: each of these stays on its first frame. */
    #placed { animation: pos 100s linear -50s both; }
    #paused { animation: pos 1s both paused; }
    #infinite { animation: pos 1s infinite both; }
    #long { animation: pos 30s both; }
    #backonly { animation: pos 1s backwards; }
  </style>
  <div id="office" class="base"></div>
  <div id="forwards" class="base"></div>
  <div id="placed" class="base"></div>
  <div id="paused" class="base"></div>
  <div id="infinite" class="base"></div>
  <div id="long" class="base"></div>
  <div id="backonly" class="base"></div>
</body></html>"#;

#[test]
fn a_one_shot_paint_shows_the_end_of_a_short_filled_animation() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://anim.test/", &fonts, 800.0);
    // Offset of each box from its own flow slot (20px per row): office, forwards, placed
    // mid-flight, paused, infinite, long, backwards-only.
    let shifts = |page: &manuk_page::Page| {
        let ids = [
            "#office",
            "#forwards",
            "#placed",
            "#paused",
            "#infinite",
            "#long",
            "#backonly",
        ];
        let rects = page.node_rects();
        let root = page.dom().root();
        std::array::from_fn::<f32, 7, _>(|row| {
            let n = manuk_css::query_selector_all(page.dom(), root, ids[row])[0];
            (rects[&n].y - 20.0 * row as f32).round()
        })
    };
    assert_eq!(
        shifts(&page),
        [40.0, 40.0, 20.0, 40.0, 40.0, 40.0, 40.0],
        "at load every animation is on its first frame"
    );
    page.show_finished_animations(&fonts, 800.0);
    assert_eq!(
        shifts(&page),
        [0.0, 0.0, 20.0, 40.0, 40.0, 40.0, 40.0],
        "a one-shot paint shows only the short forwards-filled ones finished"
    );
}
