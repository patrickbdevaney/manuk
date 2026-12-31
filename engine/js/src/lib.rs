//! manuk-js — the JavaScript runtime boundary and Web API bindings.
//!
//! # Modification boundary (read CLAUDE.md § "before touching the JS engine")
//!
//! This crate **configures and binds to** SpiderMonkey (via `mozjs`, the same path
//! Servo uses — *not* V8). It must never patch SpiderMonkey's JIT (Warp/Ion) or GC
//! internals, nor alter how untrusted JS is sandboxed. Those are "come back to the
//! human" boundaries: JIT miscompilation is historically the largest source of
//! exploitable browser RCE, and the reason SpiderMonkey is trustworthy is years of
//! adversarial fuzzing this project has no equivalent of. Everything here stays in
//! the well-specified, low-blast-radius FFI/binding layer.
//!
//! # Phase note
//!
//! The current phase is a GUI browser with **no** LLM/agent code and no script
//! execution requirement. The default [`new_runtime`] therefore returns
//! [`NoScriptRuntime`], a no-op. Real script execution is opt-in via the
//! `spidermonkey` cargo feature, which is compiled and proven to build but not on
//! the default path.

/// A minimal JS value surfaced across the FFI boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum JsValue {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
}

/// A script evaluation error (parse/throw/engine).
#[derive(Clone, Debug)]
pub struct JsError {
    pub message: String,
}

impl std::fmt::Display for JsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "JS error: {}", self.message)
    }
}
impl std::error::Error for JsError {}

/// The pluggable JS engine boundary. Implementations own a runtime + global.
///
/// The DOM/Web API surface (the large-volume follow-on called out in CLAUDE.md) is
/// installed onto the runtime's global by the binding layer; see [`bindings`].
pub trait JsRuntime {
    /// Evaluate `source` (named `filename` for diagnostics) and return its value.
    fn eval(&mut self, source: &str, filename: &str) -> Result<JsValue, JsError>;

    /// Human-readable name of the backing engine, for diagnostics/about pages.
    fn engine_name(&self) -> &'static str;

    /// Run a full garbage collection **now**, synchronously.
    ///
    /// This is not a tuning knob, it is a leak valve, and it exists because of a measured one:
    /// [`eval`](JsRuntime::eval) creates a **fresh global and realm per call** (which is what makes
    /// it a clean isolation boundary), and SpiderMonkey's incremental GC will not reclaim them
    /// against a caller that never yields. A batch embedder — a conformance runner, a script-eval
    /// service — therefore grows without bound: measured at **14.7 GB RSS after 14,000 evaluations**,
    /// on its way to taking the machine with it (tick 546).
    ///
    /// Default no-op, so a JS-less build and any future engine stay correct without implementing it.
    fn gc(&mut self) {}
}

/// Process-level engine boundary (TRACK-R §2, W7.T0.a). impls: `sm::SpiderMonkeyEngine` (default) and `ownjs_engine::OwnJsEngine`; callers that
/// need "which engine, is it alive, tear it down" go through this instead of naming SpiderMonkey. The realm-level
/// `JsRealm`/`HostHooks`/`ClassSpec` layers of the sketch are later steps (W7.T0.b+).
pub trait JsEngine {
    /// Engine name for diagnostics.
    fn name(&self) -> &'static str;
    /// Whether script can run in this process right now (see [`js_available`]).
    fn available(&self) -> bool;
    /// Build a fresh evaluation runtime.
    fn new_runtime(&self) -> Result<Box<dyn JsRuntime>, JsError>;
    /// Tear the engine down before process exit (owns the teardown-order rule, ADR-009).
    fn shutdown(&self);
}

pub mod ownjs_engine;

/// FL.J2: which engine and tier each script context gets.
pub mod policy;

/// The default runtime: executes nothing. Correct for the GUI-only, no-JS phase —
/// `<script>` content is parsed into the DOM but not run.
#[derive(Debug, Default)]
pub struct NoScriptRuntime {
    ignored: usize,
}

impl NoScriptRuntime {
    pub fn new() -> Self {
        Self::default()
    }
    /// How many scripts have been handed to (and ignored by) this runtime.
    pub fn ignored_count(&self) -> usize {
        self.ignored
    }
}

impl JsRuntime for NoScriptRuntime {
    fn eval(&mut self, _source: &str, filename: &str) -> Result<JsValue, JsError> {
        self.ignored += 1;
        tracing::debug!(%filename, "script ignored (NoScriptRuntime; JS disabled this phase)");
        Ok(JsValue::Undefined)
    }
    fn engine_name(&self) -> &'static str {
        "none (script execution disabled for the GUI-only phase)"
    }
}

/// Construct the active JS runtime. Returns SpiderMonkey when the `spidermonkey`
/// feature is enabled, otherwise the no-op [`NoScriptRuntime`].
pub fn new_runtime() -> Box<dyn JsRuntime> {
    #[cfg(feature = "_sm")]
    {
        match sm::SpiderMonkeyEngine.new_runtime() {
            Ok(rt) => return rt,
            Err(e) => {
                tracing::error!("SpiderMonkey init failed ({e}); falling back to NoScriptRuntime");
            }
        }
    }
    Box::new(NoScriptRuntime::new())
}

/// Web API / DOM bindings surface.
///
/// This is where `manuk_dom::Dom` is projected into the JS runtime as `document`,
/// `Element`, `Node`, etc., generated from WebIDL and verified per-API against WPT
/// (CLAUDE.md § DOM). It is intentionally a stub in this phase — the trait boundary
/// and crate wiring exist so the binding work has a home that does not entangle the
/// parse/layout path with the JS engine.
pub mod bindings {
    use manuk_dom::Dom;

    /// Marker for a not-yet-installed Web API surface. Real bindings will install
    /// `document` and the DOM interface objects onto a runtime global.
    pub struct WebApiSurface<'a> {
        pub document: &'a Dom,
    }

    impl<'a> WebApiSurface<'a> {
        pub fn new(document: &'a Dom) -> Self {
            WebApiSurface { document }
        }
    }
}

/// Run a document's inline `<script>`s against its DOM, mutating the arena in place, using a
/// **process/thread-global** SpiderMonkey runtime created once on first use.
///
/// The runtime is intentionally leaked (never dropped): dropping and re-creating a
/// SpiderMonkey `Runtime` in one process is unsupported and crashes on teardown, so a
/// single long-lived runtime is both the correct model and the way to avoid that. Each
/// document gets a fresh global (the navigation model). Returns how many scripts ran.
///
/// A no-op returning `Ok(0)` when built without the `spidermonkey` feature (the default),
/// so the parse/layout path is unchanged for JS-less builds.
///
/// `layout` maps each element's `NodeId` to its border box `[x, y, width, height]` from a
/// pre-script layout snapshot, so `element.getBoundingClientRect()` returns real geometry.
/// The one SpiderMonkey [`Runtime`] per thread (the UI thread, in the shell). Shared by every
/// JS entry point so load and later event dispatch reach the same runtime (SpiderMonkey is
/// thread-affine; one live runtime per thread). Held in `ManuallyDrop` — leaked deliberately
/// for the process lifetime, since tearing a runtime down mid-process is the fragile path.

/// Tear the thread's JS runtime down **before the process exits**.
///
/// SpiderMonkey installs an `atexit` handler. If the process exits with a live `JSContext`, that
/// handler runs against a context nobody destroyed and **segfaults** — after `main` has returned, so
/// the exit code is 139 and the output looks perfectly fine. That is not a cosmetic crash: it aborts
/// the rest of the exit handlers, which is where a browser flushes its cookie jar and `localStorage`
/// to the profile. A crash on the way out is how a browser silently loses a user's data (ADR-009).
///
/// Call this once, last, after every `Page` (and therefore every `PageContext`) has been dropped —
/// dropping a rooted JS object *after* its runtime is gone would crash in turn.
/// **`nomodule` — the script a module-capable browser MUST NOT RUN, and we were running it.**
///
/// ⚠⚠⚠ **THIS IS THE ANGULAR CLI SHAPE, AND IT DOUBLE-BOOTSTRAPS THE APP.** Differential loading
/// ships every build twice and lets the browser pick exactly one:
///
/// ```html
///   <script src="main-es2015.…js" type="module"></script>
///   <script src="main-es5.…js"    nomodule defer></script>
/// ```
///
/// A browser that understands `type="module"` runs the first and **skips the second**; one that does
/// not sees `type="module"` as an unknown type, skips the first, and runs the second. The choice is
/// made by two mutually exclusive rules, and we were honouring only one of them — so we ran **both
/// halves of the same application**, which is not a slow page but a broken one: two framework
/// runtimes racing over one root element.
///
/// The rule, from HTML's *prepare the script element* (step 12): *if the element has a `nomodule`
/// content attribute **and** its script block's type is "classic", then return* — do not fetch, do
/// not execute. It applies to CLASSIC scripts only; `nomodule` on a `type="module"` element is inert
/// and must be ignored, which is the one way this predicate can be actively wrong.
///
/// **One rule, ONE implementation** (t720-724), because the decision is needed at two different
/// stages in two different crates: `fetch_external_scripts` (manuk-page) must not spend the load
/// budget downloading a bundle it will not run, and `collect_inline_scripts` (this crate) must not
/// execute an inline one. Both call this.
pub fn script_is_nomodule_classic(ty: Option<&str>, has_nomodule: bool) -> bool {
    if !has_nomodule {
        return false;
    }
    // "classic" is the empty/absent type and the JavaScript MIME types; anything else is either a
    // module (handled above) or a data block the script path never runs anyway.
    !ty.unwrap_or("").trim().eq_ignore_ascii_case("module")
}

/// Every `<canvas>` a script has drawn into since the last call: `(node id, width, height, RGBA8)`.
///
/// Non-premultiplied RGBA8 — the exact shape `manuk_paint::DecodedImage` wants — so the host can drop
/// these straight into the image map an `<img>` lands in, and the painter never has to know that a
/// canvas exists. Empty without the JS feature, which is correct: no scripts, nothing drawn.
pub fn canvas_bitmaps() -> Vec<(u64, u32, u32, Vec<u8>)> {
    #[cfg(feature = "_sm")]
    {
        canvas::take_dirty()
    }
    #[cfg(not(feature = "_sm"))]
    {
        Vec::new()
    }
}

/// Drain the `<img>` nodes whose pixels arrived since the last call — see
/// [`canvas::take_pending_image_loads`]. Empty without the JS feature, which is correct: no scripts,
/// nobody to notify.
pub fn take_pending_image_loads() -> Vec<u64> {
    #[cfg(feature = "_sm")]
    {
        canvas::take_pending_image_loads()
    }
    #[cfg(not(feature = "_sm"))]
    {
        Vec::new()
    }
}

