//! SpiderMonkey backend — the ONLY place in `manuk-js` that names `mozjs::` (W7.T0.a, TRACK-R §3 step 1).
//! `SpiderMonkeyEngine` is the sole impl of [`crate::JsEngine`]. Public paths are unchanged: lib.rs re-exports
//! every module below, so `manuk_js::dom_bindings` etc. still resolve.

#[cfg(feature = "_sm")]
pub mod hardening;

#[cfg(feature = "_sm")]
pub mod runtime;
pub mod spidermonkey;

/// D3 Step-0 prototype: an `Element.textContent`-style binding over the arena DOM.
#[cfg(feature = "_sm")]
pub mod bindings_prototype;

#[cfg(feature = "_sm")]
pub mod dom_bindings;
/// D3 hand-written DOM binding subset (jQuery-core methods) over the arena DOM.
/// N9 — a custom promise job queue, so native `Promise` reactions run through our
/// event loop (the embedder `JS::JobQueue` hook; no SpiderMonkey internals).
#[cfg(feature = "_sm")]
pub mod job_queue;

/// N2 — the History API JS bindings (pushState/replaceState/popstate/hashchange).
#[cfg(feature = "_sm")]
pub mod history_bindings;

/// D3 events tranche: the HTML event loop (microtasks + macrotasks/`setTimeout`).
#[cfg(feature = "_sm")]
pub mod event_loop;

/// W4.E3.a — on-disk stencil cache for page scripts.
#[cfg(feature = "_sm")]
pub mod stencil_cache;

/// The watchdog thread that lets the drain budget PREEMPT a single long-running task, rather than
/// only bound a chain of short ones. See the module docs — registration alone is inert (t1197).
#[cfg(feature = "_sm")]
pub mod watchdog;

/// R3.4 — embedder-owned SpiderMonkey helper pool that can be quiesced for a post-load `fork()`.
#[cfg(feature = "_sm")]
pub mod forkpool;

#[cfg(feature = "_sm")]
mod engine {
    use super::spidermonkey;
    use crate::{JsEngine, JsError, JsRuntime};

    /// The SpiderMonkey (mozjs) implementation of [`JsEngine`] — the only one.
    pub struct SpiderMonkeyEngine;

    impl JsEngine for SpiderMonkeyEngine {
        fn name(&self) -> &'static str {
            "spidermonkey"
        }
        fn available(&self) -> bool {
            spidermonkey::engine_available()
        }
        fn new_runtime(&self) -> Result<Box<dyn JsRuntime>, JsError> {
            spidermonkey::SpiderMonkeyRuntime::new().map(|r| Box::new(r) as Box<dyn JsRuntime>)
        }
        fn shutdown(&self) {
            spidermonkey::shutdown_engine();
        }
    }
}
#[cfg(feature = "_sm")]
pub use engine::SpiderMonkeyEngine;
