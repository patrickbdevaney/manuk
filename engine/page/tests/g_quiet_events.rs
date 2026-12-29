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
    every_listener_kind_hears_every_input_path_event();
    an_unobserved_entry_is_not_dispatched_and_the_value_still_lands();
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

/// FL.P1.9.a: the input-path events (`input`, `beforeinput`, focus, `selectionchange`, `change`) are
/// skipped when unobserved. Each listener kind gets its own page, so a kind the quiet check forgot shows.
fn every_listener_kind_hears_every_input_path_event() {
    const EVENTS: &str =
        "['beforeinput','input','focus','focusin','blur','focusout','selectionchange','change']";
    let kinds: [(&str, &str); 8] = [
        (
            "target",
            "EVENTS.forEach(t => f.addEventListener(t, () => note(t)))",
        ),
        (
            "capture-ancestor",
            "EVENTS.forEach(t => outer.addEventListener(t, () => note(t), true))",
        ),
        (
            "document",
            "EVENTS.forEach(t => document.addEventListener(t, () => note(t), true))",
        ),
        (
            "window",
            "EVENTS.forEach(t => window.addEventListener(t, () => note(t), true))",
        ),
        (
            "handleEvent",
            "EVENTS.forEach(t => f.addEventListener(t, { handleEvent: () => note(t) }))",
        ),
        (
            "property",
            "EVENTS.forEach(t => f['on' + t] = () => note(t))",
        ),
        (
            "attribute",
            "EVENTS.forEach(t => f.setAttribute('on' + t, \"note('\" + t + \"')\"))",
        ),
        (
            "shadow-host",
            "EVENTS.forEach(t => host.addEventListener(t, () => note(t), true))",
        ),
    ];
    let fonts = FontContext::new();
    for (kind, register) in kinds {
        let shadow = kind == "shadow-host";
        let html = format!(
            r##"<!doctype html><html><body><div id="outer"><input id="f"><div id="host"></div></div><input id="g"><div id="log">-</div>
<script>
  var EVENTS = {EVENTS}, seen = {{}};
  window.note = function (t) {{ seen[t] = true; document.getElementById('log').textContent = Object.keys(seen).sort().join(','); }};
  var outer = document.getElementById('outer'), host = document.getElementById('host'), f = document.getElementById('f');
  if ({shadow}) {{ f.remove(); f = document.createElement('input'); f.id = 'f'; host.attachShadow({{mode: 'open'}}).appendChild(f); }}
  {register};
  window.__f = f.__nodeId;
  document.getElementById('log').setAttribute('data-f', String(f.__nodeId));
</script></body></html>"##
        );
        let mut p = manuk_page::Page::load(&html, "https://quiet.test/", &fonts, 800.0);
        let node = |p: &manuk_page::Page, s: &str| {
            manuk_css::query_selector_all(p.dom(), p.dom().root(), s)[0]
        };
        let field = if shadow {
            let id: usize = p
                .dom()
                .element(node(&p, "#log"))
                .unwrap()
                .attr("data-f")
                .unwrap()
                .parse()
                .unwrap();
            manuk_dom::NodeId(id as _)
        } else {
            node(&p, "#f")
        };
        let other = node(&p, "#g");
        assert!(p.type_text(field, "Ada", 0.0, &fonts, 800.0), "{kind}");
        p.set_focus(Some(other), false, &fonts, 800.0);
        let log = node(&p, "#log");
        let log = p.dom().text_content(log);
        for want in [
            "beforeinput",
            "input",
            "focus",
            "focusin",
            "blur",
            "focusout",
            "selectionchange",
            "change",
        ] {
            assert!(
                log.split(',').any(|l| l == want),
                "{kind}: {want} not heard, log {log:?}"
            );
        }
        assert_eq!(
            p.dom().element(field).unwrap().attr("value"),
            Some("Ada"),
            "{kind}"
        );
    }
}

/// With nothing listening no dispatch runs at all (counted by wrapping `__dispatchEvent`; red with
/// `MANUK_NO_QUIET_INPUT=1`), and the value lands, replacing old text, also in a `type=email` field.
fn an_unobserved_entry_is_not_dispatched_and_the_value_still_lands() {
    let html = r##"<!doctype html><html><body><input id="f" value="old"><input id="m" type="email"><div id="log">0</div>
<script>
  var real = __dispatchEvent, seen = [];
  __dispatchEvent = function (nid, e) {
    var t = typeof e === 'string' ? e : e.type;
    if (/^(beforeinput|input|focus|focusin|blur|focusout|selectionchange|change)$/.test(t)) {
      seen.push(t);
      document.getElementById('log').textContent = seen.join(',');
    }
    return real(nid, e);
  };
</script></body></html>"##;
    let fonts = FontContext::new();
    let mut p = manuk_page::Page::load(html, "https://quiet.test/", &fonts, 800.0);
    let node = |p: &manuk_page::Page, s: &str| {
        manuk_css::query_selector_all(p.dom(), p.dom().root(), s)[0]
    };
    let (f, m) = (node(&p, "#f"), node(&p, "#m"));
    assert!(p.type_text(f, "Ada", 0.0, &fonts, 800.0));
    assert!(p.type_text(m, "a@b.co", 0.0, &fonts, 800.0));
    let value = |p: &manuk_page::Page, n| {
        p.dom()
            .element(n)
            .unwrap()
            .attr("value")
            .map(str::to_string)
    };
    assert_eq!(value(&p, f).as_deref(), Some("Ada"));
    assert_eq!(value(&p, m).as_deref(), Some("a@b.co"));
    let log = node(&p, "#log");
    assert_eq!(
        p.dom().text_content(log),
        "0",
        "unobserved events were dispatched"
    );
}