/// Is an `<img>` `load` event waiting? Always `false` without the JS feature.
pub fn has_pending_image_loads() -> bool {
    #[cfg(feature = "_sm")]
    {
        canvas::has_pending_image_loads()
    }
    #[cfg(not(feature = "_sm"))]
    {
        false
    }
}

/// Pixels a host publishes as a `drawImage` source, shared by reference. `rgba` is **non-premultiplied**.
///
/// Lives at the crate root, not in `canvas`: hosts name it in builds without a JS engine too, where
/// `canvas` does not exist.
pub trait SourceBits {
    fn rgba(&self) -> &[u8];
}

/// **The mirror of [`canvas_bitmaps`]** — hand a decoded image *in*, so `ctx.drawImage(img, …)` has
/// something to draw. Keyed by the `<img>` element's `NodeId`, non-premultiplied RGBA8.
///
/// Idempotent, so the host can call it for every loaded image on every script round without thinking
/// about which ones it has already sent; re-publishing the same node at the same size is dropped inside.
/// A no-op without the JS feature, which is correct: no scripts, nothing to draw with.
#[allow(unused_variables)]
pub fn publish_image_source(node: u64, width: u32, height: u32, rgba: std::rc::Rc<dyn SourceBits>) {
    #[cfg(feature = "_sm")]
    {
        canvas::publish_source(node, width, height, rgba);
    }
}

/// FL.H1.10.d: an `<img>` fetch failed; the next delivery rejects its `decode()` and fires `error`.
pub fn queue_image_error(node: u64) {
    #[cfg(feature = "_sm")]
    {
        canvas::queue_image_error(node);
    }
    #[cfg(not(feature = "_sm"))]
    let _ = node;
}

/// W7.P2: forget every canvas and every published `drawImage` source of the document being navigated away
/// from. `canvas::reset` existed for this and nothing called it, so each page's decoded images (an `Rc`
/// per image in `RAW_SOURCES`) plus a premultiplied copy (`SOURCES`) stayed resident for the life of the
/// process: ~28 MB after a w3c/mdn walk, under a later 25 MB form page. Call it only when no page on this
/// thread is live (the agent drops its page first).
pub fn reset_canvases() {
    #[cfg(feature = "_sm")]
    canvas::reset();
}

/// W7.P1.a.a: collect the dropped document's realm now (see `sm::runtime::collect_garbage`). `MANUK_NO_NAV_GC=1`
/// skips it (the gate's mutant: the release reverted).
pub fn collect_garbage() {
    #[cfg(feature = "_sm")]
    if std::env::var_os("MANUK_NO_NAV_GC").is_none() {
        sm::runtime::collect_garbage();
    }
}

thread_local! {
    static GC_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// FL.P1.3.a: note that a dropped document's realm is garbage but leave the collection for idle time.
pub fn defer_gc() {
    GC_PENDING.with(|c| c.set(true));
}

/// FL.P1.3.a: whether a deferred collection is waiting.
pub fn gc_pending() -> bool {
    GC_PENDING.with(|c| c.get())
}

/// FL.P1.3.a: run the deferred collection (if any). Returns whether one ran. Safe between jobs: no JS is executing.
pub fn run_pending_gc() -> bool {
    if GC_PENDING.with(|c| c.replace(false)) {
        collect_garbage();
        true
    } else {
        false
    }
}

/// ⚠⚠⚠ **WHETHER JAVASCRIPT CAN RUN AT ALL IN THIS PROCESS RIGHT NOW — ASK BEFORE CONCLUDING THAT A
/// SCRIPT "RAN AND DID NOTHING".**
///
/// SpiderMonkey's engine may be initialised once per process and `JS_ShutDown()` is terminal, so the
/// **first thread to exit** tears it down for everyone. A `Page` built on any later thread is
/// constructed successfully, parses fine, lays out fine — and its `<script>` elements never execute.
/// The error is produced (`"SpiderMonkey has already been shut down in this process"`) and swallowed
/// on the way out, so the observable is a page that simply looks like the script did nothing.
///
/// ⭐ **`libtest` spawns a thread per `#[test]`, INCLUDING at `--test-threads=1`.** So in any test
/// binary with more than one test, exactly one test gets working JS and the rest silently do not —
/// and *which* one is thread-scheduling order. That is the real reason gates are one-`#[test]`-per-
/// binary; it was a workaround for this, never a style choice.
///
/// ⚠ It cannot be fixed by keeping the engine alive: measured at t1341, a second thread building a
/// `Page` while the first is parked and still holding its engine **segfaults**. One JS thread per
/// process is the constraint.
pub fn js_available() -> bool {
    #[cfg(feature = "_sm")]
    {
        spidermonkey::engine_available()
    }
    #[cfg(not(feature = "_sm"))]
    {
        false
    }
}

/// Build this thread's SpiderMonkey runtime now instead of on the first script (PERF.1.4).
///
/// `JSEngine::init` + `Runtime::new` cost ~18 ms of CPU on a page's critical path, and the caller
/// that knows a navigation is about to start can pay it while the document request is in flight.
/// Same thread-affinity rule as every other entry point: call it on the thread that will run the
/// page's scripts (one JS thread per process). A build without a JS engine, or one whose engine is
/// already shut down, does nothing.
///
/// ⚠ This does NOT arm the teardown guard: it must register after every thread-local the page's
/// scripts create, or exit aborts. The caller MUST pair it with [`prewarm_settle`] once the load is
/// over (on every path), or a page that never runs a script exits with a live context.
pub fn prewarm() {
    #[cfg(feature = "_sm")]
    {
        // The A/B arm for `scripts/perf1-profile.py --env-b`: same binary, no head start.
        if std::env::var_os("MANUK_NO_PREWARM").is_some() {
            return;
        }
        // One JS thread per process: if another thread owns the engine, a speculative runtime here
        // would be a second live one (SIGSEGV in a multi-threaded test harness).
        if spidermonkey::engine_owned_elsewhere() {
            return;
        }
        // Evaluate a trivial script in a throwaway global, the way the first real page would, so
        // mozjs registers its own lazily-created thread-locals now.
        sm::runtime::prewarm_global_eval();
    }
}

/// ns of the last [`prewarm`]'s sub-stages: [engine_handle, global_eval (incl. its own new global), precompile, new_global (JS_NewGlobalObject only, a prefix of global_eval)].
pub fn prewarm_sub_ns() -> [u64; 4] {
    #[cfg(feature = "_sm")]
    {
        let a = &sm::runtime::PREWARM_SUB_NS;
        let l = |i: usize| a[i].load(std::sync::atomic::Ordering::Relaxed);
        return [l(0), l(1), l(2), l(3)];
    }
    #[allow(unreachable_code)]
    [0; 4]
}

/// Arm the teardown guard for a runtime [`prewarm`] built, now that the load that used it is over.
/// Idempotent; a no-op when nothing was prewarmed.
pub fn prewarm_settle() {
    #[cfg(feature = "_sm")]
    {
        let built = spidermonkey::RUNTIME.with(|c| c.borrow().is_some());
        if built {
            spidermonkey::arm_teardown();
        }
    }
}

pub fn shutdown() {
    #[cfg(feature = "_sm")]
    {
        // Order matters — context, then handle, then `JS_ShutDown()` — and it is now stated once, in
        // `JsThread::drop`, instead of being re-derived by every caller. This just runs it early.
        spidermonkey::shutdown_engine();
    }
}

/// **ESM import-graph B1 rooting-harness self-check** — proves a module held only by the module
/// registry survives a full compacting GC with its private (resolved url) intact. Driven through
/// [`with_runtime`] so the runtime is PARKED and the process exits cleanly (`G_CLEAN_EXIT`) instead
/// of segfaulting at exit. Gated by `g_esm_module_registry`; the real check lives in
/// [`dom_bindings::esm_registry_gc_selftest_in_realm`].
pub fn esm_registry_gc_selftest() -> bool {
    #[cfg(feature = "_sm")]
    {
        with_runtime(|rt| {
            let cx = unsafe { rt.cx().raw_cx() };
            Ok(unsafe { dom_bindings::esm_registry_gc_selftest_in_realm(cx) })
        })
        .unwrap_or(false)
    }
    #[cfg(not(feature = "_sm"))]
    {
        // No JS engine in this build ⇒ no ES-module registry exists to root ⇒ the property is N/A, not
        // a failure (mirrors `canvas_bitmaps` / `publish_image_source`). The wall runs this WITH
        // `spidermonkey`, where it is fully RED-provable.
        true
    }
}

/// **ESM import-graph B2 resolve-hook self-check** — a two-module graph (`import { v } from './b.js'`)
/// links, evaluates, and the root sees the imported binding, proving the resolve hook resolves a
/// relative specifier against the importer's own url and returns the registered module. Driven through
/// [`with_runtime`] so the runtime is PARKED for a clean exit (`G_CLEAN_EXIT`). Gated by
/// `g_esm_import_graph`; the real check lives in [`dom_bindings::esm_import_graph_selftest_in_realm`].
pub fn esm_import_graph_selftest() -> bool {
    #[cfg(feature = "_sm")]
    {
        with_runtime(|rt| {
            let cx = unsafe { rt.cx().raw_cx() };
            Ok(unsafe { dom_bindings::esm_import_graph_selftest_in_realm(cx) })
        })
        .unwrap_or(false)
    }
    #[cfg(not(feature = "_sm"))]
    {
        // No JS engine ⇒ no import-graph loader ⇒ N/A, not a failure (mirrors `esm_registry_gc_selftest`).
        true
    }
}

/// **ESM import-graph B3 graph-loader self-check** — a three-module graph with an `a ↔ b` cycle is
/// discovered + fetched + registered by the population walk, then links, evaluates, and the root sees a
/// binding computed across the whole graph. Proves [`dom_bindings::esm_load_graph`] populates the
/// registry off a root module's `import`s (the loader half B2's resolve hook consumes) and terminates
/// the cycle via insert-before-recurse. Driven through [`with_runtime`] for a clean PARKED exit
/// (`G_CLEAN_EXIT`). Gated by `g_esm_import_graph`.
pub fn esm_graph_load_selftest() -> bool {
    #[cfg(feature = "_sm")]
    {
        with_runtime(|rt| {
            let cx = unsafe { rt.cx().raw_cx() };
            Ok(unsafe { dom_bindings::esm_graph_load_selftest_in_realm(cx) })
        })
        .unwrap_or(false)
    }
    #[cfg(not(feature = "_sm"))]
    {
        true
    }
}

/// **ESM import-graph B3b page-path self-check** — the real page module runner ([`run_module`], the
/// function `run_scripts` calls for a `<script type=module>`) consumes a pre-fetched module-graph
/// source map, links + evaluates a relative import, and clears the registry so nothing outlives the
/// call. Proves the page-path *consumption* seam the async pre-fetch pass fills. Driven through
/// [`with_runtime`] for a clean PARKED exit (`G_CLEAN_EXIT`). Gated by `g_esm_import_graph`.
pub fn esm_page_module_graph_selftest() -> bool {
    #[cfg(feature = "_sm")]
    {
        with_runtime(|rt| {
            let cx = unsafe { rt.cx().raw_cx() };
            Ok(unsafe { dom_bindings::esm_page_module_graph_selftest_in_realm(cx) })
        })
        .unwrap_or(false)
    }
    #[cfg(not(feature = "_sm"))]
    {
        // No JS engine ⇒ no page module runner ⇒ N/A, not a failure (mirrors the B1–B3 self-checks).
        true
    }
}

#[cfg(feature = "_sm")]
pub fn run_document_scripts(
    dom: &mut manuk_dom::Dom,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<usize, JsError> {
    with_runtime(|rt| {
        dom_bindings::run_scripts(rt, dom, layout, styles).map_err(|message| JsError { message })
    })
}

/// `window.open(...)` requests since the last call, each `(win_id, url)` — the host opens each as
/// a new tab/window (recording `win_id → tab` for `postMessage` routing). Empty without the JS
/// feature.
/// Does this page have a `scroll` listener or any observer? If not, the whole view-notification
/// path can be skipped — which for most pages it can.
#[cfg(feature = "_sm")]
pub fn wants_view_events(ctx: &PageContext) -> bool {
    with_runtime(|rt| Ok(ctx.wants_view_events(rt))).unwrap_or(false)
}

#[cfg(not(feature = "_sm"))]
pub fn wants_view_events(_ctx: &PageContext) -> bool {
    false
}

/// Tell the page its view changed (scroll / relayout): run the observers, fire `scroll`.
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn view_changed(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    scroll_y: f32,
    vw: f32,
    vh: f32,
    scrolled: bool,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.view_changed(rt, dom, scroll_y, vw, vh, scrolled, layout, styles)
            .map_err(|message| JsError { message })
    })
}

