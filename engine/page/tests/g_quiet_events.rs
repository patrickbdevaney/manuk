//! **G_QUIET_EVENTS (FL.P1.8)** — a hover/pointer/mouse/key event with no listener anywhere on the path
//! is not dispatched, and every kind of listener still hears it.
//!
//! RED: `MANUK_QUIET_MUTATE=always` claims every event is unobserved; the `heard:` asserts then fail.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body>
<div id="outer">
  <button id="btn">go</button>
  <span id="attr" onpointerdown="note('attr')">a</span>
  <span id="prop">p</span>
  <span id="cap"><em id="capchild">c</em></span>
  <span id="quiet">q</span>
  <input id="field">
  <div id="ed" contenteditable="true">x</div>
</div>
<div id="log">-</div>
<script>
  var seen = {};
  window.note = function (t) {
    seen[t] = true;
    document.getElementById('log').textContent = Object.keys(seen).sort().join(',');
  };
  document.body.addEventListener('mouseover', function () { note('body-mouseover'); });
  document.addEventListener('mousemove', function () { note('doc-mousemove'); });
  window.addEventListener('pointerup', function () { note('win-pointerup'); });
  document.getElementById('prop').onmousedown = function () { note('prop-mousedown'); };
  document.getElementById('cap').addEventListener('mouseenter', function () { note('cap-mouseenter'); }, true);
  document.getElementById('field').addEventListener('keyup', function () { note('field-keyup'); });
</script>
</body></html>"##;

#[test]
fn a_listener_of_any_kind_still_hears_and_the_keydown_default_still_types() {
    let fonts = FontContext::new();
    let mut p = manuk_page::Page::load(HTML, "https://quiet.test/", &fonts, 800.0);
    let node = |p: &manuk_page::Page, s: &str| {
        manuk_css::query_selector_all(p.dom(), p.dom().root(), s)[0]
    };
    for sel in ["#quiet", "#btn", "#attr", "#prop", "#capchild"] {
        let n = node(&p, sel);
        p.dispatch_click(n, &fonts, 800.0);
    }
    let field = node(&p, "#field");
    p.dispatch_key(field, "keydown", "a", &fonts, 800.0);
    p.dispatch_key(field, "keyup", "a", &fonts, 800.0);
    // No listener on #ed: the keydown default (insert the character) must survive the fast path.
    let ed = node(&p, "#ed");
    p.dispatch_key(ed, "keydown", "Z", &fonts, 800.0);

    let text = |p: &manuk_page::Page, s: &str| {
        let n = node(p, s);
        p.dom().text_content(n)
    };
    let log = text(&p, "#log");
    for want in [
        "attr",
        "body-mouseover",
        "cap-mouseenter",
        "doc-mousemove",
        "field-keyup",
        "prop-mousedown",
        "win-pointerup",
    ] {
        assert!(
            log.split(',').any(|l| l == want),
            "heard: {want} missing from {log:?}"
        );
    }
    assert!(
        text(&p, "#ed").contains('Z'),
        "contenteditable typing: {:?}",
        text(&p, "#ed")
    );

    the_engine_escape_listener_is_deaf_to_other_keys_and_escape_still_closes();
}

/// FL.P1.9: the engine's own capture `keydown` listener (close requests) observes Escape only, so it must
/// not make other keys loud, and Escape must still close an open popover. A skipped dispatch leaves no
/// trace in the page, so the skip is read from `window.event`-free evidence: the sticky-activation side
/// effect is shared with the loud path, hence the direct `__quietKey` question.
fn the_engine_escape_listener_is_deaf_to_other_keys_and_escape_still_closes() {
    let html = r##"<!doctype html><html><body><input id="field"><div id="pop" popover>p</div><div id="log">-</div>
<script>
  document.getElementById('pop').showPopover();
  window.ask = function () {
    var n = document.getElementById('field').__nodeId;
    document.getElementById('log').textContent =
      [__quietKey(n, 'keydown', 'a', false, false), __quietKey(n, 'keydown', 'Escape', false, false)].join(',');
  };
  ask();
</script></body></html>"##;
    let fonts = FontContext::new();
    let mut p = manuk_page::Page::load(html, "https://quiet.test/", &fonts, 800.0);
    let node = |p: &manuk_page::Page, s: &str| {
        manuk_css::query_selector_all(p.dom(), p.dom().root(), s)[0]
    };
    let log = node(&p, "#log");
    assert_eq!(
        p.dom().text_content(log),
        "true,false",
        "quiet for a, loud for Escape"
    );
    let field = node(&p, "#field");
    let pop = node(&p, "#pop");
    let open = |p: &manuk_page::Page| {
        p.dom()
            .element(pop)
            .unwrap()
            .attr("data-manuk-popover-open")
            .is_some()
    };
    assert!(open(&p), "popover opened");
    p.dispatch_key(field, "keydown", "a", &fonts, 800.0);
    assert!(open(&p), "`a` leaves it open");
    p.dispatch_key(field, "keydown", "Escape", &fonts, 800.0);
    assert!(!open(&p), "Escape still closes through the engine listener");
}
