//! **USABLE.1.b.a.a.a.d.b.a.a.a.a.a — a page hidden by an anti-flicker cover whose removal timer has not
//! run when the settle ends must keep the clock open until the cover is gone.**
//!
//! apnews (BlueConic `html>body{opacity:0}`, removed by the page's own timer) painted blank in 1 of 12
//! stressed runs: the drain was cut short and the settle's three 600 ms slices never reached the timer.
//! The timer here (8 s) is past the 6 s load horizon and the settle slices, the deterministic stand-in.
//!
//! RED without the cover guard in `settle_async`: the page paints one colour.
//! One `#[test]` only: the SpiderMonkey runtime is bound to the first thread that creates it.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style id="bc_pre_1">html>body{opacity:0}</style>
<style>body{margin:0}#a{background:#c00;height:80px}#b{background:#06c;height:80px}p{color:#0a0}</style>
<script>setTimeout(function(){var s=document.getElementById('bc_pre_1');s.parentNode.removeChild(s);},8000);</script>
</head><body><div id="a">red</div><div id="b">blue</div><p>some green text here</p></body></html>"##;

fn colours(c: &manuk_paint::Canvas) -> usize {
    let mut s = std::collections::HashSet::new();
    for px in c.rgba_bytes().chunks_exact(4) {
        s.insert([px[0], px[1], px[2]]);
    }
    s.len()
}

#[test]
fn cover_removed_by_a_late_timer_paints_after_settle() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 800.0);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(page.settle_async(&fonts, 800.0, std::time::Duration::from_secs(4)));
    let n = colours(&page.paint(&fonts, 800, 600));
    assert!(n > 1, "page still blank after settle: {n} colour(s)");
}