/// Publish the viewport's scroll offset + the focused element into the JS world before a re-entry.
#[cfg(feature = "_sm")]
pub fn set_view_state(scroll_x: f32, scroll_y: f32, active: Option<manuk_dom::NodeId>) {
    dom_bindings::set_view_state(scroll_x, scroll_y, active);
}

/// Publish only the focused element (`document.activeElement`), leaving scroll alone: a host that moves
/// focus without owning a viewport (the agent's `act focus`) must still let the page read it.
#[cfg(feature = "_sm")]
pub fn set_active_element(active: Option<manuk_dom::NodeId>) {
    dom_bindings::set_active_element(active);
}

#[cfg(not(feature = "_sm"))]
pub fn set_active_element(_active: Option<manuk_dom::NodeId>) {}

#[cfg(not(feature = "_sm"))]
pub fn set_view_state(_scroll_x: f32, _scroll_y: f32, _active: Option<manuk_dom::NodeId>) {}

/// Publish per-element scroll geometry for the coming script round:
/// `[scrollTop, scrollLeft, scrollHeight, scrollWidth, clientHeight, clientWidth]`.
///
/// The host owns the layout tree, so the host owns these numbers. They are *copied* rather than
/// borrowed because a script mutates them mid-round — `el.scrollTop = x` must be readable on the very
/// next line, and a virtualised list does exactly that.
#[cfg(feature = "_sm")]
pub fn set_scroll_geometry(g: std::collections::HashMap<manuk_dom::NodeId, [f32; 6]>) {
    dom_bindings::set_scroll_geometry(g);
}

/// W4.A4.a: nodes script attached a click-class listener to on the current page.
#[cfg(feature = "_sm")]
pub fn click_listener_nodes() -> Vec<manuk_dom::NodeId> {
    dom_bindings::click_listener_nodes()
}

#[cfg(not(feature = "_sm"))]
pub fn click_listener_nodes() -> Vec<manuk_dom::NodeId> {
    Vec::new()
}

#[cfg(not(feature = "_sm"))]
pub fn set_scroll_geometry(_g: std::collections::HashMap<manuk_dom::NodeId, [f32; 6]>) {}

/// Publish per-container scroll-snap candidates for the coming script round: `(xs, ys)` content-space
/// snap offsets, already clamped to the scrollable range, one list per axis (empty when the container
/// does not snap that axis).
///
/// The host owns the layout tree, so the host computes these; the JS `scrollLeft`/`scrollTop` setters
/// consume them to snap the mirror value at assignment time — measured Chrome lands the snap
/// SYNCHRONOUSLY (`el.scrollLeft = 130; el.scrollLeft` reads `100` on the same line). Recomputing snap
/// points inside the bindings (which hold no layout tree) would be the two-sources-of-truth trap.
#[cfg(feature = "_sm")]
pub fn set_snap_candidates(c: std::collections::HashMap<manuk_dom::NodeId, (Vec<f32>, Vec<f32>)>) {
    dom_bindings::set_snap_candidates(c);
}

#[cfg(not(feature = "_sm"))]
pub fn set_snap_candidates(_c: std::collections::HashMap<manuk_dom::NodeId, (Vec<f32>, Vec<f32>)>) {
}

/// **Publish every external stylesheet's text so the CSSOM can see it** — see
/// [`dom_bindings::set_external_css`].
#[cfg(feature = "_sm")]
pub fn set_external_css(c: std::collections::HashMap<String, String>) {
    dom_bindings::set_external_css(c);
}

#[cfg(not(feature = "_sm"))]
pub fn set_external_css(_c: std::collections::HashMap<String, String>) {}

/// **Publish each grid container's USED track sizes, `(columns, rows)` in px.**
///
/// `grid-template-columns` / `grid-template-rows` are among the few properties CSSOM §5.1 resolves to
/// the **used** value, so `getComputedStyle` on a 900px `repeat(3, 1fr)` grid must answer
/// `"300px 300px 300px"`. Only the host has laid the grid out, and the numbers come from a taffy trait
/// method whose default body is a no-op — which is why they were computed on every layout and reached
/// no caller until t1270.
///
/// A bare tuple for the same reason [`set_snap_candidates`] takes one: this crate has no
/// `manuk-layout` dependency and must not grow one.
#[cfg(feature = "_sm")]
pub fn set_grid_tracks(g: std::collections::HashMap<manuk_dom::NodeId, (Vec<f32>, Vec<f32>)>) {
    dom_bindings::set_grid_tracks(g);
}

#[cfg(not(feature = "_sm"))]
pub fn set_grid_tracks(_g: std::collections::HashMap<manuk_dom::NodeId, (Vec<f32>, Vec<f32>)>) {}

/// **Seed the `<script type=module>` NODE → source-url map (tick 617).**
///
/// A module's imports resolve against the MODULE's url. That is the document url for an inline root —
/// which is why `run_module` reading `DOC_URL` was right until an external module reached it. By then
/// `fetch_external_scripts` has inlined the source and dropped `src`, so the DOM can no longer say
/// where a module came from; this map is that record. Keyed by `NodeId::index()` to keep the JS crate's
/// public seam free of DOM types. Pairs with [`clear_module_node_bases`].
#[cfg(feature = "_sm")]
pub fn set_module_node_bases(bases: std::collections::HashMap<usize, String>) {
    dom_bindings::set_module_node_bases(bases);
}

#[cfg(not(feature = "_sm"))]
pub fn set_module_node_bases(_bases: std::collections::HashMap<usize, String>) {}

/// Drop the module node → url map after a page's deferred scripts have run.
#[cfg(feature = "_sm")]
pub fn clear_module_node_bases() {
    dom_bindings::clear_module_node_bases();
}

#[cfg(not(feature = "_sm"))]
pub fn clear_module_node_bases() {}

/// **Seed the pre-fetched ES-module graph the page module runner consumes (B3b).** The page path
/// pre-fetches every module a `<script type=module>` reaches through its static `import`s (there is no
/// synchronous network on the JS thread, so the whole graph must be fetched *before* scripts run) and
/// hands the resolved-url → source map here; `run_module` then drives the population walk over it so an
/// inline module's relative `import` resolves at `ModuleLink`. Empty map ⇒ self-contained modules only,
/// exactly as before. Pairs with [`clear_module_graph_sources`] so one document's graph never feeds the
/// next's imports.
#[cfg(feature = "_sm")]
pub fn set_module_graph_sources(sources: std::collections::HashMap<String, String>) {
    dom_bindings::set_module_graph_sources(sources);
}

#[cfg(not(feature = "_sm"))]
pub fn set_module_graph_sources(_sources: std::collections::HashMap<String, String>) {}

/// Drop the compiled-module registry after a page's deferred scripts AND their microtasks have run.
///
/// It used to be dropped at the end of each `run_module`, which is too early: a dynamic `import()`
/// completes its caller's promise in a later microtask and the module must still be resolvable then.
/// Clearing here keeps the contract that matters — the registry never outlives the NAVIGATION, so
/// nothing pins a dead realm's modules — while letting `import()` finish.
#[cfg(feature = "_sm")]
pub fn clear_module_registry() {
    dom_bindings::clear_module_registry();
}

#[cfg(not(feature = "_sm"))]
pub fn clear_module_registry() {}

/// Drop the pre-fetched module-graph sources after a page's deferred scripts have run.
#[cfg(feature = "_sm")]
pub fn clear_module_graph_sources() {
    dom_bindings::clear_module_graph_sources();
}

#[cfg(not(feature = "_sm"))]
pub fn clear_module_graph_sources() {}

/// **Seed the document's import map (tick 520)** — bare specifier → raw target, parsed by the page from a
/// `<script type=importmap>`. The module resolve hook + graph walk resolve bare `import 'react'`
/// specifiers through it. Seeded before the deferred (module) pass, next to the module-graph sources.
#[cfg(feature = "_sm")]
pub fn set_import_map(map: std::collections::HashMap<String, String>) {
    dom_bindings::set_import_map(map);
}

#[cfg(not(feature = "_sm"))]
pub fn set_import_map(_map: std::collections::HashMap<String, String>) {}

/// Drop the import map after the deferred pass so one document's map cannot resolve the next's specifiers.
#[cfg(feature = "_sm")]
pub fn clear_import_map() {
    dom_bindings::clear_import_map();
}

#[cfg(not(feature = "_sm"))]
pub fn clear_import_map() {}

/// A host callback that lays the document out synchronously — see [`set_reflow_hook`].
#[cfg(feature = "_sm")]
pub type ReflowFn = dom_bindings::ReflowFn;
#[cfg(not(feature = "_sm"))]
pub type ReflowFn = unsafe fn(ctx: *mut std::ffi::c_void, dom: *mut manuk_dom::Dom);

