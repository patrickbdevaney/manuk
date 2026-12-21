//! **G_LOAD_EVENT_STOPS_AT_DOCUMENT — an element's `load` never reaches the window (W7.H1.a.a.a).**
//!
//! DOM "get the parent" of a Document returns null when the event's type is `load`, so the `load` of an
//! `<img>`, `<script>` or `<iframe>` stops at the document even in the capture phase; Chrome 145 runs a
//! `document.addEventListener('load', f, true)` for it and never a `window` one. We hopped to the window, so
//! web-vitals' `whenReady` (`addEventListener('load', () => whenReady(cb), true)` while readyState is not
//! `complete`) re-registered a new closure on every subresource load: npr.org ended its human render with
//! ~3100 queued TTFB timers that ate a full 5 s drain after the images arrived (cold render ~22 s).
//!
//! Red without the fix: `win` counts every element load and `reg` (new web-vitals closures) is not 0.
//! Not over-fixed: a `click` still runs the window's capture and bubble listeners.

use manuk_text::FontContext;

const PAGE: &str = r#"<!doctype html><html><body>
  <img id="i" alt=""><script id="s" type="text/x-none"></script><button id="b">b</button>
  <script>
    window.__c = { win: 0, doc: 0, reg: 1, winClick: 0 };
    window.addEventListener('load', function () { __c.win++; }, true);
    window.addEventListener('load', function () { __c.win++; });
    document.addEventListener('load', function () { __c.doc++; }, true);
    window.addEventListener('click', function () { __c.winClick++; }, true);
    window.addEventListener('click', function () { __c.winClick++; });
    // web-vitals' whenReady, as shipped: one NEW closure per firing while the page is still loading.
    function whenReady() { __c.reg++; addEventListener('load', function () { whenReady(); }, true); }
    addEventListener('load', function () { whenReady(); }, true);
    __c.reg = 1;
  </script>
</body></html>"#;

const PROBE: &str = r#"
  var sc = document.createElement('script'); sc.id = '__lsd__'; sc.type = 'application/json';
  document.documentElement.appendChild(sc);
  try {
    // Deltas only: the document's own window `load` already ran during the load (and, as in Chrome, ran
    // whenReady once). From here on only element loads are dispatched.
    __c.win = 0; __c.doc = 0; __c.reg = 0; __c.winClick = 0;
    for (var k = 0; k < 6; k++) {
      document.getElementById('i').dispatchEvent(new Event('load'));
      document.getElementById('s').dispatchEvent(new Event('load'));
    }
    document.getElementById('b').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    sc.textContent = 'win:' + __c.win + ' doc:' + __c.doc + ' reg:' + __c.reg + ' winClick:' + __c.winClick;
  } catch (e) { sc.textContent = 'THREW ' + e; }
"#;

#[test]
fn an_element_load_event_does_not_reach_the_window() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(PAGE, "https://lsd.test/", &fonts, 900.0);
    page.eval_for_test(PROBE);
    let dom = page.dom();
    let out = manuk_css::query_selector_all(dom, dom.root(), "#__lsd__");
    let got = out
        .first()
        .map(|&n| dom.text_content(n))
        .unwrap_or_default();
    println!("LOAD-STOPS-AT-DOCUMENT: {got}");
    assert_eq!(
        got, "win:0 doc:12 reg:0 winClick:2",
        "an element's load must stop at the document (capture included); click still reaches the window"
    );
}
