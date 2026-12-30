//! **Inline event-handler content attributes** — `onload`, `onclick`, `onsubmit`, and the rest.
//!
//! `<body onload="init()">`, `<button onclick="save()">`, `<form onsubmit="return validate()">`,
//! `<img onerror="this.src=fallback">`, `<a onclick="track()">`. Every one of these was **dead**: the
//! attribute was parsed and stored, and nothing ever compiled it into a handler. The button did nothing.
//! The form submitted raw. The page's `onload` bootstrap never ran.
//!
//! This is not a corner of the platform. It is one of the two oldest ways there are to attach behaviour
//! to markup, it predates `addEventListener` by a decade, and an enormous amount of the web — every
//! server-rendered form, every legacy admin panel, every email-client sandbox, every tutorial's first
//! example — still uses it as the *primary* mechanism.
//!
//! It surfaced from the encoding suite (767,003 subtests at 0%): WPT's decoder tests bootstrap with
//! `<body onload="showNodes(decoder)">`. `showNodes` was defined, the frame was loaded, the data was
//! readable — and `onload` never fired the call, so every file created zero subtests and reported as a
//! *timeout*. One dead attribute, the largest single area in WPT.
//!
//! ## The one rule that is not obvious
//!
//! **`on*` on `<body>` and `<frameset>` sets the *Window*'s handler, not the element's.**
//! `<body onload>` is `window.onload`; so are `onresize`, `onscroll`, `onblur`, `onfocus`, `onerror`,
//! `onhashchange`, `onpopstate`, `onstorage`, `onmessage`, `onbeforeunload`, `onunload`, `onpageshow`,
//! `onpagehide` and their kin. This is a real HTML parser rule, not an implementation shortcut, and it
//! is exactly the one the encoding suite depends on — `load` fires at the *window*, and a handler put on
//! the body element would never see it.
//!
//! Every other `on*`, and every window-mapped name on a non-body element, binds to the element via
//! `addEventListener`, which is where the dispatch machinery already looks.
//!
//! ## Compilation and scope
//!
//! The handler body is compiled with `event` as its parameter — `new Function('event', body)` — and
//! **lazily** (FL.P1.14, HTML "get the current value of the event handler"): `HTMLElement.prototype`
//! carries `on*` accessors that compile the attribute on the first read, which is either the page reading
//! `el.onclick` or the dispatcher reaching the node. A page with 1,500 `onclick` buttons an agent never
//! clicks compiles none of them and needs no reflector for any. The result is cached on the reflector
//! keyed by the attribute source, so `setAttribute` recompiles and `removeAttribute` yields null.
//! Still wired eagerly: `<body>`/`<frameset>`, non-HTML (SVG) elements, and names outside the accessor
//! list. `MANUK_LAZY_HANDLERS=eager` compiles every handler up front (the measurement control).
//!
//! The full HTML scope chain (the element, its form, the document on the `with` stack) is a deliberate
//! *non-goal* here: it is rarely used, it is a correctness hazard, and the common shape — a call to a
//! global, a reference to `event`, `this` being the element — is handled exactly. A handler that throws
//! is reported and swallowed.