/// Install the **forced synchronous reflow** callback for the coming script round.
///
/// Geometry reads (`getBoundingClientRect`, `getClientRects`, `offsetWidth`/`offsetHeight`,
/// `offsetLeft`/`offsetTop`, `scrollIntoView`, used-value `getComputedStyle`) answer from a layout
/// snapshot taken before the script ran. When the script has since mutated the DOM that snapshot is
/// a lie, and this callback is how the read gets the truth: the binding calls up into the host, the
/// host re-cascades and re-lays-out, re-publishes the maps, and the read proceeds against fresh
/// geometry.
///
/// The host decides whether a reflow is actually needed — it knows which DOM state its current
/// layout was computed against (see `manuk_dom::Dom::mutation_seq`) — so this may be called on
/// every read.
///
/// # Safety
/// `ctx` must outlive the script round, must not alias any live reference held across it, and must
/// be torn down with [`clear_reflow_hook`].
#[cfg(feature = "_sm")]
pub unsafe fn set_reflow_hook(f: ReflowFn, ctx: *mut std::ffi::c_void) {
    unsafe { dom_bindings::set_reflow_hook(f, ctx) }
}

#[cfg(not(feature = "_sm"))]
pub unsafe fn set_reflow_hook(_f: ReflowFn, _ctx: *mut std::ffi::c_void) {}

/// A host callback answering "does this engine actually honour this CSS condition?".
pub type SupportsFn = fn(condition: &str) -> bool;

/// Install the CSS feature-query evaluator used by `CSS.supports()`.
///
/// The host passes its real one — Stylo, the same evaluator the cascade consults for `@supports` —
/// so the JS and CSS halves of one question cannot answer it differently.
#[cfg(feature = "_sm")]
pub fn set_supports_hook(f: SupportsFn) {
    dom_bindings::set_supports_hook(f)
}

#[cfg(not(feature = "_sm"))]
pub fn set_supports_hook(_f: SupportsFn) {}

/// A host callback serializing one declaration into CSSOM's normal form.
pub type SerializeDeclFn = fn(property: &str, value: &str) -> Option<String>;

/// Install the CSS declaration serializer used by `el.style`'s read path.
///
/// Same seam and same reason as [`set_supports_hook`]: `el.style`, `@supports` and `CSS.supports()`
/// are three surfaces asking about ONE declaration, and they must share one parser or they drift
/// apart depending on which a page asks first.
#[cfg(feature = "_sm")]
pub fn set_serialize_decl_hook(f: SerializeDeclFn) {
    dom_bindings::set_serialize_decl_hook(f)
}

#[cfg(not(feature = "_sm"))]
pub fn set_serialize_decl_hook(_f: SerializeDeclFn) {}

/// A host callback expanding one SHORTHAND into the longhands it sets.
pub type ExpandDeclFn = fn(property: &str, value: &str) -> Vec<(String, String)>;

/// Install the CSS shorthand expander used by `el.style`'s read path — the half
/// [`set_serialize_decl_hook`] does not answer. Same seam, same one-parser rule.
#[cfg(feature = "_sm")]
pub fn set_expand_decl_hook(f: ExpandDeclFn) {
    dom_bindings::set_expand_decl_hook(f)
}

#[cfg(not(feature = "_sm"))]
pub fn set_expand_decl_hook(_f: ExpandDeclFn) {}

/// The ENUMERABLE half of the feature-query seam — see [`dom_bindings::SupportedPropsFn`].
#[cfg(feature = "_sm")]
pub type SupportedPropsFn = dom_bindings::SupportedPropsFn;
#[cfg(not(feature = "_sm"))]
pub type SupportedPropsFn = fn() -> &'static [&'static str];

#[cfg(feature = "_sm")]
pub fn set_supported_props_hook(f: SupportedPropsFn) {
    dom_bindings::set_supported_props_hook(f)
}

#[cfg(not(feature = "_sm"))]
pub fn set_supported_props_hook(_f: SupportedPropsFn) {}

/// Publish the source-set selection (`<img>` NodeId → the URL actually chosen) that backs
/// `currentSrc`. See [`dom_bindings::set_selected_srcs`] for why this is published rather than
/// recomputed on the JS side.
#[cfg(feature = "_sm")]
pub fn set_selected_srcs(map: std::collections::HashMap<(usize, manuk_dom::NodeId), String>) {
    dom_bindings::set_selected_srcs(map)
}

/// Without SpiderMonkey there is no getter to answer, so the table has no reader.
#[cfg(not(feature = "_sm"))]
pub fn set_selected_srcs(_map: std::collections::HashMap<(usize, manuk_dom::NodeId), String>) {}

/// A host callback answering "may an inline `<script>` with this nonce run under the document's
/// Content-Security-Policy?".
pub type CspInlineFn = Box<dyn Fn(manuk_dom::NodeId, Option<&str>, &str) -> bool>;

/// Install (or clear, with `None`) the document's inline-script CSP check.
///
/// The evaluator lives in `manuk-net` alongside the rest of CSP; this crate holds no copy of the
/// matching rules, for the same reason it holds no CSS parser. Callers **must** call this on every
/// page construction — passing `None` when the document sent no policy — because the hook is a
/// thread-local and a policy left over from the previous navigation would be enforced against a
/// document that never sent one.
#[cfg(feature = "_sm")]
pub fn set_csp_inline_hook(f: Option<CspInlineFn>) {
    dom_bindings::set_csp_inline_hook(f)
}

#[cfg(not(feature = "_sm"))]
pub fn set_csp_inline_hook(_f: Option<CspInlineFn>) {}

/// Remove the forced-reflow callback. Paired with [`set_reflow_hook`] on every path out, including
/// the early returns — a stale `ctx` pointer outliving its owner is a use-after-free.
#[cfg(feature = "_sm")]
pub fn clear_reflow_hook() {
    dom_bindings::clear_reflow_hook();
}

#[cfg(not(feature = "_sm"))]
pub fn clear_reflow_hook() {}

/// The view-map pointers currently published to JS, so a caller that is about to replace them can
/// put back exactly what it found. See [`restore_view_maps`].
#[cfg(feature = "_sm")]
pub type ViewMaps = dom_bindings::ViewMaps;
#[cfg(not(feature = "_sm"))]
#[derive(Clone, Copy)]
pub struct ViewMaps;

#[cfg(feature = "_sm")]
pub fn view_maps() -> ViewMaps {
    dom_bindings::view_maps()
}

#[cfg(not(feature = "_sm"))]
pub fn view_maps() -> ViewMaps {
    ViewMaps
}

/// Restore view-map pointers taken by [`view_maps`].
///
/// A forced reflow publishes maps it owns; when those die, the bindings must be pointed back at
/// live ones. Without this the pointers dangle past the script round — a use-after-free that reads
/// as *the next page measuring garbage*, not as a crash at the site of the bug.
///
/// # Safety
/// The maps `v` refers to must still be alive (or `v` must carry the nulls from before anything
/// was published).
#[cfg(feature = "_sm")]
pub unsafe fn restore_view_maps(v: ViewMaps) {
    unsafe { dom_bindings::restore_view_maps(v) }
}

#[cfg(not(feature = "_sm"))]
pub unsafe fn restore_view_maps(_v: ViewMaps) {}

/// Re-point the layout/style maps at freshly laid-out ones, from inside a [`set_reflow_hook`]
/// callback.
///
/// # Safety
/// The maps must outlive the rest of the script round.
#[cfg(feature = "_sm")]
pub unsafe fn republish_view_maps(
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) {
    unsafe { dom_bindings::republish_view_maps(layout, styles) }
}

#[cfg(not(feature = "_sm"))]
pub unsafe fn republish_view_maps(
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) {
}

/// Publish the live child documents — the arena behind each `<iframe>`'s `contentDocument`.
///
/// The map is `iframe element → (arena address, that document's root node)`. The arenas belong to child
/// `Page`s the parent owns and keeps boxed; the addresses are only meaningful while those `Page`s live,
/// which is what [`unregister_dom`] enforces on the way out.
#[cfg(feature = "_sm")]
pub fn set_iframe_docs(
    m: std::collections::HashMap<manuk_dom::NodeId, (usize, manuk_dom::NodeId)>,
) {
    dom_bindings::set_iframe_docs(m);
}

#[cfg(not(feature = "_sm"))]
pub fn set_iframe_docs(
    _m: std::collections::HashMap<manuk_dom::NodeId, (usize, manuk_dom::NodeId)>,
) {
}

/// **The child arenas whose documents the current page may NOT read** — cross-origin frames (W3.1).
/// `contentDocument` answers `null` for them and `contentWindow.document` throws `SecurityError`.
#[cfg(feature = "_sm")]
pub fn set_cross_origin_frames(s: std::collections::HashSet<usize>) {
    dom_bindings::set_cross_origin_frames(s);
}

#[cfg(not(feature = "_sm"))]
pub fn set_cross_origin_frames(_s: std::collections::HashSet<usize>) {}

/// **Each live child arena's computed-style map, keyed by the arena's address.**
///
/// `getComputedStyle` had exactly one style map to read (`STYLES_PTR`), so a frame element's
/// `NodeId` was looked up in the PARENT's map and answered about a different element. That is why
/// t1201 deliberately withheld `getComputedStyle` from a frame's window rather than expose a wrong
/// answer; this is the table that retires the withholding. Same contract and same call site as
/// [`set_iframe_docs`] — borrowed, republished whenever the child set changes.
#[cfg(feature = "_sm")]
pub fn set_frame_styles(m: std::collections::HashMap<usize, usize>) {
    dom_bindings::set_frame_styles(m);
}

#[cfg(not(feature = "_sm"))]
pub fn set_frame_styles(_m: std::collections::HashMap<usize, usize>) {}

/// **Install the host's forced reflow for CHILD documents.**
///
/// Deliberately not the same hook as [`set_reflow_hook`]: that one's context carries the MAIN
/// document's viewport width, URL and external stylesheets, so aiming it at a frame would resolve
/// the frame's `vw` against the window. See `dom_bindings::force_frame_reflow`.
///
/// # Safety
/// `f` must remain callable for as long as any frame arena is published.
#[cfg(feature = "_sm")]
pub unsafe fn set_frame_reflow_hook(
    f: unsafe extern "C" fn(*mut manuk_dom::Dom, f32, f32, f32, f32, f32, f32),
) {
    unsafe { dom_bindings::set_frame_reflow_hook(f) }
}

/// Install the host's child-document box lookup, so a parent can measure a frame's elements.
///
/// # Safety
/// `f` must remain callable for as long as any frame arena is published.
#[cfg(feature = "_sm")]
pub unsafe fn set_frame_rect_hook(
    f: unsafe extern "C" fn(*mut manuk_dom::Dom, manuk_dom::NodeId, *mut [f32; 4]) -> bool,
) {
    unsafe { dom_bindings::set_frame_rect_hook(f) }
}

