//! N2 — the **History API** (`pushState` / `replaceState` / `go` / `popstate` /
//! `hashchange`), bound over N1's one [`SessionHistory`].
//!
//! The spec rules this enforces, exactly (WHATWG HTML §7.2, nav-history-apis):
//!
//! * `pushState(data, unused, url)` appends a session-history entry;
//!   `replaceState(data, unused, url)` mutates the current one.
//! * **Neither fetches or loads anything.** The document URL changes; the document does
//!   not. This is the entire reason client-side routing works, and it is why there is no
//!   network call anywhere below.
//! * **Neither fires `popstate`.** `popstate` fires only on *traversal* (`back`/`forward`/
//!   `go`). Frameworks depend on this asymmetry — firing it on `pushState` would make a
//!   router recurse.
//! * The target URL must be **same-origin** with the current document, else `SecurityError`.
//! * A traversal whose URL differs from the current one *only in fragment* additionally
//!   fires `hashchange`.
//!
//! **Why this needs no engine work:** the History API is pure host state. Nothing here
//! touches SpiderMonkey's JIT, GC, or sandbox — it is `JS_DefineFunction` /
//! `JS_DefineProperty1` over a reserved-slot host pointer, the sanctioned embedding
//! surface, exactly as `dom_bindings` does. The model ([`SessionHistory`]) is not
//! feature-gated at all; only these bindings are.
//!
//! **Documented gaps (not faked):** `history.scrollRestoration` is absent; state objects
//! are round-tripped through JSON, so non-JSON-serializable values (functions, cycles,
//! `Map`) are lost rather than structured-cloned — the spec calls for StructuredClone;
//! the Navigation API (`navigation.navigate`, `navigate` events) is out of scope.

use std::ffi::c_void;

use crate::binding::{
    js_string_literal as escape_js, AccessorSpec, BindingHost, CallCx, ClassSpec, JsThrow,
    MethodSpec, Val,
};
pub use crate::history_host::{HistoryHost, TraversalEvents};

fn host<'a>(cx: &dyn CallCx) -> Option<&'a mut HistoryHost> {
    // SAFETY: `install` stores a `*mut HistoryHost` the embedder keeps alive for the realm.
    unsafe { cx.this_as::<HistoryHost>() }
}

fn opt_string_arg(cx: &mut dyn CallCx, i: usize) -> Option<String> {
    match cx.arg(i) {
        Val::Str(s) => Some(s),
        _ => None,
    }
}

// ---- natives ----

fn history_push_state(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    let Some(host) = host(cx) else {
        return Ok(Val::Undefined);
    };
    let state = cx.json_arg(0);
    let url = opt_string_arg(cx, 2);
    // NOTE: no fetch, no popstate. Both are load-bearing spec requirements.
    host.push_state(&state, url.as_deref())
        .map(|()| Val::Undefined)
        .map_err(JsThrow)
}

fn history_replace_state(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    let Some(host) = host(cx) else {
        return Ok(Val::Undefined);
    };
    let state = cx.json_arg(0);
    let url = opt_string_arg(cx, 2);
    host.replace_state(&state, url.as_deref())
        .map(|()| Val::Undefined)
        .map_err(JsThrow)
}

/// Shared by `go`/`back`/`forward`: traverse, then fire the events the spec requires.
fn do_traverse(cx: &mut dyn CallCx, delta: i64) -> Result<Val, JsThrow> {
    let Some(host) = host(cx) else {
        return Ok(Val::Undefined);
    };
    // An out-of-range traversal moves nowhere and fires nothing.
    let Some(events) = host.traverse(delta) else {
        return Ok(Val::Undefined);
    };
    let state = host.state_json().to_string();
    let url = host.current_url().to_string();

    // `popstate` always; `hashchange` too when only the fragment changed.
    let mut script = format!(
        "globalThis.__fireWindowEvent('popstate', {{type:'popstate', state: JSON.parse({})}});",
        escape_js(&state)
    );
    if events == TraversalEvents::PopStateAndHashChange {
        script.push_str(&format!(
            "globalThis.__fireWindowEvent('hashchange', {{type:'hashchange', newURL: {}}});",
            escape_js(&url)
        ));
    }
    cx.eval(&script);
    Ok(Val::Undefined)
}

fn history_go(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    let delta = match cx.arg(0) {
        Val::Int(n) => n as i64,
        Val::Num(d) => d as i64,
        _ => 0,
    };
    do_traverse(cx, delta)
}
fn history_back(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    do_traverse(cx, -1)
}
fn history_forward(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    do_traverse(cx, 1)
}