/// Installed once per global. Exposes `__wireInlineHandlers()`, which the lifecycle calls at
/// DOMContentLoaded and again at load (idempotent).
pub const INLINE_HANDLERS_JS: &str = r#"
(function () {
  var g = globalThis;
  if (g.__wireInlineHandlers) return;

  // `on*` attributes that, on <body>/<frameset>, belong to the Window. This is the HTML spec's
  // "body element event handlers" set, plus the handful of UI events that are also window-scoped there.
  var WINDOW_EVENTS = {
    load: 1, unload: 1, beforeunload: 1, resize: 1, scroll: 1, blur: 1, focus: 1, error: 1,
    afterprint: 1, beforeprint: 1, hashchange: 1, languagechange: 1, message: 1, messageerror: 1,
    offline: 1, online: 1, pagehide: 1, pageshow: 1, popstate: 1, rejectionhandled: 1,
    storage: 1, unhandledrejection: 1
  };

  function compile(el, attr) {
    var code = el.getAttribute(attr);
    if (code == null) return null;
    try {
      // `event` is the sole formal parameter, matching the DOM. `this` is bound at call time.
      return new Function('event', code);
    } catch (e) {
      if (g.__reportError) g.__reportError(e);
      // A handler that will not even COMPILE must not be retried on every wiring pass, and must not
      // take out the elements after it. A no-op is the honest degraded form.
      return function () {};
    }
  }

  // The GlobalEventHandlers names that get a lazy accessor on `HTMLElement.prototype`.
  var LAZY_NAMES = ('abort auxclick beforeinput beforetoggle blur cancel canplay canplaythrough change ' +
    'click close contextmenu copy cuechange cut dblclick drag dragend dragenter dragleave dragover ' +
    'dragstart drop durationchange emptied ended error focus formdata input invalid keydown keypress ' +
    'keyup load loadeddata loadedmetadata loadstart mousedown mouseenter mouseleave mousemove mouseout ' +
    'mouseover mouseup paste pause play playing progress ratechange reset resize scroll scrollend ' +
    'securitypolicyviolation seeked seeking select selectstart slotchange stalled submit suspend ' +
    'timeupdate toggle volumechange waiting wheel animationstart animationend animationiteration ' +
    'transitionend pointerdown pointerup pointermove pointerenter pointerleave pointerover pointerout ' +
    'pointercancel gotpointercapture lostpointercapture touchstart touchend touchmove touchcancel').split(' ');

  function slot(el) {
    var c = el.__ihc;
    if (!c) { c = Object.create(null); Object.defineProperty(el, '__ihc', { value: c }); }
    return c;
  }

  function defineLazy(proto, type) {
    var attr = 'on' + type;
    // `body.onload` and kin belong to the Window (wired eagerly below): never compile them here, or
    // the handler would run at the body hop AND at the window.
    var windowy = WINDOW_EVENTS[type] === 1;
    Object.defineProperty(proto, attr, {
      configurable: true,
      enumerable: true,
      get: function () {
        if (this === proto || this == null) throw new TypeError('Illegal invocation');
        var c = this.__ihc && this.__ihc[attr];
        if (windowy && (this.tagName === 'BODY' || this.tagName === 'FRAMESET')) return c ? c.fn : null;
        var src = this.getAttribute ? this.getAttribute(attr) : null;
        if (c && c.src === src) return c.fn;
        if (src === null) return null;
        // A document with no browsing context (DOMParser, `createHTMLDocument`) has scripting
        // disabled: its attribute is never compiled.
        var owner = this.ownerDocument;
        if (owner && owner !== g.document) return null;
        var fn = compile(this, attr);
        slot(this)[attr] = { src: src, fn: fn };
        return fn;
      },
      set: function (v) {
        if (this === proto || this == null) throw new TypeError('Illegal invocation');
        if (typeof v !== 'function' && (v === null || typeof v !== 'object')) v = null;
        // Keyed by the attribute as it is now: a later `setAttribute` wins over the property.
        slot(this)[attr] = { src: this.getAttribute ? this.getAttribute(attr) : null, fn: v };
      }
    });
  }

  if (g.__protoHTMLElement) {
    for (var li = 0; li < LAZY_NAMES.length; li++) defineLazy(g.__protoHTMLElement, LAZY_NAMES[li]);
  }
  var LAZY_ARG = g.__protoHTMLElement ? LAZY_NAMES.join(' ') : '';

  g.__wireInlineHandlers = function () {
    // **Only the elements that actually carry an `on*` attribute**, found by a single arena walk in Rust
    // (`__inlineHandlerNodes`). This deliberately avoids `document.querySelectorAll('*')`: iterating the
    // whole tree from JS and touching each element forces a reflector for every node, and with the
    // reflection layer installed that mass access trips a pathological re-entrancy that overflows the
    // stack — a Bar 0 crash. The native returns the handful of real matches and nothing else.
    var els;
    try { els = g.__inlineHandlerNodes ? g.__inlineHandlerNodes(LAZY_ARG) : []; } catch (e) { return; }
    for (var i = 0; i < els.length; i++) {
      var el = els[i];
      var names;
      try { names = el.getAttributeNames ? el.getAttributeNames() : []; } catch (e) { continue; }
      var tag = (el.tagName || '').toUpperCase();
      var isBody = (tag === 'BODY' || tag === 'FRAMESET');
      for (var j = 0; j < names.length; j++) {
        var name = names[j];
        if (name.length < 3 || name.slice(0, 2) !== 'on') continue;
        var type = name.slice(2);
        // Compile-once, cached on the element. The reflector identity cache guarantees one object per
        // node, so an expando here is a correct per-node "already wired" mark — no global set needed.
        var mark = '__ih_' + name;
        if (el[mark]) continue;

        if (isBody && WINDOW_EVENTS[type]) {
          // <body onload> IS window.onload. Bind `this` to the window, as the spec does for a handler
          // that migrated to the Window object.
          var fn = compile(el, name);
          if (fn) {
            el[mark] = fn;
            (function (f) { g['on' + type] = function (ev) { return f.call(g, ev); }; })(fn);
          }
        } else {
          var hf = compile(el, name);
          if (hf) {
            el[mark] = hf;
            // ⚠⚠⚠ **THE EVENT-HANDLER IDL ATTRIBUTE, NOT `addEventListener`.** The content attribute
            // and the property are the SAME handler in HTML — `<div onclick="f()">` must make
            // `typeof div.onclick === 'function'`, and assigning `div.onclick = g` must REPLACE the
            // markup's handler rather than run alongside it. Registering the compiled body as an
            // anonymous listener satisfied the first half (it fired) and silently failed the second:
            // the property read `undefined`, so `var prev = el.onerror; el.onerror = wrap(prev)` —
            // the chaining idiom every analytics and error-reporting snippet is built out of — lost
            // the page's own handler, and `if (el.onload)` feature checks answered no.
            //
            // ⚠ It must be the property INSTEAD OF, never as well as: this engine's dispatcher already
            // invokes `on<type>` beside the registered listeners (measured — `d.onclick = fn;
            // d.click()` fires once), so doing both would fire an inline handler TWICE.
            //
            // ⚠ No wrapper closure. The dispatcher binds `this` to the element for a handler
            // property (measured: `this.id` is the element's own id inside a bubbled handler), so
            // wrapping would only hide the function the page is entitled to read back.
            try { el['on' + type] = hf; } catch (e) {
              // A name the reflector will not accept as a property must still FIRE. Falling back to
              // a listener loses the reflection and keeps the behaviour, which is the right way round.
              (function (element, handler) {
                try {
                  element.addEventListener(type, function (ev) { return handler.call(element, ev); });
                } catch (e2) {}
              })(el, hf);
            }
          }
        }
      }
    }
  };
})();
"#;