/// Without SpiderMonkey there is nothing to measure for — a no-op.
///
/// # Safety
/// Trivially safe; the signature matches the `_sm` build.
#[cfg(not(feature = "_sm"))]
pub unsafe fn set_frame_rect_hook(
    _f: unsafe extern "C" fn(*mut manuk_dom::Dom, manuk_dom::NodeId, *mut [f32; 4]) -> bool,
) {
}

/// Without SpiderMonkey there is no style read to guard — a no-op, not a lie.
///
/// # Safety
/// Trivially safe; the signature matches the `_sm` build.
#[cfg(not(feature = "_sm"))]
pub unsafe fn set_frame_reflow_hook(
    _f: unsafe extern "C" fn(*mut manuk_dom::Dom, f32, f32, f32, f32, f32, f32),
) {
}

/// **Install the host's ON-DEMAND child-document builder** — for a frame the script created and
/// reads on the very next line. See `dom_bindings::ensure_frame_doc`.
///
/// # Safety
/// `f` must remain callable for as long as any document is scriptable.
#[cfg(feature = "_sm")]
pub unsafe fn set_frame_create_hook(
    f: unsafe extern "C" fn(*mut manuk_dom::Dom, manuk_dom::NodeId) -> bool,
) {
    unsafe { dom_bindings::set_frame_create_hook(f) }
}

/// # Safety
/// Trivially safe; the signature matches the `_sm` build.
#[cfg(not(feature = "_sm"))]
pub unsafe fn set_frame_create_hook(
    _f: unsafe extern "C" fn(*mut manuk_dom::Dom, manuk_dom::NodeId) -> bool,
) {
}

/// Register one child arena without replacing the rest — the on-demand path's counterpart to
/// [`set_iframe_docs`].
#[cfg(feature = "_sm")]
pub fn add_iframe_doc(node: manuk_dom::NodeId, dom_addr: usize, root: manuk_dom::NodeId) {
    dom_bindings::add_iframe_doc(node, dom_addr, root);
}

#[cfg(not(feature = "_sm"))]
pub fn add_iframe_doc(_node: manuk_dom::NodeId, _dom_addr: usize, _root: manuk_dom::NodeId) {}

/// Register one child arena's style map without replacing the rest — see [`set_frame_styles`].
#[cfg(feature = "_sm")]
pub fn set_frame_styles_one(dom_addr: usize, styles_addr: usize) {
    dom_bindings::set_frame_styles_one(dom_addr, styles_addr);
}

#[cfg(not(feature = "_sm"))]
pub fn set_frame_styles_one(_dom_addr: usize, _styles_addr: usize) {}

/// Forget which elements the on-demand builder has already been asked about. Keyed
/// `(arena, NodeId)`, so a reused arena address must not inherit the last document's answers.
#[cfg(feature = "_sm")]
pub fn clear_document_side_tables() {
    dom_bindings::clear_document_side_tables();
}

#[cfg(not(feature = "_sm"))]
pub fn clear_document_side_tables() {}

/// An arena is legal to resolve reflectors against.
#[cfg(feature = "_sm")]
pub fn register_dom(dom: *mut manuk_dom::Dom) {
    dom_bindings::register_dom(dom);
}

#[cfg(not(feature = "_sm"))]
pub fn register_dom(_dom: *mut manuk_dom::Dom) {}

/// An arena is going away. **This must run before the `Page` drops**, or a reflector a script still
/// holds becomes a use-after-free rather than a `null`. `is_alive()` cannot save you here: it validates a
/// node id *within* an arena, and the arena itself is the thing that stopped existing.
#[cfg(feature = "_sm")]
pub fn unregister_dom(dom: *mut manuk_dom::Dom) {
    dom_bindings::unregister_dom(dom);
}

#[cfg(not(feature = "_sm"))]
pub fn unregister_dom(_dom: *mut manuk_dom::Dom) {}

/// `element.scrollTop = n` assignments a script made, already clamped. The host applies them, because
/// the host owns the layout tree.
#[cfg(feature = "_sm")]
pub fn take_element_scrolls() -> Vec<(manuk_dom::NodeId, f32, f32)> {
    dom_bindings::take_element_scrolls()
}

#[cfg(not(feature = "_sm"))]
pub fn take_element_scrolls() -> Vec<(manuk_dom::NodeId, f32, f32)> {
    Vec::new()
}

/// The pending `element.scrollTop = n` assignments **without draining them** — the forced reflow
/// lays out as if they had landed so the script reads back its own write; the host still commits
/// them. See [`dom_bindings::peek_element_scrolls`].
#[cfg(feature = "_sm")]
pub fn peek_element_scrolls() -> Vec<(manuk_dom::NodeId, f32, f32)> {
    dom_bindings::peek_element_scrolls()
}

#[cfg(not(feature = "_sm"))]
pub fn peek_element_scrolls() -> Vec<(manuk_dom::NodeId, f32, f32)> {
    Vec::new()
}

/// The **non-DOM staleness term** for the forced synchronous reflow: how many scroll assignments a
/// script has made. `el.scrollTop = n` mutates no DOM, so without this a same-task
/// `getBoundingClientRect` after a scroll answers from the pre-scroll layout.
#[cfg(feature = "_sm")]
pub fn scroll_seq() -> u64 {
    dom_bindings::scroll_seq()
}

#[cfg(not(feature = "_sm"))]
pub fn scroll_seq() -> u64 {
    0
}

/// The **live** document scroll `(x, y)` — what `window.scrollX`/`scrollY` report. The forced reflow
/// resolves sticky against this rather than against the `Page`'s committed value, because a script
/// may have called `window.scrollTo` a microsecond ago and the committed value is, by definition,
/// the scroll before that. See [`dom_bindings::view_scroll`].
#[cfg(feature = "_sm")]
pub fn view_scroll() -> (f32, f32) {
    dom_bindings::view_scroll()
}

#[cfg(not(feature = "_sm"))]
pub fn view_scroll() -> (f32, f32) {
    (0.0, 0.0)
}

/// Scroll requests the page made (`scrollTo`, `scrollBy`, `scrollIntoView`) — the host performs
/// them, because the host owns the viewport.
#[cfg(feature = "_sm")]
pub fn take_scrolls() -> Vec<(f32, f32)> {
    dom_bindings::take_scrolls()
}

#[cfg(not(feature = "_sm"))]
pub fn take_scrolls() -> Vec<(f32, f32)> {
    Vec::new()
}

/// Focus requests the page made (`el.focus()`, `el.blur()`).
#[cfg(feature = "_sm")]
pub fn take_focus_requests() -> Vec<Option<manuk_dom::NodeId>> {
    dom_bindings::take_focus_requests()
}

#[cfg(not(feature = "_sm"))]
pub fn take_focus_requests() -> Vec<Option<manuk_dom::NodeId>> {
    Vec::new()
}

/// FL.A1.d: answer the next JS dialog (`alert`/`confirm`/`prompt`) this way.
#[cfg(feature = "_sm")]
pub fn arm_dialog(accept: bool, text: Option<String>) {
    dom_bindings::arm_dialog(accept, text)
}

#[cfg(not(feature = "_sm"))]
pub fn arm_dialog(_accept: bool, _text: Option<String>) {}

/// FL.A1.d: the dialogs pages ran since the last call, one line each.
#[cfg(feature = "_sm")]
pub fn take_dialog_log() -> Vec<String> {
    dom_bindings::take_dialog_log()
}

#[cfg(not(feature = "_sm"))]
pub fn take_dialog_log() -> Vec<String> {
    Vec::new()
}

#[cfg(feature = "_sm")]
pub fn take_window_opens() -> Vec<(u64, String)> {
    dom_bindings::take_pending_window_opens()
}

#[cfg(not(feature = "_sm"))]
pub fn take_window_opens() -> Vec<(u64, String)> {
    Vec::new()
}

/// `navigator.clipboard.writeText(...)` calls the page made since the last drain (oldest first). The
/// host writes each to the OS clipboard; the last wins. Empty without the JS feature.
#[cfg(feature = "_sm")]
pub fn take_clipboard_writes() -> Vec<String> {
    dom_bindings::take_pending_clipboard_writes()
}

#[cfg(not(feature = "_sm"))]
pub fn take_clipboard_writes() -> Vec<String> {
    Vec::new()
}

/// Whether the host bound a confined OS video decoder (H.264 High/Main, VP8/VP9, HEVC).
/// `isTypeSupported`/`canPlayType` answer yes for those codecs only when this is set, because only
/// then does the MSE join (`take_mse_streams` -> `MediaSet::load_mse`) have something that can
/// decode them (W7.H8.d).
static OS_VIDEO_DECODER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The shell calls this once at start (via `manuk_page::set_os_video_codecs`).
pub fn set_os_video_decoder(on: bool) {
    OS_VIDEO_DECODER.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Read side for the JS binding.
pub fn os_video_decoder() -> bool {
    OS_VIDEO_DECODER.load(std::sync::atomic::Ordering::Relaxed)
}

/// MSE byte-streams the page published since the last drain, `(node_id, full stream)`, oldest
/// first — one entry per settled `appendBuffer` that demuxed a video track. The host keeps the
/// last per node and decodes it exactly like a fetched progressive movie. Empty without the JS
/// feature (an MSE stream only ever exists inside a scripted page).
#[cfg(feature = "_sm")]
pub fn take_mse_streams() -> Vec<(u64, Vec<u8>)> {
    dom_bindings::take_pending_mse_streams()
}

#[cfg(not(feature = "_sm"))]
pub fn take_mse_streams() -> Vec<(u64, Vec<u8>)> {
    Vec::new()
}

/// Live media-IDL property writes since the last drain, `(node_id, prop, value)`, oldest first —
/// "muted" (0/1), "volume" (0..1), "playbackRate". The mute-button/volume-slider channel.
#[cfg(feature = "_sm")]
pub fn take_media_props() -> Vec<(u64, String, f64)> {
    dom_bindings::take_pending_media_props()
}

#[cfg(not(feature = "_sm"))]
pub fn take_media_props() -> Vec<(u64, String, f64)> {
    Vec::new()
}

/// Seed the OS-clipboard text the page may READ via `navigator.clipboard.readText()`/`read()`. The
/// host sets this to the real OS-clipboard contents (including text copied in another app) so paste
/// works. No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn set_host_clipboard(text: String) {
    dom_bindings::set_host_clipboard(text);
}

#[cfg(not(feature = "_sm"))]
pub fn set_host_clipboard(_text: String) {}

/// Seed the OS-clipboard IMAGE the page may READ via `navigator.clipboard.read()`, as a MIME type and
/// its raw bytes (e.g. `("image/png", png_bytes)`). The host sets this to whatever image is on the
/// real OS clipboard so a paste-a-screenshot handler receives it; an empty MIME/bytes clears it.
/// No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn set_host_clipboard_image(mime: String, bytes: Vec<u8>) {
    dom_bindings::set_host_clipboard_image(mime, bytes);
}

