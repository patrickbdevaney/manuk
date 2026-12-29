//! **FL.H1.2.c — a shorter `animation-*` list repeats to match `animation-name`; it must not panic.**
//!
//! pinterest.com and notion.so name more animations than they give directions or delays. Indexing the
//! shorter list panicked inside Stylo's generated accessors, and the whole page fell back to
//! MinimalCascade. CSS Animations says the shorter list is repeated (not clamped to its last value).
//!
//! RED, run: change the `_mod` calls in `engine/css/src/animation.rs` / `stylo_map.rs` back to `_at`.
use manuk_text::FontContext;

const HTML: &str = r#"<html><body style="margin:0">
  <style>
    @keyframes wa { from { width: 0px } to { width: 200px } }
    @keyframes hb { from { height: 0px } to { height: 100px } }
    @keyframes mc { from { margin-left: 0px } to { margin-left: 100px } }
    /* 3 names; 2 delays, 2 directions, 1 duration and timing: all but the names must cycle. */
    #t { animation-name: wa, hb, mc; animation-duration: 10s; animation-timing-function: linear;
         animation-delay: -2.5s, -5s; animation-direction: reverse, normal;
         animation-play-state: paused; animation-fill-mode: forwards; }
  </style>
  <div id="t"></div></body></html>"#;

#[test]
fn shorter_animation_lists_cycle_instead_of_panicking() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://anim.test/", &fonts, 800.0);
    let root = page.dom().root();
    let t = manuk_css::query_selector_all(page.dom(), root, "#t")[0];
    let r = page.node_rects()[&t];
    // wa: index 0 -> delay -2.5s, reverse: progress 0.75 -> width 150.
    // hb: index 1 -> delay -5s,   normal:  progress 0.5  -> height 50.
    // mc: index 2 cycles to 0 -> -2.5s reverse -> margin-left 75 (clamping would give 50).
    assert_eq!(
        (r.x.round(), r.width.round(), r.height.round()),
        (75.0, 150.0, 50.0),
        "animation lists were not cycled (800px wide, 0 high = the MinimalCascade fallback)"
    );
}