fn history_length_get(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    Ok(Val::Int(host(cx).map(|h| h.len()).unwrap_or(0) as i32))
}

fn history_state_get(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    let json = host(cx)
        .map(|h| h.state_json().to_string())
        .unwrap_or_else(|| "null".to_string());
    if cx.eval_return(&format!("JSON.parse({})", escape_js(&json))) {
        Ok(Val::AlreadySet)
    } else {
        Ok(Val::Undefined)
    }
}

fn location_href_get(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    Ok(Val::Str(
        host(cx)
            .map(|h| h.current_url().to_string())
            .unwrap_or_default(),
    ))
}
fn location_pathname_get(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    Ok(Val::Str(
        host(cx)
            .map(|h| h.current_url().path().to_string())
            .unwrap_or_default(),
    ))
}
fn location_search_get(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    Ok(Val::Str(
        host(cx)
            .map(|h| {
                h.current_url()
                    .query()
                    .map(|q| format!("?{q}"))
                    .unwrap_or_default()
            })
            .unwrap_or_default(),
    ))
}
fn location_hash_get(cx: &mut dyn CallCx) -> Result<Val, JsThrow> {
    Ok(Val::Str(
        host(cx)
            .map(|h| {
                h.current_url()
                    .fragment()
                    .map(|f| format!("#{f}"))
                    .unwrap_or_default()
            })
            .unwrap_or_default(),
    ))
}

pub static HISTORY_CLASS: ClassSpec = ClassSpec {
    name: c"History",
    methods: &[
        MethodSpec {
            name: c"pushState",
            nargs: 3,
            f: history_push_state,
        },
        MethodSpec {
            name: c"replaceState",
            nargs: 3,
            f: history_replace_state,
        },
        MethodSpec {
            name: c"go",
            nargs: 1,
            f: history_go,
        },
        MethodSpec {
            name: c"back",
            nargs: 0,
            f: history_back,
        },
        MethodSpec {
            name: c"forward",
            nargs: 0,
            f: history_forward,
        },
    ],
    accessors: &[
        AccessorSpec {
            name: c"length",
            getter: history_length_get,
        },
        AccessorSpec {
            name: c"state",
            getter: history_state_get,
        },
    ],
};

pub static LOCATION_CLASS: ClassSpec = ClassSpec {
    name: c"Location",
    methods: &[],
    accessors: &[
        AccessorSpec {
            name: c"href",
            getter: location_href_get,
        },
        AccessorSpec {
            name: c"pathname",
            getter: location_pathname_get,
        },
        AccessorSpec {
            name: c"search",
            getter: location_search_get,
        },
        AccessorSpec {
            name: c"hash",
            getter: location_hash_get,
        },
    ],
};

/// The JS-side window-event shim: `addEventListener` + `on<type>` handlers, driven by
/// `__fireWindowEvent`. Kept in JS so the natives never have to root a callback.
const WINDOW_EVENTS_SHIM: &str = r#"
globalThis.__winListeners = globalThis.__winListeners || {};
globalThis.addEventListener = function (type, fn) {
  (globalThis.__winListeners[type] = globalThis.__winListeners[type] || []).push(fn);
};
globalThis.removeEventListener = function (type, fn) {
  var l = globalThis.__winListeners[type] || [];
  var i = l.indexOf(fn);
  if (i >= 0) l.splice(i, 1);
};
globalThis.__fireWindowEvent = function (type, ev) {
  var n = 0;
  var h = globalThis['on' + type];
  if (typeof h === 'function') { h(ev); n++; }
  var l = globalThis.__winListeners[type] || [];
  for (var i = 0; i < l.length; i++) { l[i](ev); n++; }
  return n;
};
"#;

/// Install `history` and `location` on the realm's global, backed by `host`.
///
/// # Safety
/// `host` must outlive the realm (the reflectors hold a raw pointer to it), and the embedder must not move it.
/// Single-threaded use, as with `dom_bindings`.
pub unsafe fn install(b: &mut dyn BindingHost, host: *mut HistoryHost) -> Result<(), String> {
    // The window-event shim must exist before any traversal can fire into it.
    b.eval(WINDOW_EVENTS_SHIM, c"history.js")
        .map_err(|_| "installing the window-event shim failed".to_string())?;
    b.install_instance(&HISTORY_CLASS, host as *mut c_void, c"history")?;
    // location is read-only; enough for a router to observe the URL.
    b.install_instance(&LOCATION_CLASS, host as *mut c_void, c"location")
}