#[cfg(not(feature = "_sm"))]
pub fn set_host_clipboard_image(_mime: String, _bytes: Vec<u8>) {}

/// Drain the image parts a page passed to `navigator.clipboard.write()` since the last call, each
/// `(mime, bytes)`. The host puts them on the real OS clipboard — the WRITE half of the binary
/// bridge (copy-image-to-clipboard). Empty without the JS feature.
#[cfg(feature = "_sm")]
pub fn take_pending_clipboard_image_writes() -> Vec<(String, Vec<u8>)> {
    dom_bindings::take_pending_clipboard_image_writes()
}

#[cfg(not(feature = "_sm"))]
pub fn take_pending_clipboard_image_writes() -> Vec<(String, Vec<u8>)> {
    Vec::new()
}

/// Allocate the next process-unique window id (for ordinary, non-`window.open` tabs), shared
/// with the id space `window.open` draws from. `0` without the JS feature (unused there).
#[cfg(feature = "_sm")]
pub fn next_window_id() -> u64 {
    dom_bindings::next_window_id()
}

#[cfg(not(feature = "_sm"))]
pub fn next_window_id() -> u64 {
    0
}

/// Requests `ctx`'s page issued via `fetch`/`XMLHttpRequest` since the last call, each
/// `(id, url, method, headers, body)`. The host performs the round-trip (replaying `headers` onto
/// the wire) and settles it via [`resolve_fetch`]. Empty without the JS feature.
#[cfg(feature = "_sm")]
pub fn take_fetches(
    ctx: &PageContext,
) -> Vec<(u32, String, String, Vec<(String, String)>, String)> {
    with_runtime(|rt| ctx.take_fetches(rt).map_err(|message| JsError { message }))
        .unwrap_or_default()
}

#[cfg(not(feature = "_sm"))]
pub fn take_fetches(
    _ctx: &PageContext,
) -> Vec<(u32, String, String, Vec<(String, String)>, String)> {
    Vec::new()
}

/// **The absolute URL a script navigated to**, taken and cleared, or `None`.
///
/// `location = u`, `location.href = u`, `location.assign(u)`, `location.replace(u)` and
/// `document.location = u`. NOT `history.pushState`/`replaceState`, which change the URL without
/// going anywhere — see `__applyUrl` vs `__navigateTo` in the BOM shim.
#[cfg(feature = "_sm")]
pub fn take_script_navigation(ctx: &PageContext) -> Option<String> {
    with_runtime(|rt| Ok::<_, JsError>(ctx.take_pending_nav(rt))).unwrap_or_default()
}

#[cfg(not(feature = "_sm"))]
pub fn take_script_navigation(_ctx: &PageContext) -> Option<String> {
    None
}

/// FL.A6.d: a script-requested navigation is waiting for the host. An error counts as waiting.
#[cfg(feature = "_sm")]
pub fn nav_pending(ctx: &PageContext) -> bool {
    with_runtime(|rt| Ok::<_, JsError>(ctx.nav_pending(rt))).unwrap_or(true)
}

#[cfg(not(feature = "_sm"))]
pub fn nav_pending(_ctx: &PageContext) -> bool {
    false
}

/// FL.P1.10: nothing queued that a settle could run; raises the clock horizon by `bump_ms` when true.
#[cfg(feature = "_sm")]
pub fn settle_quiet(ctx: &PageContext, bump_ms: u32) -> bool {
    with_runtime(|rt| Ok::<_, JsError>(ctx.settle_quiet(rt, bump_ms))).unwrap_or(false)
        && !dom_bindings::has_element_scrolls()
}

#[cfg(not(feature = "_sm"))]
pub fn settle_quiet(_ctx: &PageContext, _bump_ms: u32) -> bool {
    false
}

/// W3.12: what `ctx`'s page still has queued, as `(timer delays in virtual ms ascending, fetch urls)`.
#[cfg(feature = "_sm")]
pub fn pending_work(ctx: &PageContext) -> (Vec<u32>, Vec<String>) {
    let raw = with_runtime(|rt| Ok::<_, JsError>(ctx.pending_work(rt)))
        .ok()
        .flatten()
        .unwrap_or_default();
    let (t, f) = raw.split_once('|').unwrap_or(("", ""));
    (
        t.split(',').filter_map(|x| x.parse().ok()).collect(),
        f.split('\u{1}')
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

#[cfg(not(feature = "_sm"))]
pub fn pending_work(_ctx: &PageContext) -> (Vec<u32>, Vec<String>) {
    (Vec::new(), Vec::new())
}

/// Node ids of forms a script asked to submit. `direct` = `form.submit()` (no event, the script has
/// decided); `requested` = `form.requestSubmit()` (fire `submit` first, the page may cancel).
#[cfg(feature = "_sm")]
pub fn take_form_submits(ctx: &PageContext) -> (Vec<usize>, Vec<usize>) {
    with_runtime(|rt| {
        Ok::<_, JsError>((
            ctx.take_form_queue(rt, "__formSubmits"),
            ctx.take_form_queue(rt, "__formRequests"),
        ))
    })
    .unwrap_or_default()
}

#[cfg(not(feature = "_sm"))]
pub fn take_form_submits(_ctx: &PageContext) -> (Vec<usize>, Vec<usize>) {
    (Vec::new(), Vec::new())
}

/// Settle the `fetch`/`XHR` request `id` in `ctx`'s document with an HTTP `status` and response
/// `body` (`status == 0` = network failure). Runs the page's `.then`/`onload` reactions and any
/// DOM mutations they make. No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn resolve_fetch(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    id: u32,
    status: u16,
    body: &str,
    headers: &[(String, String)],
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.resolve_fetch(rt, dom, id, status, body, headers, layout, styles)
            .map_err(|message| JsError { message })
    })
}

/// As [`resolve_fetch`], but also carrying the response's raw bytes, so `arrayBuffer()` and an
/// `arraybuffer` XHR see the bytes the server sent rather than a UTF-8 re-encoding of the decoded
/// text. See `event_loop::deliver_bytes` for why both channels exist.
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn resolve_fetch_bytes(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    id: u32,
    status: u16,
    body: &str,
    raw: &[u8],
    headers: &[(String, String)],
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.resolve_fetch_bytes(
            rt,
            dom,
            id,
            status,
            body,
            Some(raw),
            headers,
            layout,
            styles,
        )
        .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn resolve_fetch(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _id: u32,
    _status: u16,
    _body: &str,
    _headers: &[(String, String)],
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    Ok(())
}

#[cfg(not(feature = "_sm"))]
#[allow(clippy::too_many_arguments)]
pub fn resolve_fetch_bytes(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _id: u32,
    _status: u16,
    _body: &str,
    _raw: &[u8],
    _headers: &[(String, String)],
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    Ok(())
}

/// One step of a **streaming** response, in the order the wire produces them: `Head` once (which is
/// where the page's `fetch()` promise resolves), then a `Chunk` per piece of body as it arrives, then
/// `End` once.
///
/// This is the shape the buffered [`resolve_fetch`] cannot express: it settles a request with its
/// whole body at once, so a page that streams sees a single lump at the end. The difference is an AI
/// answer that appears only when the server has finished versus one that types itself out.
#[derive(Debug, Clone)]
pub enum FetchStreamEvent {
    /// Response headers — the promise resolves here, with the body still arriving.
    Head {
        status: u16,
        headers: Vec<(String, String)>,
    },
    /// Raw body bytes. A chunk boundary may split a multi-byte UTF-8 sequence; the page's own
    /// `TextDecoder` reassembles, so these stay bytes and are never lossily decoded en route.
    Chunk(Vec<u8>),
    /// The body is complete — the page's pump loop sees `{done: true}`.
    End,
}

/// Deliver one [`FetchStreamEvent`] for request `id`, running the page's reactions (and any DOM
/// mutations they make) before returning — which is what lets the page re-render BETWEEN chunks.
/// No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn deliver_fetch_stream(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    id: u32,
    event: &FetchStreamEvent,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.deliver_fetch_stream(rt, dom, id, event, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn deliver_fetch_stream(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _id: u32,
    _event: &FetchStreamEvent,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    Ok(())
}

/// One thing a page asked its WebSocket to do. The host owns the socket; the page queues.
///
/// `Connect` carries the offered subprotocols, `Send` the frame payload as raw bytes, `Close` the
/// code and reason the page passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsOp {
    Connect { url: String, protocols: Vec<String> },
    Send { data: Vec<u8>, binary: bool },
    Close { code: Option<u16>, reason: String },
}

/// Something that happened to a page's WebSocket, in the order the transport produces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsEvent {
    /// The handshake completed. `protocol` is what the SERVER chose (`""` if none).
    Open {
        protocol: String,
        extensions: String,
    },
    Message {
        data: Vec<u8>,
        binary: bool,
    },
    /// A queued frame reached the wire — decrements the page's `bufferedAmount`.
    Sent {
        bytes: usize,
    },
    /// The spec's `error` event carries no detail to the page (it would be a cross-origin info
    /// leak); `message` is for our logs.
    Error {
        message: String,
    },
    Close {
        code: u16,
        reason: String,
        clean: bool,
    },
}

/// What the page's WebSockets asked for since the last call, each `(socket_id, op)`. The host owns
/// the socket: the page queues a connect/send/close and the host performs it. Empty without JS.
#[cfg(feature = "_sm")]
pub fn take_ws_ops(ctx: &PageContext) -> Vec<(u32, WsOp)> {
    with_runtime(|rt| ctx.take_ws_ops(rt).map_err(|message| JsError { message }))
        .unwrap_or_default()
}

#[cfg(not(feature = "_sm"))]
pub fn take_ws_ops(_ctx: &PageContext) -> Vec<(u32, WsOp)> {
    Vec::new()
}

/// Deliver one [`WsEvent`] to socket `id`, running the page's handlers (and any DOM mutations they
/// make) before returning. No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn deliver_ws_event(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    id: u32,
    event: &WsEvent,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.deliver_ws_event(rt, dom, id, event, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn deliver_ws_event(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _id: u32,
    _event: &WsEvent,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    Ok(())
}

/// One cue currently on screen for one media element, in the spec's own vocabulary.
///
/// The mirror of the JS-side active-cue set into Rust. Everything about captions — the cues, their
/// timing, the `showing` mode, the clock — lives in JavaScript (`el.__textTracks`,
/// `el.__currentTime`), because that is where the `TextTrack` API is. The painter is in Rust and
/// never sees the DOM at all. So for the UA to draw a caption, the one thing that knows a cue is
/// active has to say so, and this is the wire.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveCue {
    pub text: String,
    /// `None` is `auto` — and `auto` is NOT `0`; see `manuk_media::vtt::CueSettings`.
    pub line: Option<f64>,
    pub line_is_percent: bool,
    pub position: Option<f64>,
    pub size: f64,
    pub align: String,
    pub vertical: String,
}

