//! **FL.H3.2.b — a view gated on `animationend` must advance on a host that has no frame loop.**
//!
//! login.live.com's React shell slides the old view out (`slideOut` CSS animation) and renders the
//! next view only from the element's `onAnimationEnd`. The headless load path used to run the event
//! loop to quiescence and stop: the animation never went live, `animationend` never fired, and the
//! sign-in form (31 of Chrome's 56 elements) was never built. Here: a CSS animation whose `animationend`
//! listener appends the next view, with NO `tick_transitions` call, must have that view after load.
//!
//! RED, run: `MANUK_NO_ANIM_PUMP=1` (disables the go-live at the macrotask boundary and the idle
//! pump) leaves `#next` absent.
//! One `#[test]` only: the SpiderMonkey runtime is bound to the first thread that creates it.
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head><style>
 @keyframes slide { from { opacity: 1 } to { opacity: 0 } }
 #old { animation: slide 300ms ease-out forwards; }
 @keyframes spin { from { opacity: 0.5 } to { opacity: 1 } }
 #spinner { animation: spin 1s linear infinite; }
</style></head><body><div id="old">old view</div><div id="spinner">...</div><div id="out"></div>
<script>
  document.getElementById('old').addEventListener('animationend', function (e) {
    var d = document.createElement('div'); d.id = 'next'; d.textContent = 'next view ' + e.animationName;
    document.body.appendChild(d);
  });
  // a timer task exists (as on every real page) but is far shorter than the animation
  setTimeout(function () { document.getElementById('out').textContent = 'tick'; }, 10);
</script></body></html>"##;

#[tokio::test(flavor = "current_thread")]
async fn animationend_listener_runs_without_a_host_tick() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 800.0);
    // The load path's own settle: no `tick_transitions`, which is exactly the host this gate is about.
    page.settle_async(&fonts, 800.0, std::time::Duration::from_secs(2))
        .await;
    let root = page.dom().root();
    let next = manuk_css::query_selector_all(page.dom(), root, "#next");
    assert_eq!(
        next.len(),
        1,
        "the animationend listener never ran: the view it gates was not built"
    );
    assert_eq!(page.dom().text_content(next[0]), "next view slide");
}