/// The WebVTT cues currently on screen, per media element node id — the input to the UA's own
/// caption overlay. A **snapshot, not a drain**: a caption stays up until it comes down, so the
/// host reads this on every paint without consuming it. Empty without the JS feature (a build with
/// no JS has no `TextTrack` to be showing anything).
#[cfg(feature = "_sm")]
pub fn active_cues() -> std::collections::HashMap<u64, Vec<ActiveCue>> {
    dom_bindings::active_cues()
}

#[cfg(not(feature = "_sm"))]
pub fn active_cues() -> std::collections::HashMap<u64, Vec<ActiveCue>> {
    std::collections::HashMap::new()
}

/// `history` ops (`pushState`/`replaceState`/`back`/`forward`/`go`) the page performed since the
/// last call, each `(kind, state_json, url)`. The host reflects them in the omnibox +
/// back/forward stack without a network navigation. Empty without the JS feature.
#[cfg(feature = "_sm")]
pub fn take_history_ops(ctx: &PageContext) -> Vec<(u8, String, String)> {
    ctx.take_history_ops()
}

#[cfg(not(feature = "_sm"))]
pub fn take_history_ops(_ctx: &PageContext) -> Vec<(u8, String, String)> {
    Vec::new()
}

/// Fire a `popstate` event into `ctx`'s document (a real back/forward to a same-document
/// history entry), updating `history.state` + `location` and running the page's reactions.
/// No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn fire_popstate(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    state_json: &str,
    url: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.fire_popstate(rt, dom, state_json, url, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn fire_popstate(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _state_json: &str,
    _url: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    Ok(())
}

/// Cross-window `postMessage` sends `ctx`'s page made since the last call, each `(target_win,
/// json, origin, source_win)`. The host routes each to the target window's [`deliver_message`].
/// Empty without the JS feature.
#[cfg(feature = "_sm")]
pub fn take_messages(ctx: &PageContext) -> Vec<(u64, String, String, u64)> {
    ctx.take_messages()
}

#[cfg(not(feature = "_sm"))]
pub fn take_messages(_ctx: &PageContext) -> Vec<(u64, String, String, u64)> {
    Vec::new()
}

/// Seed `ctx`'s window identity (own id + opener id) after load, so posted messages carry the
/// right `source` and `window.opener` resolves. No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn set_identity(ctx: &PageContext, win_id: u64, opener_win: u64) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.set_identity(rt, win_id, opener_win)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn set_identity(_ctx: &PageContext, _win_id: u64, _opener_win: u64) -> Result<(), JsError> {
    Ok(())
}

/// Seed the window identity the NEXT document loaded on this thread is born with.
///
/// Must be used instead of [`set_identity`] whenever a page's own load-time scripts read
/// `window.opener` — which is the entire popup-login family (Google Identity Services, Stripe
/// Checkout, Auth0 `loginWithPopup`). `set_identity` can only run after `load_document` has already
/// executed those scripts, so they see `null` and never post their result back.
#[cfg(feature = "_sm")]
pub fn set_pending_identity(win_id: u64, opener_win: u64) {
    dom_bindings::PageContext::set_pending_identity(win_id, opener_win);
}

#[cfg(not(feature = "_sm"))]
pub fn set_pending_identity(_win_id: u64, _opener_win: u64) {}

/// Deliver a cross-window message into `ctx`'s document: fire a `message` MessageEvent
/// (`{data, origin, source}`) and run the handler. No-op without the JS feature.
#[cfg(feature = "_sm")]
pub fn deliver_message(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    json: &str,
    origin: &str,
    source_win: u64,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.deliver_message(rt, dom, json, origin, source_win, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn deliver_message(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _json: &str,
    _origin: &str,
    _source_win: u64,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    Ok(())
}

/// The interactive JS surface. `load_document` runs the page's scripts on a **persistent**
/// global and returns a [`PageContext`] to keep alive; `dispatch_event` later fires a trusted
/// event (a real click/input) into that same global so the page's registered listeners run.
/// This is what turns a one-shot script run into an interactive page.
#[cfg(feature = "_sm")]
pub use dom_bindings::PageContext;

/// W7.H1.b.a.b: cross-origin frame → parent `postMessage` (see the types in `dom_bindings`).
#[cfg(feature = "_sm")]
pub use dom_bindings::{clear_pending_frame, set_pending_frame, take_frame_messages, FrameMessage};

/// **THE UNHANDLED-ERROR HARVEST** — every uncaught error the current document's own script
/// produced, from all three paths that can produce one (a top-level classic `<script>`, a module
/// evaluation, and any deferred throw: a task, a microtask, a listener, an `on*` handler).
///
/// The list is reset by `load_document`, so it describes exactly one document. A watchdog
/// preemption is deliberately NOT in it: that is our budget cutting the page off, not the page
/// failing, and booking one as the other would make every slow site read as a broken one.
#[cfg(feature = "_sm")]
pub use dom_bindings::{clear_script_errors, script_error_count, script_errors, ScriptError};

/// JS-less build: no script runs, so no script can throw. An empty harvest is the literal truth
/// here rather than a stub — the shape every other `not(_sm)` twin in this file keeps.
#[cfg(not(feature = "_sm"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    pub phase: &'static str,
    pub message: String,
}

#[cfg(not(feature = "_sm"))]
pub fn script_errors() -> Vec<ScriptError> {
    Vec::new()
}

#[cfg(not(feature = "_sm"))]
pub fn script_error_count() -> usize {
    0
}

#[cfg(not(feature = "_sm"))]
pub fn clear_script_errors() {}

/// Load `dom`'s scripts on a persistent global and return the context to retain for the
/// document's lifetime, plus the number of scripts that ran.
///
/// `external_scripts` names the `<script>` nodes whose source came from the NETWORK and was inlined
/// into the element (the host fetches them before any JS runs, and drops `src` in the process). They
/// are the ones that owe the page a `load` event once they have executed; an inline `<script>` owes
/// none. The DOM cannot answer this by the time the scripts run, which is why it is a parameter.
#[cfg(feature = "_sm")]
pub fn load_document(
    dom: &mut manuk_dom::Dom,
    url: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
    external_scripts: std::collections::HashSet<manuk_dom::NodeId>,
) -> Result<(PageContext, usize), JsError> {
    with_runtime(|rt| {
        dom_bindings::PageContext::load(rt, dom, url, layout, styles, external_scripts)
            .map_err(|message| JsError { message })
    })
}

/// FL.P1.1.b: build the next document's realm now, while the thread is idle, so the next [`load_document`]
/// adopts it instead of paying the build. A no-op (false) under `MANUK_SPARE_REALM=0`, in deterministic
/// mode, or when a spare is already held.
#[cfg(feature = "_sm")]
pub fn build_spare_realm() -> bool {
    with_runtime(|rt| Ok(dom_bindings::build_spare(rt))).unwrap_or(false)
}

/// FL.P1.1.b: whether a spare realm is waiting for the next document.
#[cfg(feature = "_sm")]
pub fn spare_realm_ready() -> bool {
    dom_bindings::spare_ready()
}

#[cfg(not(feature = "_sm"))]
pub fn build_spare_realm() -> bool {
    false
}

#[cfg(not(feature = "_sm"))]
pub fn spare_realm_ready() -> bool {
    false
}

/// FL.P1.1.b: discard the spare (tests).
#[cfg(feature = "_sm")]
pub fn drop_spare_realm() {
    dom_bindings::drop_spare()
}

static SPARE_HINT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// FL.P1.2.a.a: the host's guess that the next document needs a realm. False until a page that ran script
/// has loaded; a script-less page clears it (and the spare is dropped), so an agent that only reads
/// script-less pages never holds the ~3.3 MB idle-built realm. `MANUK_SPARE_HINT_MUTATE=always` is the red case.
pub fn set_spare_hint(next_needs_realm: bool) {
    SPARE_HINT.store(next_needs_realm, std::sync::atomic::Ordering::Relaxed);
    if !next_needs_realm && !spare_hint() {
        drop_spare_realm_if_any();
    }
}

/// Whether the idle loop should build a spare realm now.
pub fn spare_hint() -> bool {
    std::env::var("MANUK_SPARE_HINT_MUTATE").is_ok_and(|v| v == "always")
        || SPARE_HINT.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(feature = "_sm")]
fn drop_spare_realm_if_any() {
    if spare_realm_ready() {
        drop_spare_realm();
    }
}

#[cfg(not(feature = "_sm"))]
fn drop_spare_realm_if_any() {}

/// [`load_document`] that leaves the thread's per-page state untouched, for building a spare realm
/// while another page is live (FL.P1.1.a). See [`PageContext::load_preserving`].
#[cfg(feature = "_sm")]
pub fn load_document_preserving(
    dom: &mut manuk_dom::Dom,
    url: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
    external_scripts: std::collections::HashSet<manuk_dom::NodeId>,
) -> Result<(PageContext, usize), JsError> {
    with_runtime(|rt| {
        dom_bindings::PageContext::load_preserving(rt, dom, url, layout, styles, external_scripts)
            .map_err(|message| JsError { message })
    })
}

/// Run the scripts that do NOT block first paint — `defer`, `async`, and `type="module"` (deferred by
/// default in every real browser, and what every Vite bundle ships as).
///
/// The shell calls this *after* the document is on screen. `Page::load` calls it immediately, so every
/// gate sees the behaviour it has always seen.
#[cfg(feature = "_sm")]
pub fn run_deferred_scripts(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<usize, JsError> {
    with_runtime(|rt| {
        ctx.run_deferred_scripts(rt, dom, layout, styles)
            .map_err(|message| JsError { message })
    })
}

/// Fire the `<img>` `load` events still queued for `ctx`'s document.
#[cfg(feature = "_sm")]
pub fn deliver_image_loads(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.deliver_image_loads(rt, dom, layout, styles)
            .map_err(|message| JsError { message })
    })
}

/// Dispatch a trusted `ty` event to `node` in `ctx`'s document. Returns `true` if the engine
/// should still perform the element's default action (no listener called `preventDefault`).
/// Evaluate a dynamically fetched script in an existing page context.
#[cfg(feature = "_sm")]
pub fn eval_in_page(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    src: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
    // The `<script>` element this source was fetched for, so `document.currentScript` can be it —
    // `None` for a host-driven eval with no element behind it. See `PageContext::eval`.
    script_node: Option<manuk_dom::NodeId>,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.eval(rt, dom, src, layout, styles, script_node)
            .map_err(|message| JsError { message })
    })
}

/// Evaluate a runtime-fetched `<script type="module" src>` as an ES module whose base is `url`.
/// See [`PageContext::eval_module`] (W7.H5.1).
#[cfg(feature = "_sm")]
pub fn eval_module_in_page(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    src: &str,
    url: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
    script_node: manuk_dom::NodeId,
) -> Result<(), JsError> {
    with_runtime(|rt| {
        ctx.eval_module(rt, dom, src, url, layout, styles, script_node)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn eval_module_in_page(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _src: &str,
    _url: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
    _script_node: manuk_dom::NodeId,
) -> Result<(), JsError> {
    Ok(())
}

/// Dispatch a `TransitionEvent` to `node`. See [`PageContext::dispatch_transition`].
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_transition_event(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    ty: &str,
    property: &str,
    elapsed_s: f64,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_transition(rt, dom, node, ty, property, elapsed_s, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_transition_event(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _ty: &str,
    _property: &str,
    _elapsed_s: f64,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

#[cfg(feature = "_sm")]
pub fn dispatch_event(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    ty: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch(rt, dom, node, ty, layout, styles)
            .map_err(|message| JsError { message })
    })
}

/// JS-less build: an opaque zero-sized context so callers compile unchanged. `dispatch_event`
/// always returns `true` (perform the default action), and `load_document` is a no-op.
#[cfg(not(feature = "_sm"))]
#[derive(Default)]
pub struct PageContext;

#[cfg(not(feature = "_sm"))]
pub fn load_document(
    _dom: &mut manuk_dom::Dom,
    _url: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
    _external_scripts: std::collections::HashSet<manuk_dom::NodeId>,
) -> Result<(PageContext, usize), JsError> {
    Ok((PageContext, 0))
}

/// **The drain's own time budget, in ms — available in BOTH builds.**
///
/// `Page`'s forced reflow needs the same number the event loop uses (t1408: the drain reads its clock
/// only on a TASK BOUNDARY, so one task forcing a thousand reflows is unbounded). `event_loop` is
/// compiled out of the JS-less build, so the accessor lives here where both configurations can reach
/// it, and there is still exactly ONE statement of how long a page is worth.
#[cfg(feature = "_sm")]
pub fn drain_budget_ms() -> u128 {
    crate::event_loop::max_drain_ms()
}

/// JS-less build: no drain, so the budget is whatever keeps a caller's arithmetic sane. Nothing in
/// this configuration runs script, so nothing can force a reflow to spend it.
#[cfg(not(feature = "_sm"))]
pub fn drain_budget_ms() -> u128 {
    5_000
}

/// JS-less build: there is no script to evaluate, so a caller's queued work simply does not exist.
/// `Ok(())` keeps every call site compiling unchanged — the same contract `dispatch_event`'s stub
/// below keeps by always permitting the default action.
#[cfg(not(feature = "_sm"))]
pub fn eval_in_page(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _src: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
    _script_node: Option<manuk_dom::NodeId>,
) -> Result<(), JsError> {
    Ok(())
}

#[cfg(not(feature = "_sm"))]
pub fn dispatch_event(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _ty: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// The four `KeyboardEvent` modifier flags (`ctrlKey`/`shiftKey`/`altKey`/`metaKey`) carried by a
/// dispatched key. Threaded through [`dispatch_key`] so page handlers can read them — a command
/// palette (`if (e.metaKey && e.key === 'k')`, the Cmd/Ctrl+K in Slack/Notion/Linear/GitHub), a
/// composer that inserts a newline only on `Shift+Enter` — and so the default editing action does
/// NOT insert a stray character when a shortcut chord (Ctrl+B, Cmd+K) is held. `Default` = no
/// modifiers, which is what every existing caller of the plain [`dispatch_key`] gets.
#[derive(Clone, Copy, Default, Debug)]
pub struct KeyModifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Dispatch a `keydown`/`keyup` keyboard event carrying `key` + `key_code` to `node`. Returns
/// `false` iff a handler called `preventDefault()`. See [`PageContext::dispatch_key`].
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_key(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    ty: &str,
    key: &str,
    key_code: u32,
    mods: KeyModifiers,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_key(rt, dom, node, ty, key, key_code, mods, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_key(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _ty: &str,
    _key: &str,
    _key_code: u32,
    _mods: KeyModifiers,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// Dispatch `dragenter`/`dragover`/`drop` to `node` with a real `DataTransfer` carrying
/// `files_json`. Returns `false` iff a handler called `preventDefault()` on the `drop`.
/// See [`PageContext::dispatch_drop`].
#[cfg(feature = "_sm")]
pub fn dispatch_drop(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    files_json: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_drop(rt, dom, node, files_json, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn dispatch_drop(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _files_json: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// Dispatch a within-page drag from `source` to `target` — `dragstart`/`drag`-sequence/`drop`/
/// `dragend` sharing one `DataTransfer`, the source→target reorder handoff. Returns `false` iff a
/// handler `preventDefault()`-ed the `drop`. See [`PageContext::dispatch_drag`].
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_drag(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    source: manuk_dom::NodeId,
    target: manuk_dom::NodeId,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_drag(rt, dom, source, target, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn dispatch_drag(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _source: manuk_dom::NodeId,
    _target: manuk_dom::NodeId,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// Dispatch the IME composition-commit sequence (`compositionstart`/`compositionupdate`/
/// `beforeinput`/`input`/`compositionend`) that commits `data` into `node`. Returns `false` iff a
/// handler `preventDefault()`-ed the `beforeinput`. See [`PageContext::dispatch_composition`].
#[cfg(feature = "_sm")]
pub fn dispatch_composition(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    data: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_composition(rt, dom, node, data, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
pub fn dispatch_composition(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _data: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// Dispatch a typed-text `beforeinput`/`input` as an `InputEvent` (`inputType`, `data`) with the
/// caret at the end of the value. Returns `false` iff a handler `preventDefault()`-ed it. See
/// [`PageContext::dispatch_input_event`].
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_input_event(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    ty: &str,
    input_type: &str,
    data: &str,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_input_event(rt, dom, node, ty, input_type, data, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_input_event(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _ty: &str,
    _input_type: &str,
    _data: &str,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// Dispatch one mouse event carrying `detail` (the click count) and `button`. Returns `false` iff a
/// handler called `preventDefault()`. See [`PageContext::dispatch_mouse`].
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_mouse(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    ty: &str,
    detail: u32,
    button: u32,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_mouse(rt, dom, node, ty, detail, button, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_mouse(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _ty: &str,
    _detail: u32,
    _button: u32,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// See [`PageContext::events_quiet`].
#[cfg(feature = "_sm")]
pub fn events_quiet(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    types: &str,
) -> bool {
    with_runtime(|rt| Ok::<_, JsError>(ctx.events_quiet(rt, dom, node, types))).unwrap_or(false)
}

#[cfg(not(feature = "_sm"))]
pub fn events_quiet(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _types: &str,
) -> bool {
    false
}

/// [`dispatch_mouse`] with an explicit `buttons` mask — `1` on `mousedown`, `0` on `mouseup`.
#[cfg(feature = "_sm")]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_mouse_buttons(
    ctx: &PageContext,
    dom: &mut manuk_dom::Dom,
    node: manuk_dom::NodeId,
    ty: &str,
    detail: u32,
    button: u32,
    buttons: u32,
    layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    let _interaction = crate::event_loop::InteractionScope::enter();
    with_runtime(|rt| {
        ctx.dispatch_mouse_buttons(rt, dom, node, ty, detail, button, buttons, layout, styles)
            .map_err(|message| JsError { message })
    })
}

#[cfg(not(feature = "_sm"))]
#[allow(clippy::too_many_arguments)]
pub fn dispatch_mouse_buttons(
    _ctx: &PageContext,
    _dom: &mut manuk_dom::Dom,
    _node: manuk_dom::NodeId,
    _ty: &str,
    _detail: u32,
    _button: u32,
    _buttons: u32,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<bool, JsError> {
    Ok(true)
}

/// The JS-less build: `<script>`s are parsed into the DOM but not executed.
#[cfg(not(feature = "_sm"))]
pub fn run_document_scripts(
    _dom: &mut manuk_dom::Dom,
    _layout: &std::collections::HashMap<manuk_dom::NodeId, [f32; 4]>,
    _styles: &manuk_css::StyleMap,
) -> Result<usize, JsError> {
    Ok(0)
}

pub mod import_scan;

mod lazy_rects;
pub use lazy_rects::LazyRects;

pub mod determinism;
#[cfg(feature = "_sm")]
mod sm;

// NOTE the cfg on EACH. Inserting `pub mod canvas;` on the line above `pub mod dom_bindings;` silently
// STOLE its `#[cfg(feature = "_sm")]` — an attribute applies to the item that follows it, and the item
// that followed it was now canvas. `dom_bindings` then tried to compile with no JS engine underneath:
// 283 errors, and only in the no-feature build, which the wall runs and I do not.
#[cfg(feature = "_sm")]
pub mod animatable_js;
#[cfg(feature = "_sm")]
pub mod attrs_js;
#[cfg(feature = "_sm")]
pub mod canvas;
#[cfg(feature = "_sm")]
pub mod collections_js;
#[cfg(feature = "_sm")]
pub mod document_url_js;
pub mod iframe_js;
#[cfg(feature = "_sm")]
pub mod inline_handlers_js;
#[cfg(feature = "_sm")]
pub mod mse_js;
#[cfg(feature = "_sm")]
pub mod mutation_js;
#[cfg(feature = "_sm")]
pub mod range_js;
#[cfg(feature = "_sm")]
pub mod reflect_js;
#[cfg(feature = "_sm")]
pub mod reflect_table;
#[cfg(feature = "_sm")]
pub mod traversal_js;
pub mod xpath_js;

/// W7.T0.b — engine-agnostic binding layer (`ClassSpec`/`CallCx`) and its two pilot users. No engine crate named here.
pub mod binding;
pub mod bindings_prototype;
pub mod history_bindings;

/// N2 (host half) — History API state model; no JS engine dependency, always built.
pub mod history_host;
#[cfg(feature = "_sm")]
#[allow(unused_imports)]
use sm::runtime::{with_runtime, with_runtime_arming};
#[cfg(feature = "_sm")]
#[allow(unused_imports)]
pub use sm::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noscript_is_a_noop() {
        let mut rt = NoScriptRuntime::new();
        assert_eq!(rt.eval("1 + 1", "inline").unwrap(), JsValue::Undefined);
        assert_eq!(rt.ignored_count(), 1);
    }

    #[test]
    fn factory_returns_something_named() {
        let rt = new_runtime();
        assert!(!rt.engine_name().is_empty());
    }
}

/// W4.E4.a.a.b: `phase <name> <ms>` on stderr when `MANUK_PHASE_TIMING` is set (diagnostic only).
#[doc(hidden)]
pub fn phase_log(name: &str, since: std::time::Instant) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("MANUK_PHASE_TIMING").is_some()) {
        eprintln!("phase {name} {:.3}", since.elapsed().as_secs_f64() * 1000.0);
    }
}
