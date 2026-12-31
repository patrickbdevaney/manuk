//! D3 **events tranche — the event loop** (first piece: the loop core).
//!
//! The HTML event loop is *run a task, then drain the microtask queue*, repeated.
//! This module provides that substrate over SpiderMonkey, host-side:
//!
//! - **Macrotasks** (`setTimeout` callbacks, and later DOM event dispatch): a FIFO of
//!   callback functions in a rooted global array `__tasks` (rooted for free because
//!   the global is). `setTimeout(fn)` pushes; [`run`] pops one per turn.
//! - **Microtasks** (`queueMicrotask` callbacks): a second FIFO `__micro`, drained
//!   **fully** at each checkpoint (a microtask may queue more microtasks), before the
//!   next macrotask and once at the end — the spec's microtask-before-next-task rule.
//!
//! Driving both queues through `evaluate_script` (rather than low-level `Call`) keeps
//! this piece small and rooting-safe: callbacks live in the rooted global arrays, not
//! in Rust.
//!
//! **Scope / honest limitation:** this is the host loop core (`setTimeout` +
//! `queueMicrotask` with correct ordering). It does **not** yet route native
//! `Promise.prototype.then` reactions through the loop: that needs SpiderMonkey's job
//! queue (`JS::UseInternalJobQueues` + `RunJobs`), whose mozjs-0.18 wrapper *segfaults
//! on call in this build* — a real environment blocker, tracked in CLAUDE.md § D3.
//! `queueMicrotask` (a first-class web API) gives the same ordering guarantees for
//! host-scheduled microtasks in the meantime. `addEventListener`/`dispatchEvent`
//! (DOM events routed through this loop) are the next piece.
//!
//! Modification boundary: sanctioned embedding APIs only (script evaluation); no
//! JIT/GC/sandbox internals.

use mozjs::rust::Runtime;

/// The host prelude: the macrotask + microtask FIFOs and their schedulers, plus the
/// `fetch`/`XMLHttpRequest` APIs whose I/O the Rust [`run_with_fetcher`] loop performs.
/// Evaluated once per global.
/// A runaway task chain must not hang the browser. See `run_deferred`.
pub const MAX_TASKS_PER_DRAIN: u32 = 20_000;

/// **The ceiling for a drain on a page that has ALREADY given up once this navigation.**
///
/// ⚠⚠⚠ `page_stopped_converging()` has existed since t666 and gated exactly ONE consumer — the
/// dynamic-script ROUND loop. The load PHASE sequence never asked it, so a page that only spins
/// (injecting no scripts, so the round loop is never entered) paid the full ceiling once per phase.
/// Measured on `G_RUNAWAY`'s own two-line fixture, with the engine's own phase ledger:
///
/// ```text
///     phase                              ms    gave_up
///     cascade+layout+blocking scripts  2280          1
///     deferred scripts                 2286          1
///     DOMContentLoaded                 2331          1
///     load event                       2405          1     ->  9.3s, four give-ups
/// ```
///
/// ⭐ **The page demonstrated it was not converging at the FIRST give-up, and we asked it four more
/// times**, each with a fresh 20,000-task grace. That is the defect `G_DRAIN_BOUNDS_THE_PAGE` closed
/// for ROUNDS, on an axis nobody looked at — and it is invisible to that gate's fixture, which must
/// both spin AND inject to enter the round loop at all. t660/t661 argued about whether a spin-only
/// fixture could show the ROUND defect (it cannot); nobody asked what a spin-only page costs on the
/// PHASE axis, which is where it costs everything.
///
/// ⚠ **The later drains are SHORTENED, not skipped.** `DOMContentLoaded` and `load` must still fire
/// and their handlers must still run — a page whose listeners never execute is a different and worse
/// failure than a slow one. 250 tasks is two orders of magnitude more than a converging page's
/// load-time chain (tens of tasks) and two orders less than the grace a page gets before it has
/// proven anything.
pub const MAX_TASKS_AFTER_GIVING_UP: u32 = 250;

/// The ceiling a drain runs to, given whether this navigation has already given up once.
/// Extracted and PUBLIC so the policy is assertable from a gate binary the wall actually runs:
/// see `engine/page/tests/g_drain_ceiling.rs`. (`manuk-js`'s own tests are not in `verify.sh`'s
/// `T · crate tests` list, so a test placed here would be documentation.)
pub fn drain_ceiling(already_gave_up: bool) -> u32 {
    if already_gave_up {
        MAX_TASKS_AFTER_GIVING_UP
    } else {
        MAX_TASKS_PER_DRAIN
    }
}

thread_local! {
    /// **Did a drain end because the page was not converging, rather than because it was done?**
    ///
    /// `MAX_TASKS_PER_DRAIN` and `max_drain_ms` are honest about their scope: they bound **a drain**.
    /// The promise written beside them is about a **page** — *"'drain to quiescence' means 'never
    /// return', and the tab is gone with no recourse"*. A navigation runs the loop once at load and
    /// again per dynamic-script round, so a page that both **spins and injects scripts** pays the
    /// bound once per round. Measured on `www.agoda.com`, at the page level, three consecutive runs
    /// agreeing within a second (t666):
    ///
    /// ```text
    ///   load_async 3717ms   finish_loading 39894ms   TOTAL 43611ms      <- a 12s budget
    ///   17 drains, each to its own ~2.3s ceiling.  17 x 2.3 ~= 39.
    /// ```
    ///
    /// **And `finish_loading`'s `tokio::time::timeout` cannot enforce its own budget here**, because a
    /// timeout fires only at an await point and these drains are synchronous JavaScript. The bound has
    /// to be a decision made *between* rounds, which is what the round loop is positioned to make.
    ///
    /// ⚠ **Tick 660 claimed this and could not prove it; tick 661 retracted it and named the
    /// experiment that would decide** — *"ask it at the PAGE level with a page that both spins AND
    /// injects scripts, which is the only shape that would enter the round loop at all."* t666 ran
    /// that experiment. A retraction is a verdict on the evidence, not on the hypothesis.
    static DRAIN_STOPPED_SHORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DRAIN_CEILING_HITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// USABLE.1.d.a: fetch-yields (see `YIELD_FOR_FETCH_EVERY`) since the host last took the queued
    /// fetches with [`drain_pending`]. Reset there and by [`clear_convergence_state`].
    static YIELDS_UNSERVED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// FL.H1.3.c: has the host called [`drain_pending`] at all this navigation? Until it has, the load is
    /// still in its script phases (parser, deferred, lifecycle, dynamic scripts) and COULD NOT have
    /// taken a fetch, so a yield it did not serve says nothing about the page.
    static HOST_TAKES_FETCHES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Set the give-up flag from a gate, so `G_DRAIN_CEILING_SHORTENS` can assert the flag's whole
/// lifecycle (cleared → set → observed → cleared) without needing a page that spins for seconds.
pub fn note_drain_stopped_short_for_test() {
    note_drain_stopped_short();
}

/// Record that a drain gave up rather than finished. See [`DRAIN_STOPPED_SHORT`].
fn note_drain_stopped_short() {
    DRAIN_STOPPED_SHORT.with(|c| c.set(true));
    DRAIN_CEILING_HITS.with(|c| c.set(c.get() + 1));
}

/// **Has a drain given up since [`clear_convergence_state`]?** The signal the dynamic-script round
/// loop uses to stop asking a page that has already answered.
pub fn page_stopped_converging() -> bool {
    DRAIN_STOPPED_SHORT.with(|c| c.get())
}

/// How many drains gave up since [`clear_convergence_state`]. `G_DRAIN_BOUNDS_THE_PAGE` asserts the
/// number, not the boolean: *bounded* and *bounded five times* are the same boolean and the entire
/// defect.
pub fn drain_ceiling_hits() -> usize {
    DRAIN_CEILING_HITS.with(|c| c.get())
}

/// Reset both, at the start of a run of rounds. Called by the round loop that reads it rather than by
/// a navigation hook **on purpose**: a flag whose reset lives somewhere else is a flag that
/// eventually leaks across navigations and silently stops a healthy page from running its scripts.
pub fn clear_convergence_state() {
    DRAIN_STOPPED_SHORT.with(|c| c.set(false));
    DRAIN_CEILING_HITS.with(|c| c.set(0));
    YIELDS_UNSERVED.with(|c| c.set(0));
    HOST_TAKES_FETCHES.with(|c| c.set(false));
}

/// **The drain's other bound, and the one that matches the harm.**
///
/// `MAX_TASKS_PER_DRAIN` is a *count*, and a count is a poor proxy for the thing it is defending
/// against. The ceiling exists to stop a frozen tab — a wall-clock harm — but 20,000 tasks costs
/// milliseconds on a converging page and **29.7 seconds** on `mangago.me`, where it was the single
/// largest segment of an 85s load. So the same declared policy ("this page is not converging; paint
/// what we have") was handing one page a fraction of a second of grace and another half a minute of
/// it, for reasons unrelated to how much either had actually cost the user.
///
/// The two bounds are complementary, not redundant, and both are kept: a tight self-rescheduling
/// loop of cheap tasks trips the count first; a handful of expensive ones trips the clock first.
/// Whichever fires, the page has already demonstrated it is not converging.
///
/// **Set with the measured distribution in hand, not by taste** — see the constant's value and the
/// gate `G_DRAIN_BUDGET`. `MANUK_MAX_DRAIN_MS` overrides; `0` disables the clock bound entirely,
/// which is what lets the gate show that this bound and not the count is what changes the outcome.
/// The drain's own time budget, in ms. `pub` since t1408 so `crate::drain_budget_ms` — which both
/// build configurations can reach — can forward to it: `Page`'s forced reflow needs the same number,
/// because the drain only reads its clock on a TASK BOUNDARY and a single task that forces a thousand
/// reflows never reaches one. Sharing the constant rather than inventing a second one keeps there
/// being ONE statement of how long a page is worth.
pub fn max_drain_ms() -> u128 {
    let default = if crate::determinism::enabled() {
        crate::determinism::DRAIN_BACKSTOP_MS
    } else {
        DEFAULT_MAX_DRAIN_MS
    };
    let base: u128 = std::env::var("MANUK_MAX_DRAIN_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default);
    // `0` is the documented "no clock bound" and stays unbounded.
    // Test-only (MANUK_INTERACTION_MUTATE): drop the interaction allowance, so the gate can go red.
    if base > 0
        && INTERACTION_DEPTH.with(|d| d.get()) > 0
        && std::env::var_os("MANUK_INTERACTION_MUTATE").is_none()
    {
        return base.saturating_mul(INTERACTION_BUDGET_FACTOR);
    }
    base
}

/// How many times longer a drain started by a user input (click, key, pointer, drop) may run than a
/// load-time drain. See [`InteractionScope`].
pub const INTERACTION_BUDGET_FACTOR: u128 = 6;

thread_local! {
    static INTERACTION_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// **A drain started by an input event gets [`INTERACTION_BUDGET_FACTOR`] times the load budget.**
///
/// The clock budget exists so a page that never converges cannot freeze the tab at LOAD. Applied to a
/// click it does worse than cap: when the watchdog terminates a handler mid-flight, the framework that
/// was inside its render or commit never runs its `finally`, so it believes it is still working
/// ("Should not already be working", React #327) and every later update on that root is swallowed. The
/// page then looks alive and ignores every click. Measured on a real MUI/React clone: one click on a
/// 560-node page took 5-10 s, was cut at 5 s, and the filter panel's buttons never reacted again. A
/// slow click that finishes is strictly better than a fast one that wedges the page, and a runaway
/// handler is still stopped, only later.
pub struct InteractionScope;

impl InteractionScope {
    pub fn enter() -> Self {
        INTERACTION_DEPTH.with(|d| d.set(d.get() + 1));
        InteractionScope
    }
}

impl Drop for InteractionScope {
    fn drop(&mut self) {
        INTERACTION_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// See [`max_drain_ms`]. Chosen from the measured per-drain distribution across real sites.
const DEFAULT_MAX_DRAIN_MS: u128 = 5_000;

/// **A `document` METHOD INSTALLED ON THE SINGLETON DOES NOT EXIST FOR ANY OTHER DOCUMENT — AND THE
/// SECOND DOCUMENT IS WHERE THE SANITISERS LIVE.** (tick 776)
///
/// Every JS-side `document` shim in this engine was written as `document.createRange = …`, which makes
/// it an OWN property of the one document that happened to exist when the shim ran. A probe counted
/// **nineteen** of them. `Document.prototype` is not a fiction here — it is `__protoDocument`, built in
/// Rust by [`crate::dom_bindings`], and BOTH the singleton and a document from
/// `DOMImplementation.createHTMLDocument()` genuinely inherit from it (measured: both
/// `Object.getPrototypeOf(d) === Document.prototype`). The methods simply were not on it.
///
/// So a page holding a second document — and a great many do — got a `TypeError` for the whole family.
/// **The corpus named this before any probe did:** the tick-776 sweep log carries
/// `TypeError: b.createRange is not a function` out of Google's `dynamic.js`, and the canonical victim
/// is DOMPurify, whose boot path is `document.implementation.createHTMLDocument('')` and then
/// `createNodeIterator` on THAT document — sanitise in a document that is not live, so an `onerror`
/// attribute cannot fire while you are inspecting it. That is not an exotic pattern; it *is* the
/// pattern, shared by `DOMParser`, every template engine and every HTML sanitiser.
///
/// ⚠ **A `this`-blind promotion would be WORSE than the throw.** Moving a shim that internally says
/// `document` onto the prototype makes it silently operate on the WRONG document — DOMPurify would then
/// walk the LIVE page while believing it held an inert copy, which is a security property inverted, not
/// a bug degraded. So each promoted method takes its document from `this` (via `__thisDoc`), and the
/// ones that are genuinely about the *displayed* document — `getSelection`, `execCommand`, `hasFocus`,
/// the fullscreen exits, `getAnimations`, `startViewTransition` — are deliberately LEFT on the
/// singleton and named here rather than promoted for tidiness.
///
/// The second thing this buys is patchability, and it is the `G_PROTOTYPE` lesson one interface over:
/// `Document.prototype.createTreeWalker = wrapper` was a silent no-op, because the wrapper landed on an
/// object no document consulted. Every error tracker, ad-blocker and polyfill hooks the DOM that way.
///
/// ⚠ **It is its OWN const, evaluated from two places, because the install order is not one order.**
/// `dom_bindings::install` runs `WINDOW_PRELUDE` (which defines `createEvent`) *before*
/// `event_loop::install` ever runs, while a bare JS context gets `event_loop::install` with no
/// `dom_bindings` at all. Putting the helper inside either prelude leaves the other path calling an
/// undefined function — and a `TypeError` at the top of a prelude takes the whole prelude with it. One
/// source, two eval sites, idempotent.
pub(crate) const DOC_PROTO_JS: &str = r#"
    globalThis.__thisDoc = function (self) {
        return (self && self.nodeType === 9) ? self : globalThis.document;
    };
    globalThis.__defDoc = function (name, fn) {
        // The prototype by REFERENCE, not by name: `Object.getPrototypeOf(document)` is what a lookup
        // on any document actually walks, so it cannot drift from whatever `__protoDocument` happens
        // to be called. Falling back to the instance keeps the pre-776 behaviour if the chain is ever
        // not built yet — never worse than it was, and `G_DOC_PROTOTYPE` fails if that fallback ever
        // becomes the live path.
        var target = null;
        try {
            if (typeof document !== 'undefined' && document) {
                target = Object.getPrototypeOf(document) || document;
            }
        } catch (e) { target = null; }
        if (!target) { return false; }
        try {
            Object.defineProperty(target, name, {
                value: fn, writable: true, enumerable: false, configurable: true
            });
            return true;
        } catch (e) {
            try { target[name] = fn; return true; } catch (x) { return false; }
        }
    };
"#;

const PRELUDE: &str = r#"
    globalThis.__tasks = [];
    globalThis.__micro = [];
    // **Timers, with cancellation and repetition.** `clearTimeout`, `setInterval` and `clearInterval`
    // did not exist at all — so every carousel, clock, poller, progress bar and "check again in 5s" on
    // the web either threw or silently never ran. A page cannot even STOP a timer it started.
    //
    // Intervals reschedule themselves, which is exactly the shape that turns "drain to quiescence" into
    // "never return" — the drain is capped for that reason (see MAX_TASKS_PER_DRAIN). An interval that
    // outlives the load simply stops when the page does, which is the honest behaviour for a renderer
    // that is not running a live UI thread.
    globalThis.__timerId = 0;
    globalThis.__cancelled = {};

    // ── **THE DELAY IS NOT DECORATION. `setTimeout(cb, ms)` USED TO THROW `ms` AWAY.** ────────────
    //
    // Every timer was a bare FIFO push, so `setTimeout(f, 10000)` ran BEFORE a `setTimeout(g, 0)`
    // queued after it. Insertion order, not time order. That silently mis-orders every debounce,
    // throttle, retry-backoff, staged animation and "show the spinner, then check again in 5s" on the
    // open web — and none of it *errors*, it just happens in the wrong order, which is precisely the
    // kind of bug a box-diff against Chromium cannot see.
    //
    // WPT found it instantly and unmistakably: `testharness.js` arms its own 10-second harness
    // timeout up front, so OUR loop fired the timeout *before the async tests it was guarding*. The
    // whole suite reported TIMEOUT and the score looked like a conformance problem. It was a clock
    // problem.
    //
    // **The clock is VIRTUAL.** Tasks are ordered by `(due, seq)` and time jumps forward to whatever
    // is due next — we never actually sleep. A headless load must not take ten real seconds because
    // the page armed a ten-second timer; it must only run that timer LAST. Ordering is the property
    // that matters; waiting is not.
    globalThis.__now = 0;      // the virtual clock, in ms. Monotonic, never rewinds.
    globalThis.__seq = 0;      // ties at the same due time break FIFO, as the spec requires.

    // **The virtual clock may not run AHEAD OF THE PAGE'S LIFECYCLE.**
    //
    // Collapsing time is what makes a headless load fast — we never sleep, we just run the next-due
    // task. But it has a trap, and WPT walked straight into it: while the page is still loading, the
    // only task left is often a LONG timer, so the clock leaps to it and fires it **before `load`
    // ever happens.**
    //
    // `testharness.js` arms a 10-second harness timeout at setup. Our loop drained everything else,
    // jumped the clock to 10s, fired the timeout, and testharness declared TIMEOUT — *and only then*
    // did we fire `load`, into a page that had already given up. Every single test file reported
    // TIMEOUT and it looked like a conformance catastrophe. It was a **clock that ran ahead of the
    // document**.
    //
    // So during load the budget is 0: only tasks due NOW may run — which is exactly what a real
    // browser does, since real time has barely advanced. `load` opens the budget, and the delayed
    // timers then run in correct order behind it.
    globalThis.__timeBudget = 0;
    // `u` is the PAGE'S OWN callback, carried alongside the wrapper we actually run. Without it the
    // ceiling report (`SPINNER_SUMMARY`) groups by `String(t.f)` and every task in the queue is the
    // same eight-word wrapper — a histogram of ourselves. The field costs one property per task and it
    // is the difference between "the page is not converging" and the name of the function doing it.
    globalThis.__enqueue = function(fn, ms, user) {
        ms = (typeof ms === 'number' && ms > 0) ? ms : 0;
        __tasks.push({ f: fn, w: __now + ms, s: ++__seq, u: user || fn });
    };
    globalThis.setTimeout = function(cb, ms) {
        if (typeof cb !== 'function') { return 0; }
        var id = ++__timerId;
        __enqueue(function(){ if (!__cancelled[id]) { cb(); } }, ms, cb);
        return id;
    };
    globalThis.clearTimeout = function(id) { if (id) { __cancelled[id] = true; } };
    globalThis.setInterval = function(cb, ms) {
        if (typeof cb !== 'function') { return 0; }
        var id = ++__timerId;
        var runs = 0;
        var tick = function() {
            if (__cancelled[id]) { return; }
            cb();
            // Reschedule at +ms from NOW, so an interval is a cadence rather than a tight loop.
            // HTML "timer nesting level": once an interval has fired 5 times, its delay is clamped to
            // >= 4 ms. Without it `setInterval(poll, 0)` re-queues at the SAME virtual instant forever, so
            // the clock never advances to the page's own timeouts that would end the wait (Kasada on
            // Twitch: two 0 ms pollers starved its 1500 ms fallbacks until the task ceiling) — FL.H3.1.a.
            if (!__cancelled[id]) { __enqueue(tick, (++runs > 5 && ms < 4) ? 4 : ms, cb); }
        };
        __enqueue(tick, ms, cb);
        return id;
    };
    globalThis.clearInterval = function(id) { if (id) { __cancelled[id] = true; } };
    globalThis.queueMicrotask = function(cb) {
        if (typeof cb === 'function') { __micro.push(cb); }
    };

    // --- fetch / XMLHttpRequest -------------------------------------------
    // Requests are enqueued here (as "id\x01kind\x01method\x01url\x01headers\x01body" strings,
    // headers being "name\x02value\x02…"; body is the greedy tail so it may itself contain \x01). The Rust
    // loop (run_with_fetcher) or the host (drain_pending + deliver) performs the network I/O,
    // then calls __deliver(id, status, body) — kind-agnostic; it routes to the right settler.
    // fetch() returns a REAL Promise (native promise jobs are routed into this loop via
    // job_queue), so `.then(...).then(...)` chains and `await` work.
    globalThis.__fetchId = 0;
    globalThis.__fetchCb = {};   // id -> {resolve, reject}  (fetch)
    globalThis.__xhrObj = {};    // id -> XMLHttpRequest     (xhr)
    globalThis.__pendingFetches = [];

    // A `Headers`-like over the server's actual response headers — `pairs` is an array of
    // `[name, value]`. Names match case-insensitively (HTTP header names are case-insensitive), and
    // `get` comma-joins repeated fields, both per the Fetch standard. Empty/omitted `pairs` yields a
    // Headers whose `get` returns null (the pre-header behaviour), so the mock-fetcher event loop —
    // which delivers with no headers — keeps working unchanged.
    globalThis.__makeHeaders = function(pairs) {
        var norm = [];
        if (pairs) { for (var i = 0; i < pairs.length; i++) {
            if (pairs[i] && pairs[i].length >= 2) norm.push([String(pairs[i][0]), String(pairs[i][1])]);
        } }
        var hobj = {
            get: function(name){
                name = String(name).toLowerCase(); var vals = [];
                for (var i = 0; i < norm.length; i++) { if (norm[i][0].toLowerCase() === name) vals.push(norm[i][1]); }
                return vals.length ? vals.join(", ") : null;
            },
            has: function(name){
                name = String(name).toLowerCase();
                for (var i = 0; i < norm.length; i++) { if (norm[i][0].toLowerCase() === name) return true; }
                return false;
            },
            forEach: function(cb, thisArg){
                for (var i = 0; i < norm.length; i++) { cb.call(thisArg, norm[i][1], norm[i][0], this); }
            },
            // Mutators (Fetch §Headers): `new Response(..).headers.set(..)` is how slim service-worker
            // style caches (proton) stamp a cached response; without them it threw "set is not a
            // function" and the page's unhandled rejections took the app down.
            append: function(name, value){ norm.push([String(name), String(value)]); },
            set: function(name, value){
                var ln = String(name).toLowerCase(), done = false, out = [];
                for (var i = 0; i < norm.length; i++) {
                    if (norm[i][0].toLowerCase() === ln) { if (!done) { out.push([String(name), String(value)]); done = true; } }
                    else out.push(norm[i]);
                }
                if (!done) out.push([String(name), String(value)]);
                norm = out;
            },
            'delete': function(name){
                var ln = String(name).toLowerCase();
                norm = norm.filter(function(p){ return p[0].toLowerCase() !== ln; });
            },
            __pairs: function(){ return norm.map(function(p){ return [p[0], p[1]]; }); }
        };
        Object.defineProperty(hobj, '__pairs', { enumerable: false });
        // Iteration, as on a real Headers: `for (const [k, v] of request.headers)` is how SvelteKit's
        // patched fetch (crates.io) copies a Request's headers; without an iterator it threw
        // "headers is not iterable". Names lowercased, same-name values joined, sorted by name.
        var combined = function () {
            var seen = {}, names = [];
            for (var i = 0; i < norm.length; i++) {
                var n = norm[i][0].toLowerCase();
                if (!seen[n]) { seen[n] = true; names.push(n); }
            }
            names.sort();
            return names.map(function (n) { return [n, hobj.get(n)]; });
        };
        hobj.entries = function () { return combined()[Symbol.iterator](); };
        hobj.keys = function () { return combined().map(function (e) { return e[0]; })[Symbol.iterator](); };
        hobj.values = function () { return combined().map(function (e) { return e[1]; })[Symbol.iterator](); };
        hobj[Symbol.iterator] = hobj.entries;
        return hobj;
    };

    // ── ReadableStream — a REAL one, because `response.body` is the streaming entry point. ──────
    // The canonical streaming read on the web is:
    //
    //     const reader = (await fetch(url)).body.getReader();
    //     for (;;) { const {done, value} = await reader.read(); if (done) break; ... }
    //
    // Until this existed, `ReadableStream` was one of the `__inertNames` stubs (a named, EMPTY
    // constructor with no `getReader`) and `__makeResponse` hardcoded `body: null` — so that first
    // line threw a TypeError *inside* the response handler and took the whole handler with it. The
    // symptom is not "the answer streams in slowly", it is **the answer never appears**: every AI
    // chat, cloud-console live-log tail and inference token stream ships exactly this loop.
    //
    // Note that `typeof ReadableStream === 'function'` was ALREADY true against the stub — which is
    // why the gate asserts a reader that actually READS, not a name that exists (the `g_globals`
    // lesson; see the `__inertNames` comment). Defining it HERE, ahead of the inert sweep that runs
    // last, is what suppresses the stub — the same mechanism `AbortSignal` uses.
    if (typeof globalThis.ReadableStream === 'undefined') {
        var RS = function ReadableStream(source) {
            this.__q = [];          // chunks enqueued and not yet read
            this.__done = false;    // the source called close()
            this.__err = null;      // the source called error()
            this.__locked = false;  // a reader holds the stream
            this.__waiters = [];    // read() calls parked on an empty queue
            var self = this;
            this.__controller = {
                enqueue: function(c) { self.__push(c); },
                close:   function()  { self.__close(); },
                error:   function(e) { self.__fail(e); },
                get desiredSize() { return self.__done ? null : 1; }
            };
            this.__src = source || null;
            if (source && typeof source.start === 'function') {
                try {
                    var p = source.start(this.__controller);
                    if (p && typeof p.then === 'function') { p.then(null, function(e){ self.__fail(e); }); }
                } catch (e) { this.__fail(e); }
            }
        };
        // Settle one parked read() if we can, else leave it parked.
        RS.prototype.__serve = function() {
            while (this.__waiters.length) {
                if (this.__err !== null)      { this.__waiters.shift().reject(this.__err); continue; }
                if (this.__q.length)          { this.__waiters.shift().resolve({ value: this.__q.shift(), done: false }); continue; }
                if (this.__done)              { this.__waiters.shift().resolve({ value: undefined, done: true }); continue; }
                return;
            }
        };
        RS.prototype.__push  = function(c) { if (!this.__done && this.__err === null) { this.__q.push(c); this.__serve(); } };
        RS.prototype.__close = function()  { this.__done = true; this.__serve(); };
        RS.prototype.__fail  = function(e) { if (this.__err === null) { this.__err = e; this.__serve(); } };
        RS.prototype.getReader = function() {
            if (this.__locked) throw new TypeError("ReadableStream is locked to a reader");
            this.__locked = true;
            return new globalThis.ReadableStreamDefaultReader(this);
        };
        RS.prototype.cancel = function(reason) {
            this.__q = []; this.__done = true; this.__serve();
            if (this.__src && typeof this.__src.cancel === 'function') {
                try { this.__src.cancel(reason); } catch (e) {}
            }
            return Promise.resolve(undefined);
        };
        // `tee()` — an AI SDK routinely forks the token stream (one branch to the UI, one to a log).
        // Pump the source once and mirror every chunk into both branches.
        RS.prototype.tee = function() {
            var reader = this.getReader(), cA = null, cB = null;
            var mk = function(assign) { return new RS({ start: function(c) { assign(c); } }); };
            var a = mk(function(c) { cA = c; }), b = mk(function(c) { cB = c; });
            var pump = function() {
                return reader.read().then(function(step) {
                    if (step.done) { cA.close(); cB.close(); return; }
                    cA.enqueue(step.value); cB.enqueue(step.value);
                    return pump();
                }, function(e) { cA.error(e); cB.error(e); });
            };
            pump();
            return [a, b];
        };
        Object.defineProperty(RS.prototype, 'locked', {
            get: function() { return this.__locked; }, enumerable: true, configurable: true
        });
        // `pipeTo(writable)` — drain this stream into a WritableStream, chunk by chunk, resolving when
        // the source closes (and the destination is closed). This is how `response.body.pipeTo(sink)`
        // and the tail of every `pipeThrough` chain actually move bytes.
        RS.prototype.pipeTo = function(dest) {
            var reader = this.getReader();
            var writer = dest.getWriter();
            var pump = function() {
                return reader.read().then(function(step) {
                    if (step.done) { return writer.close(); }
                    return Promise.resolve(writer.write(step.value)).then(pump);
                });
            };
            return pump().then(null, function(e) {
                try { writer.abort(e); } catch (x) {}
                throw e;
            });
        };
        // `pipeThrough(transform)` — feed this stream into `transform.writable` and hand back
        // `transform.readable`, so `body.pipeThrough(new TextDecoderStream())` returns a decoded stream.
        RS.prototype.pipeThrough = function(transform) {
            this.pipeTo(transform.writable);
            return transform.readable;
        };
        // `for await (const chunk of res.body)` — the shorter spelling of the same pump loop.
        if (typeof Symbol !== 'undefined' && Symbol.asyncIterator) {
            RS.prototype[Symbol.asyncIterator] = function() {
                var reader = this.getReader();
                return {
                    next: function() { return reader.read(); },
                    "return": function(v) { reader.releaseLock(); return Promise.resolve({ value: v, done: true }); }
                };
            };
        }
        globalThis.ReadableStream = RS;

        var RSDR = function ReadableStreamDefaultReader(stream) { this.__s = stream; };
        RSDR.prototype.read = function() {
            var s = this.__s;
            if (!s) return Promise.reject(new TypeError("reader has been released"));
            if (s.__ondisturb) { s.__ondisturb(); }   // this is what flips Response.bodyUsed
            if (s.__err !== null)  return Promise.reject(s.__err);
            if (s.__q.length)      return Promise.resolve({ value: s.__q.shift(), done: false });
            if (s.__done)          return Promise.resolve({ value: undefined, done: true });
            return new Promise(function(resolve, reject) { s.__waiters.push({ resolve: resolve, reject: reject }); });
        };
        RSDR.prototype.releaseLock = function() { if (this.__s) { this.__s.__locked = false; this.__s = null; } };
        RSDR.prototype.cancel = function(reason) { return this.__s ? this.__s.cancel(reason) : Promise.resolve(undefined); };
        Object.defineProperty(RSDR.prototype, 'closed', {
            get: function() { return Promise.resolve(undefined); }, enumerable: true, configurable: true
        });
        globalThis.ReadableStreamDefaultReader = RSDR;
    }

    // `WritableStream` — the write half of the streams API, and it was an INERT NAME (`typeof` said
    // 'function' but `new WritableStream(...).getWriter` was undefined, so any real use threw). A
    // `fetch` upload body, a `pipeTo` destination, a file/socket sink all need a working one. This is
    // a real implementation over the underlying-sink protocol: `getWriter()` hands back a writer whose
    // `write(chunk)` actually delivers the chunk to `sink.write`, `close()` to `sink.close`, `abort()`
    // to `sink.abort`. (Backpressure is simplified — `ready`/`desiredSize` are always ready; the honest
    // limit noted in the wiki. The DELIVERY of chunks, which is the point, is real.)
    if (typeof globalThis.WritableStream === 'undefined') {
        var WS = function WritableStream(sink) {
            this.__sink = sink || {};
            this.__locked = false;
            this.__state = 'writable';   // 'writable' | 'closed' | 'errored'
            this.__err = null;
            var self = this;
            this.__controller = { error: function(e) { self.__state = 'errored'; self.__err = e; }, signal: undefined };
            if (typeof this.__sink.start === 'function') {
                try { this.__sink.start(this.__controller); }
                catch (e) { this.__state = 'errored'; this.__err = e; }
            }
        };
        WS.prototype.getWriter = function() {
            if (this.__locked) { throw new TypeError('WritableStream is locked to a writer'); }
            this.__locked = true;
            return new globalThis.WritableStreamDefaultWriter(this);
        };
        WS.prototype.abort = function(reason) {
            this.__state = 'errored'; this.__err = reason;
            if (typeof this.__sink.abort === 'function') { try { return Promise.resolve(this.__sink.abort(reason)); } catch (e) { return Promise.reject(e); } }
            return Promise.resolve(undefined);
        };
        WS.prototype.close = function() {
            this.__state = 'closed';
            if (typeof this.__sink.close === 'function') { try { return Promise.resolve(this.__sink.close()); } catch (e) { return Promise.reject(e); } }
            return Promise.resolve(undefined);
        };
        Object.defineProperty(WS.prototype, 'locked', {
            get: function() { return this.__locked; }, enumerable: true, configurable: true
        });
        globalThis.WritableStream = WS;

        var WSW = function WritableStreamDefaultWriter(stream) { this.__s = stream; };
        WSW.prototype.write = function(chunk) {
            var s = this.__s;
            if (!s) { return Promise.reject(new TypeError('writer has been released')); }
            if (s.__state === 'errored') { return Promise.reject(s.__err); }
            try {
                var p = (typeof s.__sink.write === 'function') ? s.__sink.write(chunk, s.__controller) : undefined;
                return Promise.resolve(p);
            } catch (e) { s.__state = 'errored'; s.__err = e; return Promise.reject(e); }
        };
        WSW.prototype.close = function() { return this.__s ? this.__s.close() : Promise.reject(new TypeError('released')); };
        WSW.prototype.abort = function(reason) { return this.__s ? this.__s.abort(reason) : Promise.resolve(undefined); };
        WSW.prototype.releaseLock = function() { if (this.__s) { this.__s.__locked = false; this.__s = null; } };
        Object.defineProperty(WSW.prototype, 'ready', { get: function() { return Promise.resolve(undefined); }, enumerable: true, configurable: true });
        Object.defineProperty(WSW.prototype, 'closed', { get: function() { return Promise.resolve(undefined); }, enumerable: true, configurable: true });
        Object.defineProperty(WSW.prototype, 'desiredSize', { get: function() { return 1; }, enumerable: true, configurable: true });
        globalThis.WritableStreamDefaultWriter = WSW;
    }

    // `TransformStream` — the middle of a stream pipeline (`body.pipeThrough(ts)`), and it too was an
    // INERT NAME (`new TransformStream(...).readable` was undefined). Now a real one over the real
    // ReadableStream + WritableStream above: a chunk written to `.writable` is passed to the
    // transformer's `transform(chunk, controller)`, which `controller.enqueue()`s onto `.readable`; a
    // transformer with no `transform` is the identity stream. This is what makes `TextDecoderStream`-
    // style wrappers and `pipeThrough` chains actually move (and reshape) data.
    if (typeof globalThis.TransformStream === 'undefined') {
        var TS = function TransformStream(transformer) {
            transformer = transformer || {};
            var rsCtl = null;
            var readable = new globalThis.ReadableStream({ start: function(c) { rsCtl = c; } });
            var tctl = {
                enqueue: function(chunk) { rsCtl.enqueue(chunk); },
                terminate: function() { rsCtl.close(); },
                error: function(e) { rsCtl.error(e); }
            };
            var writable = new globalThis.WritableStream({
                write: function(chunk) {
                    if (typeof transformer.transform === 'function') { return transformer.transform(chunk, tctl); }
                    tctl.enqueue(chunk);   // identity transform
                },
                close: function() {
                    var p = (typeof transformer.flush === 'function') ? transformer.flush(tctl) : undefined;
                    return Promise.resolve(p).then(function() { rsCtl.close(); });
                },
                abort: function(e) { rsCtl.error(e); }
            });
            if (typeof transformer.start === 'function') { try { transformer.start(tctl); } catch (e) { tctl.error(e); } }
            this.readable = readable;
            this.writable = writable;
        };
        globalThis.TransformStream = TS;
    }

    // `TextDecoderStream` / `TextEncoderStream` — the streaming text codecs that ride a fetch pipeline:
    // `for await (const s of res.body.pipeThrough(new TextDecoderStream())) …` turns a stream of byte
    // chunks into a stream of decoded strings WITHOUT buffering the whole body, and correctly across a
    // multi-byte character split over a chunk boundary (the `{stream:true}` contract). They were absent.
    // Real wrappers over the now-real TransformStream + the existing TextDecoder/TextEncoder.
    if (typeof globalThis.TextDecoderStream === 'undefined') {
        globalThis.TextDecoderStream = function TextDecoderStream(label, options) {
            var dec = new globalThis.TextDecoder(label, options);
            var ts = new globalThis.TransformStream({
                transform: function (chunk, ctrl) {
                    var text = dec.decode(chunk, { stream: true });
                    if (text) { ctrl.enqueue(text); }
                },
                flush: function (ctrl) {
                    var tail = dec.decode();   // flush any held partial sequence
                    if (tail) { ctrl.enqueue(tail); }
                }
            });
            this.readable = ts.readable;
            this.writable = ts.writable;
            this.encoding = dec.encoding;
            this.fatal = !!(options && options.fatal);
            this.ignoreBOM = !!(options && options.ignoreBOM);
        };
    }
    if (typeof globalThis.TextEncoderStream === 'undefined') {
        globalThis.TextEncoderStream = function TextEncoderStream() {
            var enc = new globalThis.TextEncoder();
            var ts = new globalThis.TransformStream({
                transform: function (chunk, ctrl) { ctrl.enqueue(enc.encode(String(chunk))); }
            });
            this.readable = ts.readable;
            this.writable = ts.writable;
            this.encoding = 'utf-8';
        };
    }

    // `raw` is the response body as a BINARY STRING — one code unit per byte, values 0..255 — and
    // it is what `arrayBuffer()`/`bytes()`/`body` read. `text` remains the host's charset-decoded
    // string and is what `text()`/`json()` read, unchanged.
    //
    // Two channels rather than one, because a `Response` genuinely has two readings and deriving
    // either from the other loses. Re-encoding `text` to UTF-8 (what this did until tick 228)
    // INFLATES every byte above 0x7F into two — a 260-byte media segment came back as 407, so no
    // demuxer could ever parse it. Going the other way and decoding `raw` as UTF-8 in JS would throw
    // away the host's charset sniffing, which is what makes a legacy-encoded page readable.
    //
    // `raw` is optional: an older call site that omits it falls back to encoding `text`, which is
    // exactly right for a body that really was text.
    globalThis.__makeResponse = function(status, text, headers, raw) {
        // `bodyUsed` is now HONEST — it flips when the body is actually consumed, by any of the
        // routes that consume it (a reader read, or text/json/arrayBuffer/blob/bytes).
        var used = false;
        var stream = null;
        var res = {
            ok: (status >= 200 && status < 300), status: status, statusText: "",
            url: "", redirected: false, type: "basic",
            headers: globalThis.__makeHeaders(headers),
            text: function(){ used = true; return Promise.resolve(text); },
            json: function(){ used = true;
                              try { return Promise.resolve(JSON.parse(text)); }
                              catch (e) { return Promise.reject(e); } },
            arrayBuffer: function(){ used = true; return Promise.resolve(globalThis.__bodyBytes(text, raw).buffer); },
            bytes: function(){ used = true; return Promise.resolve(globalThis.__bodyBytes(text, raw)); },
            blob: function(){ used = true; return Promise.resolve(new globalThis.Blob([text])); },
            clone: function(){ return globalThis.__makeResponse(status, text, res.headers.__pairs(), raw); }
        };
        Object.defineProperty(res, 'bodyUsed', {
            get: function(){ return used; }, enumerable: true, configurable: true
        });
        // **Lazy, and one per response.** Constructing the stream eagerly would allocate a byte copy
        // for every response a page ever fetches, including the ones it only calls `.json()` on.
        Object.defineProperty(res, 'body', {
            get: function() {
                if (stream === null) {
                    var bytes = globalThis.__bodyBytes(text, raw);
                    stream = new globalThis.ReadableStream({
                        start: function(c) { if (bytes.length) { c.enqueue(bytes); } c.close(); }
                    });
                    stream.__ondisturb = function() { used = true; };
                }
                return stream;
            },
            enumerable: true, configurable: true
        });
        return res;
    };

    // The body as bytes. `TextEncoder` is defined further down the prelude, which is fine — this only
    // runs when a page calls it, long after the whole prelude has been evaluated.
    globalThis.__bodyBytes = function(text, raw) {
        // The binary-string channel: each code unit IS a byte, so mask and copy. No encoder is
        // involved, which is the entire point — an encoder is what corrupted this.
        if (typeof raw === 'string') {
            var out = new Uint8Array(raw.length);
            for (var i = 0; i < raw.length; i++) { out[i] = raw.charCodeAt(i) & 0xff; }
            return out;
        }
        return new globalThis.TextEncoder().encode(String(text));
    };

    // ── **`new Response(...)` and `new Request(...)` — CONSTRUCTIBLE, not merely nameable.** ────
    //
    // Both were on the inert interface-surface list, which made `typeof Response === 'function'`
    // true while `new Response('x')` produced an object with no `status`, no `headers` and no
    // `clone()`. That is the worst shape a failure takes: the feature detection passes and the
    // first real use fails somewhere else entirely.
    //
    // A page constructs responses for real reasons — it is how a Service Worker synthesises an
    // offline page, how a test double stands in for the network, and how anything gets INTO the
    // Cache API without a fetch. Building them on `__makeResponse` means a constructed response and
    // a fetched one are the same object shape, so nothing downstream has to care which it got.
    globalThis.Response = function Response(body, init) {
        init = init || {};
        var text = '', raw;
        if (body === undefined || body === null) {
            text = '';
        } else if (typeof body === 'string') {
            // A text body has no byte channel — `__bodyBytes` encodes it as UTF-8, which is right.
            text = body;
        } else {
            // A binary body keeps ONE CHAR PER BYTE. Decoding it to text here and re-encoding on
            // read is what corrupts every byte above 0x7F.
            var bytes = (body instanceof Uint8Array) ? body
                      : (body && body.buffer instanceof ArrayBuffer) ? new Uint8Array(body.buffer)
                      : (body instanceof ArrayBuffer) ? new Uint8Array(body)
                      : null;
            if (bytes) {
                raw = '';
                for (var i = 0; i < bytes.length; i++) { raw += String.fromCharCode(bytes[i] & 0xff); }
                try { text = new globalThis.TextDecoder().decode(bytes); } catch (e) { text = raw; }
            } else {
                text = String(body);
            }
        }
        var pairs = [];
        var h = init.headers;
        if (h) {
            if (Array.isArray(h)) {
                for (var j = 0; j < h.length; j++) {
                    if (h[j] && h[j].length >= 2) pairs.push([String(h[j][0]), String(h[j][1])]);
                }
            } else if (typeof h.forEach === 'function') {
                h.forEach(function (v, k) { pairs.push([String(k), String(v)]); });
            } else {
                for (var k in h) { if (Object.prototype.hasOwnProperty.call(h, k)) pairs.push([k, String(h[k])]); }
            }
        }
        var status = (init.status === undefined) ? 200 : Number(init.status);
        var res = globalThis.__makeResponse(status, text, pairs, raw);
        res.statusText = (init.statusText === undefined) ? '' : String(init.statusText);
        if (init.url) res.url = String(init.url);
        return res;
    };
    // `Response.json(data, init)` — the static that builds a JSON Response in one call:
    // `return Response.json({ ok: true })` in a Service Worker `fetch` handler or an app route. It
    // JSON-serialises `data`, defaults the `Content-Type` to `application/json` (unless the caller set
    // one), and is the read-symmetric of `res.json()`. It was missing, so that idiom threw
    // `Response.json is not a function`.
    globalThis.Response.json = function (data, init) {
        init = init || {};
        var body = JSON.stringify(data);
        if (body === undefined) { throw new TypeError('The data is not JSON-serializable'); }
        // Copy caller headers into a plain object, then default the content-type.
        var hdrs = {}, ih = init.headers, k;
        if (ih) {
            if (typeof ih.forEach === 'function') { ih.forEach(function (v, key) { hdrs[key] = v; }); }
            else if (Array.isArray(ih)) { for (var i = 0; i < ih.length; i++) { if (ih[i]) hdrs[ih[i][0]] = ih[i][1]; } }
            else { for (k in ih) { if (Object.prototype.hasOwnProperty.call(ih, k)) hdrs[k] = ih[k]; } }
        }
        var hasCT = false;
        for (k in hdrs) { if (String(k).toLowerCase() === 'content-type') { hasCT = true; } }
        if (!hasCT) { hdrs['content-type'] = 'application/json'; }
        return new globalThis.Response(body, {
            status: (init.status === undefined) ? 200 : init.status,
            statusText: init.statusText,
            headers: hdrs
        });
    };

    globalThis.Request = function Request(input, init) {
        init = init || {};
        var url = (input && typeof input === 'object' && typeof input.url === 'string')
            ? String(input.url) : String(input);
        try { url = new globalThis.URL(url, (globalThis.location && globalThis.location.href) || undefined).href; }
        catch (e) { /* a relative URL with no base stays as written */ }
        var method = String(init.method
            || (input && typeof input === 'object' && input.method) || 'GET').toUpperCase();
        var pairs = [];
        // `new Request(request, init)` copies the source request's headers, body and modes; `init`
        // overrides them one by one.
        var from = (input instanceof globalThis.Request) ? input : null;
        var h = init.headers || (from && from.headers);
        if (h) {
            if (Array.isArray(h)) {
                for (var j = 0; j < h.length; j++) {
                    if (h[j] && h[j].length >= 2) pairs.push([String(h[j][0]), String(h[j][1])]);
                }
            } else if (typeof h.forEach === 'function') {
                h.forEach(function (v, k) { pairs.push([String(k), String(v)]); });
            } else {
                for (var k in h) { if (Object.prototype.hasOwnProperty.call(h, k)) pairs.push([k, String(h[k])]); }
            }
        }
        // A REAL instance of `Request` (not a bare object): SvelteKit's patched `window.fetch` — and
        // every wrapper like it — tests `input instanceof Request` to pick `input.url` over
        // `String(input)`; a plain object failed that and became the path "/[object Object]"
        // (crates.io's summary API call, so its page body never rendered).
        var req = (this instanceof globalThis.Request) ? this : Object.create(globalThis.Request.prototype);
        req.url = url; req.method = method; req.headers = globalThis.__makeHeaders(pairs);
        req.credentials = init.credentials || (from && from.credentials) || 'same-origin';
        req.mode = init.mode || (from && from.mode) || 'cors';
        req.cache = init.cache || (from && from.cache) || 'default';
        req.redirect = init.redirect || (from && from.redirect) || 'follow';
        req.body = (init.body !== undefined) ? init.body : (from ? from.body : undefined);
        req.signal = init.signal || (from && from.signal) || undefined;
        req.__used = false;
        return req;
    };
    // The Body mixin on Request. A fetch wrapper (tiktok's privacy loader, every RUM SDK) does
    // `request.clone().text()` to log what a page sends; without these it threw
    // `m.text is not a function` and took the calling feature down with it.
    (function (proto) {
        // Each consumer goes through a Response over the same body, so both decode identically.
        var consume = function (req, how) {
            var b = req.body, out;
            if (req.__used) { return Promise.reject(new TypeError('Body has already been consumed.')); }
            if (b !== undefined && b !== null) { req.__used = true; }
            try {
                if (b && b.__isFormData) { b = b.__multipart(__multipartBoundary()); }
                else if (b && typeof b.__blobText === 'string') { b = globalThis.__bytesFromLatin1(b.__blobText); }
                else if (b && ArrayBuffer.isView(b)) { b = new Uint8Array(b.buffer, b.byteOffset, b.byteLength); }
                out = new globalThis.Response(b);
            } catch (e) { return Promise.reject(e); }
            return out[how]();
        };
        ['text', 'json', 'arrayBuffer', 'bytes', 'blob'].forEach(function (how) {
            proto[how] = function () { return consume(this, how); };
        });
        Object.defineProperty(proto, 'bodyUsed', {
            get: function () { return !!this.__used; }, enumerable: true, configurable: true
        });
        proto.clone = function () {
            if (this.__used) { throw new TypeError('Request body is already used'); }
            return new globalThis.Request(this);
        };
    })(globalThis.Request.prototype);

    // ── INCREMENTAL delivery — the response arrives in pieces, as it does on the wire. ──────────
    // `__deliverFetch` settles a request with its WHOLE body at once, which is all the buffered host
    // path can do. The streaming path instead settles the promise at the HEADERS (which is when the
    // real `fetch()` resolves) and then feeds the body in as it arrives, so a page's pump loop sees
    // chunk after chunk and re-renders between them. That is the difference between an AI answer
    // that appears in one lump when the server is finished and one that types itself out.
    //
    // Bytes cross from Rust as one JS char per byte (the same convention the binary-upload path
    // uses) — see `js_bytes_literal`.
    globalThis.__streamCtl = {};
    globalThis.__bytesFromLatin1 = function(str) {
        var out = new Uint8Array(str.length);
        for (var i = 0; i < str.length; i++) { out[i] = str.charCodeAt(i) & 0xff; }
        return out;
    };

    globalThis.__makeStreamingResponse = function(status, headers) {
        var ctl = null;
        var stream = new globalThis.ReadableStream({ start: function(c) { ctl = c; } });
        // A buffered mirror, so `text()`/`json()` still work on a streamed response — but it is
        // DROPPED the moment the page takes a reader. Keeping both would mean an SSE stream that
        // never ends grows a copy of every token forever; a page that streams does not also buffer.
        var mirror = [];
        var ended = false, endWaiters = [], used = false;
        stream.__ondisturb = function() { used = true; mirror = null; };

        var whenEnded = function() {
            if (ended) return Promise.resolve();
            return new Promise(function(r) { endWaiters.push(r); });
        };
        var buffered = function() {
            return whenEnded().then(function() {
                if (mirror === null) throw new TypeError("Body has already been consumed.");
                var total = 0, i;
                for (i = 0; i < mirror.length; i++) { total += mirror[i].length; }
                var out = new Uint8Array(total), off = 0;
                for (i = 0; i < mirror.length; i++) { out.set(mirror[i], off); off += mirror[i].length; }
                return out;
            });
        };

        var res = {
            ok: (status >= 200 && status < 300), status: status, statusText: "",
            url: "", redirected: false, type: "basic",
            headers: globalThis.__makeHeaders(headers),
            text: function(){ used = true; return buffered().then(function(b){ return new globalThis.TextDecoder().decode(b); }); },
            json: function(){ return res.text().then(function(t){ return JSON.parse(t); }); },
            arrayBuffer: function(){ used = true; return buffered().then(function(b){ return b.buffer; }); },
            bytes: function(){ used = true; return buffered(); },
            blob: function(){ return res.text().then(function(t){ return new globalThis.Blob([t]); }); },
            // A streaming body cannot be cloned without teeing it; `body.tee()` is the honest way.
            clone: function(){ throw new TypeError("cannot clone a Response whose body is still streaming"); }
        };
        Object.defineProperty(res, 'bodyUsed', { get: function(){ return used; }, enumerable: true, configurable: true });
        Object.defineProperty(res, 'body',     { get: function(){ return stream; }, enumerable: true, configurable: true });

        return {
            res: res,
            push: function(bytes) { if (mirror !== null) { mirror.push(bytes); } ctl.enqueue(bytes); },
            end:  function() { ended = true; ctl.close(); var w = endWaiters; endWaiters = []; w.forEach(function(f){ f(); }); }
        };
    };

    // Headers are in: resolve the promise NOW, with a body that is still arriving.
    globalThis.__deliverHead = function(id, status, headers) {
        var cb = globalThis.__fetchCb[id];
        if (cb) {
            delete globalThis.__fetchCb[id];
            if (status === 0) { cb.reject(new TypeError("Failed to fetch")); return; }
            var s = globalThis.__makeStreamingResponse(status, headers);
            globalThis.__streamCtl[id] = s;
            cb.resolve(s.res);
            return;
        }
        // **XHR takes the same streaming path (tick 206).** `readyState 3` (LOADING) with a
        // growing `responseText` is how an XHR reports progress, and it is what every
        // upload/download progress bar and pre-fetch-era streaming client reads. Delivering the
        // whole body at once means `readyState` goes 1 → 4 and the page's progress handler never
        // runs — the download appears to take zero time and then be finished.
        var x = globalThis.__xhrObj[id];
        if (!x) return;                        // aborted, or already settled
        x._respHeaders = headers || [];
        x.status = status; x.statusText = "";
        x.responseText = ""; x.response = "";
        x._dec = new globalThis.TextDecoder();
        x.readyState = 2;                      // HEADERS_RECEIVED
        globalThis.__xhrFire(x, 'readystatechange');
    };
    globalThis.__deliverChunk = function(id, str) {
        var s = globalThis.__streamCtl[id];
        if (s) { s.push(globalThis.__bytesFromLatin1(str)); return; }
        var x = globalThis.__xhrObj[id];
        if (!x || x.readyState < 2) return;
        // `{stream:true}` — a chunk boundary can split a multi-byte character.
        x.responseText += x._dec.decode(globalThis.__bytesFromLatin1(str), { stream: true });
        if (x.responseType !== "json") { x.response = x.responseText; }
        x.readyState = 3;                      // LOADING — more is coming
        globalThis.__xhrFire(x, 'readystatechange');
        globalThis.__xhrFire(x, 'progress', { loaded: x.responseText.length, lengthComputable: false });
    };
    globalThis.__deliverEnd = function(id) {
        var s = globalThis.__streamCtl[id];
        if (s) { delete globalThis.__streamCtl[id]; s.end(); return; }
        var x = globalThis.__xhrObj[id];
        if (!x) return;
        delete globalThis.__xhrObj[id];
        if (x.responseType === "json") {
            try { x.response = JSON.parse(x.responseText); } catch (e) { x.response = null; }
        }
        x.readyState = 4;                      // DONE
        globalThis.__xhrFire(x, 'readystatechange');
        globalThis.__xhrFire(x, x.status === 0 ? 'error' : 'load');
        globalThis.__xhrFire(x, 'loadend');
    };

    // Flatten a request's headers to "name\x02value\x02name\x02value" for the host to replay onto
    // the wire. `Authorization`, a non-JSON `Content-Type`, `Accept`, `X-*` — every one of these was
    // silently dropped before, so an authenticated `fetch`/XHR reached the server as an anonymous one
    // and came back 401. Accepts the three shapes a page passes: a plain object, an array of
    // `[name, value]` pairs, and a `forEach(value, name)` Headers-like.
    globalThis.__encHeaders = function(h){
        if (!h) return "";
        var out = [];
        if (Array.isArray(h)) {
            for (var i = 0; i < h.length; i++) { var p = h[i]; if (p && p.length >= 2) { out.push(String(p[0])); out.push(String(p[1])); } }
        } else if (typeof h.forEach === 'function') {
            h.forEach(function(v, k){ out.push(String(k)); out.push(String(v)); });
        } else {
            for (var k in h) { if (Object.prototype.hasOwnProperty.call(h, k)) { out.push(String(k)); out.push(String(h[k])); } }
        }
        return out.join("\x02");
    };
    // A unique multipart boundary. Not security-sensitive (it only needs to not occur in the body),
    // so `Math.random` is fine; two draws make an accidental collision astronomically unlikely.
    globalThis.__multipartBoundary = function(){
        return "----manukFormBoundary" + Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
    };
    // Return the `\x02`-encoded header list with `Content-Type` forced to `ctype` — any existing
    // Content-Type (case-insensitive) is dropped first, because for a multipart body only the browser
    // knows the boundary, so a page-set Content-Type must not survive.
    globalThis.__withContentType = function(hdrs, ctype){
        var parts = hdrs ? hdrs.split("\x02") : [];
        var out = [];
        for (var i = 0; i + 1 < parts.length; i += 2) {
            if (parts[i].toLowerCase() !== "content-type") { out.push(parts[i], parts[i + 1]); }
        }
        out.push("Content-Type", ctype);
        return out.join("\x02");
    };
    // fetch(url[, {method, headers, body, signal}]) -> Promise<Response-like>.
    // **`signal` is honoured** — every modern `fetch` passes an `AbortController.signal`, and React's
    // `useEffect` cleanup (and StrictMode's double-mount) *depends* on the abort actually cancelling
    // the request. An already-aborted signal rejects synchronously without ever queuing the request; an
    // abort that fires while the request is in flight rejects the Promise with the signal's reason (a
    // DOMException named 'AbortError') and drops the pending callback so a late host delivery is a
    // no-op (it cannot resolve an already-rejected fetch).
    globalThis.fetch = function(url, opts) {
        // `fetch(request[, init])`: a Request (our Request is a plain object with a string `url`) names
        // the resource AND carries its method/headers/body/signal; `init` overrides it field by field.
        // Without this the object was string-concatenated into the wire line as `[object Object]`
        // (crates.io's Ember/ky data layer, whose every API call is `fetch(new Request(..))`).
        if (url && typeof url === 'object' && typeof url.url === 'string') {
            var _rq = url, _mo = {};
            if (_rq.method) _mo.method = _rq.method;
            if (_rq.headers) _mo.headers = _rq.headers;
            if (_rq.body != null) _mo.body = _rq.body;
            if (_rq.signal) _mo.signal = _rq.signal;
            if (opts) { for (var _k in opts) { if (opts[_k] !== undefined) _mo[_k] = opts[_k]; } }
            url = _rq.url; opts = _mo;
        }
        var signal = opts && opts.signal;
        if (signal && signal.aborted) {
            return Promise.reject(signal.reason !== undefined ? signal.reason
                : new DOMException('signal is aborted without reason', 'AbortError'));
        }
        // A `blob:` URL is not a network resource — it names an in-process Blob minted by
        // `URL.createObjectURL`, and it resolves ENTIRELY here without a host round-trip. This is the
        // second half of `canvas.toBlob`/file-upload preview: `fetch(URL.createObjectURL(blob))` reads
        // the bytes back. It consults the SAME registry the MSE attachment and the Worker `sourceOf`
        // already read (`__mseLookup`) — one object-URL store, never a second that could drift.
        if (typeof url === 'string' && url.indexOf('blob:') === 0) {
            var _bo = (typeof globalThis.__mseLookup === 'function') ? globalThis.__mseLookup(url) : undefined;
            if (_bo && typeof _bo.__blobText === 'string') {
                var _ct = _bo.type || 'application/octet-stream';
                // Pass the byte-string as BOTH `text` and `raw`: `raw` is the binary channel
                // (`__bodyBytes` copies each code unit as a byte, no encoder), so a PNG survives the
                // round-trip unmangled through `.arrayBuffer()`/`.bytes()`/`.blob()`.
                return Promise.resolve(globalThis.__makeResponse(200, _bo.__blobText,
                    'content-type: ' + _ct, _bo.__blobText));
            }
            // Revoked, never registered, or naming a non-Blob (a MediaSource) — a stale object URL is
            // a network error in a real browser, not an empty 200.
            return Promise.reject(new TypeError('Failed to fetch'));
        }
        var id = ++__fetchId;
        var method = (opts && opts.method) || "GET";
        // Fetch spec "normalize a method": DELETE/GET/HEAD/OPTIONS/POST/PUT are byte-uppercased (PATCH and
        // custom methods are NOT). dailymotion sends `method:"post"` to its token endpoint, which answers a
        // literal `post` with a 400 HTML page.
        method = String(method);
        if (/^(delete|get|head|options|post|put)$/i.test(method)) { method = method.toUpperCase(); }
        var hdrs = (opts && opts.headers) ? __encHeaders(opts.headers) : "";
        var body;
        if (opts && opts.body && opts.body.__isFormData) {
            // A FormData body is multipart/form-data — the browser generates the boundary (the page
            // cannot know it), so any page-set Content-Type is REPLACED with the multipart one.
            var boundary = __multipartBoundary();
            body = opts.body.__multipart(boundary);
            hdrs = __withContentType(hdrs, "multipart/form-data; boundary=" + boundary);
        } else {
            body = (opts && opts.body != null) ? String(opts.body) : "";
        }
        __pendingFetches.push(id + "\x01f\x01" + method + "\x01" + url + "\x01" + hdrs + "\x01" + body);
        return new Promise(function(resolve, reject){
            __fetchCb[id] = { resolve: resolve, reject: reject };
            if (signal) {
                signal.addEventListener('abort', function(){
                    if (!__fetchCb[id]) { return; }   // already settled — do not double-reject
                    delete __fetchCb[id];             // a later __deliverFetch(id, …) now finds no callback
                    reject(signal.reason !== undefined ? signal.reason
                        : new DOMException('signal is aborted without reason', 'AbortError'));
                });
            }
        });
    };
    globalThis.__deliverFetch = function(id, status, text, headers, raw) {
        var cb = __fetchCb[id]; if (!cb) return; delete __fetchCb[id];
        if (status === 0) { cb.reject(new TypeError("Failed to fetch")); return; }
        cb.resolve(globalThis.__makeResponse(status, text, headers, raw));
    };

    globalThis.XMLHttpRequest = function() {
        this.readyState = 0; this.status = 0; this.statusText = "";
        this.responseText = ""; this.response = ""; this.responseType = "";
        this.onload = null; this.onerror = null; this.onreadystatechange = null;
        this.onabort = null; this.onloadend = null;
        // `onprogress` was FIRED by the streaming path but never declared here, so
        // `'onprogress' in xhr` — the ordinary way a library asks whether progress is available —
        // answered NO about an event we actually deliver. A capability we have and deny is the same
        // class of lie as one we claim and lack.
        this.onprogress = null; this.onloadstart = null; this.ontimeout = null;
        // ⚠⚠⚠ **THIS ENGINE'S INTERNAL SLOTS ARE NOT PAGE STATE, AND THEY WERE ENUMERABLE.**
        // `JSON.stringify(xhr)` returned `…"_ls":null,"_m":"GET","_u":"","_id":null,"_h":[],
        // "_respHeaders":[]` where Chrome returns **`{}`** — because in Chrome every one of an XHR's
        // observable fields is a prototype ACCESSOR and there are no own data properties at all.
        //
        // Found by the t891 rejection describer on `beb88run.xyz`, which printed sixteen rejected
        // XHRs and put our private slots in the log next to the page's own state, with no way for a
        // reader to tell whose was whose. The same leak reaches any page that serialises, clones or
        // `for…in`s an XHR — error reporters do all three.
        //
        // ⚠ **NARROWER THAN IT FIRST LOOKED, and t891's note over-claimed it.** The METHODS
        // (`open`/`send`/`setRequestHeader`/`abort`) are already on `XMLHttpRequest.prototype`, and a
        // page's `XMLHttpRequest.prototype.open = wrapper` IS observed — measured, `patchHit=1`, so
        // every analytics hook and ad-blocker works. This is *not* t884's IndexedDB defect on another
        // interface; it is only the enumerability of state. Fixing the leak is right; claiming the
        // larger bug would have been wrong.
        //
        // `_wc` backs `withCredentials` and `_sent` is the XHR standard's **send() flag** — both are
        // internal slots for the same reason as the rest of this list, and both are read by the
        // prototype accessors installed below.
        var slots = { _ls: null, _m: "GET", _u: "", _id: null, _h: [], _respHeaders: [],
                      _wc: false, _sent: false };
        for (var __k in slots) {
            Object.defineProperty(this, __k, {
                value: slots[__k], writable: true, enumerable: false, configurable: true
            });
        }
    };
    // ⚠⚠⚠ **`withCredentials` IS jQUERY'S ENTIRE CROSS-ORIGIN GATE, AND IT WAS ABSENT.**
    //
    // jQuery 3.7.1 — the version on `beb88run.xyz`, and the shape every 1.x/2.x/3.x ships — decides
    // once, at load, whether it can do cross-origin AJAX at all, and it decides it by asking an XHR
    // whether it has ONE property (verbatim from the site's own `desktop-js` bundle):
    //
    // ```js
    //   le.cors = "withCredentials" in Qt;            // Qt = new XMLHttpRequest()
    //   ce.ajaxTransport(function (i) {
    //     if (le.cors || Qt && !i.crossDomain) return { send: …, abort: … };
    //   });                                           // …else: l(-1, "No Transport")
    // ```
    //
    // `done(-1, "No Transport")` sets `jqXHR.readyState = 0` and rejects. **That is precisely the
    // sixteen `readyState: 0` rejections t891 pulled out of this page and t894 identified as jqXHRs**
    // — a 4-second `await $.ajax()` poll of `https://jp-api2.namesvr.dev/progressive-jackpot`, a
    // cross-origin URL, on a page served from `beb88run.xyz`.
    //
    // The rest of jQuery's detection was already right, which is why this took three ticks to find:
    // measured on this engine, `new XMLHttpRequest()` succeeds, `<a>.protocol`/`.host` resolve
    // correctly, and jQuery's `crossDomain` computation returns the right answer for relative,
    // absolute-same-origin, protocol-relative and foreign URLs. **One absent boolean, and every
    // cross-origin `$.ajax` on every jQuery page on the web is dead** — a capability we HAVE (this
    // engine performs cross-origin requests; it does not even enforce CORS yet) that we were failing
    // to *admit to*. This is t861-870's rule pointed at a different library: **ask what a library
    // BELIEVES, not what it can detect.**
    //
    // ⚠ **HONEST BOUND, so a later reader does not over-read this.** The accessor faithfully carries
    // the page's intent and `withCredentials = true` is correct today (this engine sends the origin's
    // cookies subject to `SameSite`). What is NOT yet honoured is the `false` half — a cross-origin
    // request should then send NO cookies, and ours still sends `SameSite=None` ones. That is the
    // *pre-existing* behaviour, unchanged by this tick and not made worse by it; closing it needs a
    // credentials-mode field through `take_fetches`'s tuple (≈20 call sites) and is its own tick.
    // Named here rather than left to be re-discovered as a defect.
    Object.defineProperty(XMLHttpRequest.prototype, 'withCredentials', {
        enumerable: true, configurable: true,
        get: function () { return this._wc === true; },
        set: function (v) {
            // Spec: throw InvalidStateError unless state is UNSENT or OPENED and the send() flag is
            // unset. Chrome throws on the third case and accepts the first two — measured, not
            // recalled (`setUnsent=ok`, `setOpened=ok`, `setAfterSend=THREW:InvalidStateError`).
            if ((this.readyState !== 0 && this.readyState !== 1) || this._sent === true) {
                throw new DOMException(
                    "Failed to set the 'withCredentials' property on 'XMLHttpRequest': The value may " +
                    "only be set if the object's state is UNSENT or OPENED.", 'InvalidStateError');
            }
            this._wc = !!v;                     // WebIDL boolean coercion: `'yes'` becomes `true`
        }
    });
    // **The readyState constants — `xhr.readyState === XMLHttpRequest.DONE` is the idiom, and ours
    // compared against `undefined`.** All five were absent from BOTH the interface object and the
    // prototype, so the completion branch of every hand-rolled XHR wrapper was unreachable: `4 === undefined`
    // is false, silently, forever. Property shape is Chrome's, read off `getOwnPropertyDescriptor`:
    // `{writable:false, enumerable:true, configurable:false}` — WebIDL constants are enumerable, so a
    // `for…in` over the interface object sees them.
    [['UNSENT', 0], ['OPENED', 1], ['HEADERS_RECEIVED', 2], ['LOADING', 3], ['DONE', 4]]
        .forEach(function (kv) {
            var d = { value: kv[1], writable: false, enumerable: true, configurable: false };
            Object.defineProperty(XMLHttpRequest, kv[0], d);
            Object.defineProperty(XMLHttpRequest.prototype, kv[0], d);
        });
    // **XMLHttpRequest IS AN EventTarget, and it was not one.**
    //
    // `addEventListener`, `removeEventListener` and `dispatchEvent` were all `undefined` here, and
    // `xhr instanceof EventTarget` was false. Only the legacy `xhr.onload = fn` half existed — so
    // `xhr.addEventListener('load', fn)`, which is the idiom essentially all modern code uses, was a
    // `TypeError: ... is not a function` that KILLS THE CALLING FRAME. Measured across the 20 HEAD
    // sites of `corpus-v2.tsv` (HTML + up to 12 bundles each): **8 of 16 construct an
    // `XMLHttpRequest`, and 4 of 16 call `addEventListener` within 500 characters of one.** The
    // XHR-specific event names appear 18 times (`readystatechange` 9, `progress` 4, `loadend` 3,
    // `timeout` 2). This is also `www.welt.de`'s second failure, after t612's `innerText`:
    // `TypeError: a.addEventListener is not a function`.
    //
    // Listeners live in JS on the instance rather than on the Rust EventTarget, because an XHR has no
    // node reflector for those bindings to operate on. The observable contract is what matters and it
    // is the spec's: same-callback registration is idempotent, `once` removes before invoking,
    // removal during dispatch does not disturb the run (the list is copied), and a throwing listener
    // does not prevent the others — an uncaught handler must not turn one page's bug into a dead
    // request for everyone else listening.
    XMLHttpRequest.prototype.addEventListener = function(type, fn, opts) {
        if (fn == null) return;
        if (typeof fn !== 'function' && typeof fn.handleEvent !== 'function') return;
        if (!this._ls) this._ls = {};
        var t = String(type);
        var arr = this._ls[t] || (this._ls[t] = []);
        for (var i = 0; i < arr.length; i++) { if (arr[i].fn === fn) return; }   // spec: duplicates ignored
        arr.push({ fn: fn, once: !!(opts && typeof opts === 'object' && opts.once) });
    };
    XMLHttpRequest.prototype.removeEventListener = function(type, fn) {
        if (!this._ls) return;
        var arr = this._ls[String(type)]; if (!arr) return;
        for (var i = 0; i < arr.length; i++) { if (arr[i].fn === fn) { arr.splice(i, 1); return; } }
    };
    XMLHttpRequest.prototype.dispatchEvent = function(ev) {
        if (!ev || ev.type == null) return true;
        globalThis.__xhrFire(this, String(ev.type), ev);
        return !ev.defaultPrevented;
    };
    // **ONE dispatch point for every XHR event**, so the `on*` handler and the listener list can
    // never drift apart. Before this there were SIX open-coded `if (typeof x.onfoo === 'function')`
    // sites across three delivery paths, and they had already diverged: the streaming path fired
    // `loadend`, the buffered `__deliverXhr` did not, so whether `onloadend` ran depended on whether
    // the response happened to arrive in chunks. Same rule, two implementations, one of them wrong —
    // the recurring defect of this whole session.
    globalThis.__xhrFire = function(x, type, ev) {
        ev = ev || {};
        if (ev.type == null) ev.type = type;
        if (ev.target == null) { ev.target = x; }
        if (ev.currentTarget == null) { ev.currentTarget = x; }
        var h = x['on' + type];
        if (typeof h === 'function') { try { h.call(x, ev); } catch (e) {} }
        var arr = x._ls && x._ls[type];
        if (!arr || !arr.length) return;
        var list = arr.slice();                       // removal during dispatch must not skip anyone
        for (var i = 0; i < list.length; i++) {
            var L = list[i];
            if (L.once) { x.removeEventListener(type, L.fn); }
            try { (typeof L.fn === 'function' ? L.fn : L.fn.handleEvent).call(x, ev); } catch (e) {}
        }
    };
    // `_sent` is the XHR standard's **send() flag**, and `open()` clears it: a reused XHR must accept
    // `withCredentials` again between requests, which is exactly what a connection-pooling wrapper does.
    XMLHttpRequest.prototype.open = function(m, u) { this._m = String(m || "GET"); if (/^(delete|get|head|options|post|put)$/i.test(this._m)) { this._m = this._m.toUpperCase(); } this._u = u || ""; this._h = []; this._sent = false; this.readyState = 1; };
    XMLHttpRequest.prototype.setRequestHeader = function(k, v) { if (k != null) this._h.push([k, v == null ? "" : v]); };
    XMLHttpRequest.prototype.getAllResponseHeaders = function() {
        var h = this._respHeaders; if (!h || !h.length) return "";
        // Spec: one `name: value` field per line, CRLF-terminated, header names lower-cased.
        var out = "";
        for (var i = 0; i < h.length; i++) { out += String(h[i][0]).toLowerCase() + ": " + String(h[i][1]) + "\r\n"; }
        return out;
    };
    XMLHttpRequest.prototype.getResponseHeader = function(name) {
        var h = this._respHeaders; if (!h) return null;
        name = String(name).toLowerCase(); var vals = [];
        for (var i = 0; i < h.length; i++) { if (String(h[i][0]).toLowerCase() === name) vals.push(h[i][1]); }
        return vals.length ? vals.join(", ") : null;
    };
    // Cancel an in-flight request. This was a **no-op**, so an aborted XHR still fired `onload` with
    // the full response when the host delivered it — a search-as-you-type box that fires a request per
    // keystroke and `abort()`s the stale one would apply the OLD response over the new (the classic
    // race), and any request library's cancel path did nothing. Now abort drops the pending callback
    // (a late `__deliverXhr` for this id finds no object and is a no-op — the response cannot resolve a
    // cancelled request) and fires `readystatechange` → `abort` → `loadend`, per the XHR standard.
    XMLHttpRequest.prototype.abort = function() {
        if (this._id != null) { delete __xhrObj[this._id]; }
        this.status = 0; this.statusText = ""; this.responseText = ""; this.response = "";
        this._respHeaders = [];
        this.readyState = 4; // DONE while the events fire...
        globalThis.__xhrFire(this, 'readystatechange');
        globalThis.__xhrFire(this, 'abort');
        globalThis.__xhrFire(this, 'loadend');
        this.readyState = 0; // ...then back to UNSENT (XHR standard's abort() steps),
        this._sent = false;  // ...with the send() flag unset, so the object is reusable.
    };
    XMLHttpRequest.prototype.send = function(body) {
        var id = ++__fetchId; __xhrObj[id] = this; this._id = id; this._sent = true;
        var hdrs = __encHeaders(this._h);
        var payload;
        if (body && body.__isFormData) {
            // Same as fetch: a FormData body is multipart/form-data with a browser-generated boundary,
            // so a File part is actually uploaded instead of stringified to "[object File]".
            var boundary = __multipartBoundary();
            payload = body.__multipart(boundary);
            hdrs = __withContentType(hdrs, "multipart/form-data; boundary=" + boundary);
        } else {
            payload = (body != null ? String(body) : "");
        }
        __pendingFetches.push(id + "\x01x\x01" + this._m + "\x01" + this._u + "\x01" + hdrs + "\x01" + payload);
    };
    globalThis.__deliverXhr = function(id, status, text, headers, raw) {
        var x = __xhrObj[id]; if (!x) return; delete __xhrObj[id];
        x._respHeaders = headers || [];
        x.status = status; x.statusText = ""; x.responseText = text;
        // `responseType = 'arraybuffer'` is how every adaptive player fetches a media segment, so it
        // reads the binary channel rather than the decoded text.
        x.response = (x.responseType === "json")
            ? (function(){ try { return JSON.parse(text); } catch (e) { return null; } })()
            : (x.responseType === "arraybuffer")
                ? globalThis.__bodyBytes(text, raw).buffer
                : (x.responseType === "blob")
                    ? new globalThis.Blob([text])
                    : text;
        x.readyState = 4;
        globalThis.__xhrFire(x, 'readystatechange');
        globalThis.__xhrFire(x, status === 0 ? 'error' : 'load');
        // **`loadend` fires HERE TOO.** It did not: the streaming path fired it and this one did not,
        // so `onloadend` ran or did not depending on whether the response happened to arrive in
        // chunks — a spec event whose delivery was a function of transport chunking.
        globalThis.__xhrFire(x, 'loadend');
    };

    // Kind-agnostic delivery: the host settles a request by id without tracking whether it was
    // a fetch or an XHR.
    globalThis.__deliver = function(id, status, text, headers, raw) {
        if (__fetchCb[id]) { globalThis.__deliverFetch(id, status, text, headers, raw); return; }
        if (__xhrObj[id]) { globalThis.__deliverXhr(id, status, text, headers, raw); return; }
    };

    // ---------------------------------------------------------------------------------------------
    // **DOM interface constructors — because frameworks `instanceof` constantly.**
    //
    // React's scheduled work throws `invalid 'instanceof' operand` on `node instanceof
    // HTMLIFrameElement` — not because the node is wrong, but because the CONSTRUCTOR is `undefined`,
    // and `x instanceof undefined` is a TypeError. That single missing global stops React's render
    // dead, after `nodeType` and `ownerDocument` have already let it get that far.
    //
    // Our reflectors are plain objects, so there is no real prototype chain to hang these off. But
    // `instanceof` does not require one: `Symbol.hasInstance` lets a constructor answer the question
    // directly, which is exactly the question the frameworks are asking — "is this an iframe?", "is
    // this an input?" — and answering it correctly matters far more than the prototype chain they are
    // using to ask it.
    //
    // (Also `MessageChannel` and `performance`, both of which the schedulers feature-detect. React
    // falls back gracefully without them; plenty of libraries do not.)
    (function(){
      // **Never clobber a constructor that already exists — it is load-bearing.**
      //
      // `HTMLElement` is not an inert marker here: the custom-elements shim defines it, and its
      // constructor RETURNS the element under upgrade so that `class X extends HTMLElement` gets the
      // real element as its `this`. Replacing it with a throwing "Illegal constructor" broke every
      // custom element and every `attachShadow` in the JS conformance suite — the gate caught it
      // immediately, which is the entire reason the gate exists.
      //
      // So: attach `Symbol.hasInstance` to whatever is already there, and only *define* the ones that
      // do not exist. The frameworks get their `instanceof` either way, and nothing that already works
      // stops working.
      // The REAL prototypes, built in Rust (see dom_bindings::dom_protos). The chain is
      //   instance -> HTMLElement.prototype -> Element.prototype -> Node.prototype -> EventTarget.prototype
      // and every DOM method is an own-property of Node.prototype — not of the element, as it used to be.
      var REAL = {
        EventTarget:      globalThis.__protoEventTarget,
        Node:             globalThis.__protoNode,
        Element:          globalThis.__protoElement,
        HTMLElement:      globalThis.__protoHTMLElement,
        Document:         globalThis.__protoDocument,
        Text:             globalThis.__protoNode,
        Comment:          globalThis.__protoNode,
        DocumentFragment: globalThis.__protoNode,
      };

      // ── **THE TAG → INTERFACE-NAME MAP, TAUGHT BY THE `iface()` CALLS THEMSELVES.**
      //
      // `Object.prototype.toString.call(el)` must read `[object HTMLDivElement]`, and the only place
      // that already knows a `DIV` is an `HTMLDivElement` is the ~70-entry `iface('HTMLDivElement',
      // tagIs('DIV'))` list below. Writing a SECOND list beside it is this project's most-repeated
      // defect shape — *one rule, N implementations* (t720-724) — so the predicate carries its own
      // tags (`tagIs`/`tagIn` stamp `__tags`) and `iface` harvests them here. A new interface added to
      // the list below gets its brand for free; one added WITHOUT a tag predicate falls through to
      // the honest coarse answer rather than to a stale hard-coded name.
      var TAG_IFACE = Object.create(null);

      function iface(name, test) {
        if (test && test.__tags) {
          for (var __t = 0; __t < test.__tags.length; __t++) { TAG_IFACE[test.__tags[__t]] = name; }
        }
        var C = globalThis[name];
        if (typeof C !== 'function') {
          // Constructible and inert — NOT throwing. A base class that throws on `super()` is
          // indistinguishable, from the author's side, from a browser that does not support classes.
          C = function(){ return this; };
          Object.defineProperty(C, 'name', { value: name });
          // Point the constructor at the REAL prototype where one exists, instead of a fresh `{}`.
          // A fake `{}` is why `Element.prototype.setAttribute` was `undefined` for sixty ticks, and why
          // patching a DOM prototype silently did nothing — the fake was not in any instance's chain.
          C.prototype = REAL[name] || {};
          globalThis[name] = C;
        }
        // A SUBCLASS inherits this property, and must get the ordinary prototype test back, or
        // `x instanceof MyElement` answers for every element there is (W7.H4.b.a.a).
        var has = function(o){
          return this === C ? test(o) : Function.prototype[Symbol.hasInstance].call(this, o);
        };
        try { Object.defineProperty(C, Symbol.hasInstance, { value: has, configurable: true }); }
        catch (e) { /* a frozen builtin: its own instanceof is already right */ }
        return C;
      }
      var isEl   = function(o){ return !!o && o.nodeType === 1; };
      var isNode = function(o){ return !!o && typeof o.nodeType === 'number'; };
      var tagIs  = function(t){
        var f = function(o){ return isEl(o) && o.tagName === t; };
        f.__tags = [t];   // what teaches TAG_IFACE; see the map's comment above
        return f;
      };

      // ── The prototype accessor bridge — what Svelte 5 needs, and what nothing else asks for.
      //
      // Our reflectors carry their DOM members as OWN properties: `define_members` installs them on
      // each object, and there is no shared prototype chain. That is fine for every framework that
      // simply *uses* the DOM — `node.firstChild` finds the own accessor and works.
      //
      // Svelte 5 does not use the DOM that way. For speed it reaches past the instance and lifts the
      // raw accessor functions straight off the interface prototypes, once, at startup:
      //
      //     first_child_getter = get_descriptor(Node.prototype, 'firstChild').get;
      //     next_sibling_getter = get_descriptor(Node.prototype, 'nextSibling').get;
      //
      // and then calls them as `first_child_getter.call(node)` on every node it walks. With an empty
      // `Node.prototype`, `get_descriptor(...)` is `undefined` and `.get` throws:
      //
      //     TypeError: can't access property "get", a(...) is undefined
      //
      // — thrown inside an async mount, so it surfaced only as an unhandled promise rejection, and
      // `#app` stayed empty with nothing to point at.
      //
      // So: put real accessor descriptors on the prototypes. Each one looks up the OWN descriptor of
      // whatever `this` it was called with and delegates. It reads the own descriptor rather than the
      // property, which is what keeps this from recursing infinitely when `this` has no own accessor.
      // The prototypes are not in our reflectors' chain, so these exist purely to be *lifted* — which
      // is precisely the use Svelte makes of them.
      function bridge(proto, names) {
        names.forEach(function(name) {
          if (Object.getOwnPropertyDescriptor(proto, name)) return;
          Object.defineProperty(proto, name, {
            configurable: true,
            get: function() {
              var d = Object.getOwnPropertyDescriptor(this, name);
              return d && d.get ? d.get.call(this) : (d ? d.value : undefined);
            },
            set: function(v) {
              var d = Object.getOwnPropertyDescriptor(this, name);
              if (d && d.set) { d.set.call(this, v); }
              else { Object.defineProperty(this, name, { value: v, writable: true, configurable: true }); }
            }
          });
        });
      }
      var NODE_ACCESSORS = ['firstChild','lastChild','nextSibling','previousSibling','parentNode',
                            'parentElement','childNodes','textContent','nodeValue','nodeType',
                            'nodeName','ownerDocument','isConnected'];
      var EL_ACCESSORS   = ['className','id','innerHTML','outerHTML','innerText','children',
                            'firstElementChild','lastElementChild','nextElementSibling',
                            'previousElementSibling','tagName','attributes'];
      var CD_ACCESSORS   = ['data','nodeValue','textContent'];

      iface('EventTarget', function(o){
        return isNode(o) || o === globalThis
          || (!!o && Object.prototype.isPrototypeOf.call(REAL.EventTarget, o));
      });
      // **`class Store extends EventTarget` — a target that is not a node** (W7.H4.b.a.a). The three
      // members on the real prototype are native and need an arena node; on any other object they did
      // nothing at all, silently, so an app's own model never told its view it had changed.
      (function () {
        var P = REAL.EventTarget;
        if (!P) return;
        var lists = new WeakMap();
        function listOf(o, type) {
          var m = lists.get(o);
          if (!m) { m = new Map(); lists.set(o, m); }
          var l = m.get(type);
          if (!l) { l = []; m.set(type, l); }
          return l;
        }
        function cap(opts) { return opts === true || !!(opts && opts.capture); }
        var plain = {
          addEventListener: function (type, fn, opts) {
            if (!fn) return;
            var l = listOf(this, String(type)), c = cap(opts);
            for (var i = 0; i < l.length; i++) { if (l[i].fn === fn && l[i].cap === c) return; }
            var rec = { fn: fn, cap: c, once: !!(opts && opts.once) };
            var sig = opts && opts.signal;
            if (sig) {
              if (sig.aborted) return;
              sig.addEventListener('abort', function () { var i = l.indexOf(rec); if (i >= 0) l.splice(i, 1); });
            }
            l.push(rec);
          },
          removeEventListener: function (type, fn, opts) {
            var l = listOf(this, String(type)), c = cap(opts);
            for (var i = 0; i < l.length; i++) {
              if (l[i].fn === fn && l[i].cap === c) { l.splice(i, 1); return; }
            }
          },
          dispatchEvent: function (ev) {
            var self = this;
            var put = function (k, v) {
              try { Object.defineProperty(ev, k, { value: v, configurable: true, writable: true }); } catch (e) {}
            };
            put('target', self);
            put('currentTarget', self);
            var type = String(ev.type), l = listOf(self, type).slice();
            for (var i = 0; i < l.length; i++) {
              if (l[i].once) { plain.removeEventListener.call(self, type, l[i].fn, l[i].cap); }
              try {
                if (typeof l[i].fn === 'function') l[i].fn.call(self, ev);
                else if (typeof l[i].fn.handleEvent === 'function') l[i].fn.handleEvent(ev);
              } catch (e) { if (typeof globalThis.__reportError === 'function') { globalThis.__reportError(e); } }
              if (ev._stopImmediate) break;
            }
            put('currentTarget', null);
            return !ev.defaultPrevented;
          }
        };
        Object.keys(plain).forEach(function (name) {
          var native = P[name];
          if (typeof native !== 'function') return;
          P[name] = function () {
            // A node inherits `nodeType` from `Node.prototype`; nothing else has one.
            return (typeof this.nodeType === 'number' ? native : plain[name]).apply(this, arguments);
          };
        });
      })();
      iface('Node', isNode);
      iface('Element', isEl);
      iface('HTMLElement', isEl);
      iface('SVGElement', function(o){ return isEl(o) && o.tagName === 'SVG'; });
      iface('Text', function(o){ return !!o && o.nodeType === 3; });

      iface('Comment', function(o){ return !!o && o.nodeType === 8; });
      // CharacterData is the abstract base of Text (3), Comment (8), ProcessingInstruction (7) and
      // CDATASection (4) — `dom/nodes/Document-create{TextNode,Comment}` assert `c instanceof
      // CharacterData` FIRST, so its absence (a ReferenceError) aborted every one of those subtests.
      iface('CharacterData', function(o){ return !!o && (o.nodeType === 3 || o.nodeType === 8 || o.nodeType === 7 || o.nodeType === 4); });
      iface('DocumentFragment', function(o){ return !!o && o.nodeType === 11; });

      // ── Text, Comment and DocumentFragment are CONSTRUCTABLE (`new Text('x')`, `new Comment('x')`,
      //    `new DocumentFragment()`), not merely `instanceof` targets. `iface()` above gives every
      //    interface an *inert* constructor that returns an empty `{}` — right for the un-constructable
      //    ones (Element, Node) but wrong for these three, where the spec mints a real detached node
      //    owned by the current document. `new Text('x')` was returning `{data: undefined, nodeType:
      //    undefined}`, so every test (and every library) that builds a node with `new Text()` got a
      //    dead object. Delegating to the existing `document.create*` factories (evaluated at call time,
      //    when `document` is fully wired) makes them real; `hasInstance` from `iface` still answers
      //    `instanceof` via the nodeType predicate, so the flat-prototype node still tests true.
      (function () {
        var mkCtor = function (name, build, test) {
          var C = function (arg) { return build(arg); };
          try { Object.defineProperty(C, 'name', { value: name }); } catch (e) {}
          C.prototype = (typeof REAL !== 'undefined' && REAL[name]) ||
                        (globalThis[name] && globalThis[name].prototype) || {};
          try { Object.defineProperty(C, Symbol.hasInstance, { value: test, configurable: true }); }
          catch (e) {}
          globalThis[name] = C;
        };
        mkCtor('Text',
          function (d) { return globalThis.document.createTextNode(d === undefined ? '' : String(d)); },
          function (o) { return !!o && o.nodeType === 3; });
        mkCtor('Comment',
          function (d) { return globalThis.document.createComment(d === undefined ? '' : String(d)); },
          function (o) { return !!o && o.nodeType === 8; });
        mkCtor('DocumentFragment',
          function () { return globalThis.document.createDocumentFragment(); },
          function (o) { return !!o && o.nodeType === 11; });
      })();

      // ── The Node interface CONSTANTS + compareDocumentPosition. Ordinary code writes
      //    `n.nodeType === Node.ELEMENT_NODE` and libraries order the DOM with
      //    `a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING`. Absent, the first is
      //    `=== undefined` (silently false) and the second throws.
      (function(){
        var NC = {
          ELEMENT_NODE:1, ATTRIBUTE_NODE:2, TEXT_NODE:3, CDATA_SECTION_NODE:4,
          ENTITY_REFERENCE_NODE:5, ENTITY_NODE:6, PROCESSING_INSTRUCTION_NODE:7, COMMENT_NODE:8,
          DOCUMENT_NODE:9, DOCUMENT_TYPE_NODE:10, DOCUMENT_FRAGMENT_NODE:11, NOTATION_NODE:12,
          DOCUMENT_POSITION_DISCONNECTED:1, DOCUMENT_POSITION_PRECEDING:2, DOCUMENT_POSITION_FOLLOWING:4,
          DOCUMENT_POSITION_CONTAINS:8, DOCUMENT_POSITION_CONTAINED_BY:16,
          DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC:32
        };
        var N = globalThis.Node;
        for (var k in NC) {
          try { Object.defineProperty(N, k, { value: NC[k], enumerable: true }); } catch (e) {}
          try { Object.defineProperty(N.prototype, k, { value: NC[k], enumerable: true }); } catch (e) {}
        }
        if (typeof N.prototype.compareDocumentPosition !== 'function') {
          N.prototype.compareDocumentPosition = function(other){
            if (other === this) return 0;
            var chain = function(n){ var c=[]; while(n){ c.push(n); n=n.parentNode; } return c; };
            var ca = chain(this), cb = chain(other);
            if (ca[ca.length-1] !== cb[cb.length-1]) {           // different roots → disconnected
              return NC.DOCUMENT_POSITION_DISCONNECTED | NC.DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC |
                     NC.DOCUMENT_POSITION_PRECEDING;
            }
            if (cb.indexOf(this) >= 0)                            // this is an ancestor of other
              return NC.DOCUMENT_POSITION_CONTAINED_BY | NC.DOCUMENT_POSITION_FOLLOWING;
            if (ca.indexOf(other) >= 0)                          // other is an ancestor of this
              return NC.DOCUMENT_POSITION_CONTAINS | NC.DOCUMENT_POSITION_PRECEDING;
            ca.reverse(); cb.reverse();                          // now [root ... node]
            var i=0; while(i<ca.length && i<cb.length && ca[i]===cb[i]) i++;
            var parent = ca[i-1], childA = ca[i], childB = cb[i];
            var kids = parent.childNodes;
            for (var k=0;k<kids.length;k++){
              if (kids[k]===childA) return NC.DOCUMENT_POSITION_FOLLOWING;  // this earlier → other follows
              if (kids[k]===childB) return NC.DOCUMENT_POSITION_PRECEDING;  // other earlier
            }
            return NC.DOCUMENT_POSITION_DISCONNECTED;
          };
        }
      })();

      // ── HTMLMediaElement — **an honest NO, not a TypeError.**
      //
      // We cannot decode video or audio. That is a real limit and it is not going away this tick. What
      // is NOT acceptable is the shape the limit currently takes: `video.play` is `undefined`, so a
      // site that calls it throws and takes the whole page down, and a site that *politely feature-
      // detects* with `if (v.canPlayType('video/mp4'))` reads `undefined` and cannot even be told no.
      //
      // Graceful degradation is not doing nothing. It is **answering the question honestly**, and the
      // spec already has the exact vocabulary for a browser that cannot play a thing:
      //
      //   canPlayType(t)  →  ''   the empty string IS the spec's "no"
      //   play()          →  a REJECTED promise (NotSupportedError). Every player library on the web
      //                      already handles this path, because autoplay policies make rejection
      //                      routine in real browsers — so this is the best-tested failure mode there is.
      //   error           →  MediaError { code: 4 }  (MEDIA_ERR_SRC_NOT_SUPPORTED)
      //   readyState      →  0 (HAVE_NOTHING)   networkState → 3 (NETWORK_NO_SOURCE)
      //
      // A site told *that* hides its player and shows its fallback. A site told `undefined` throws.
      // The poster still renders (see `fetch_images_owned`), so what the user sees is the frame the
      // author chose — which is exactly what a real browser shows before you press play.
      // ── **`<canvas>.getContext()` — it THREW, and a throw takes the page with it.**
      //
      // Only ~3% of the corpus uses `<canvas>`, which is why this is not a rasterizer yet. But
      // `getContext` was **undefined**, so `ctx.fillRect(...)` on the next line was a `TypeError`, and a
      // charting library that initialises at boot took the whole bundle down with it. **3% of sites
      // using a feature is 3% of sites BROKEN when that feature throws** — the usage number and the
      // damage number are not the same number.
      //
      // So: a real 2D context object, with the real surface, whose drawing operations are no-ops. A
      // blank chart on a working page. That is the same trade as `<video>` (poster + an honest "cannot
      // play") and it is the right one: legible beats absent, and absent beats an exception.
      //
      // `getContext('webgl')` returns **null**, which is the spec's way of saying "this browser cannot
      // give you that context" — every library on the web already branches on it, because that is what
      // a machine without a GPU returns.
      //
      // Rasterizing this for real is genuinely within reach — `tiny-skia` already backs our painter and
      // has paths, fills and strokes — and it is on the list. It is not on TODAY's list, because
      // `localStorage` is 27% and forms are 50%.
      globalThis.__manukCanvas = function(el) {
        if (!el || el.__canvasReady) { return el; }
        Object.defineProperty(el, '__canvasReady', { value: true, enumerable: false });

        // ── `canvas.width` / `canvas.height` — IDL attributes that REFLECT the content attributes,
        // defaulting to 300x150.
        //
        // They were simply absent, so `el.width` read `undefined` and the backing store fell back to
        // 300x150 for every canvas on the web. The drawing was then correct *inside a 300x150 surface*,
        // which the painter dutifully scaled down into the element's real box — so a chart drawn at its
        // true size came out as a smudge in the corner, and everything else was transparent. **The
        // pixels were right and the surface was wrong**, which is a far more confusing bug than a blank
        // canvas, because `getImageData` agrees with you the whole way.
        //
        // Assigning either one also RESIZES and CLEARS the surface — that is the spec, and it is the
        // idiomatic way to erase a canvas, so a chart library that re-renders on resize depends on it.
        ['width', 'height'].forEach(function (dim) {
          var dflt = dim === 'width' ? 300 : 150;
          Object.defineProperty(el, dim, {
            configurable: true,
            get: function () {
              var v = parseInt(el.getAttribute(dim), 10);
              return (isNaN(v) || v < 0) ? dflt : v;
            },
            set: function (v) {
              v = parseInt(v, 10);
              el.setAttribute(dim, String((isNaN(v) || v < 0) ? dflt : v));
              el.__cvInit(el.width, el.height);
            },
          });
        });

        // ── COLOUR. Everything the spec calls a "CSS color" that a chart library actually emits.
        function color(v) {
          // A gradient used where a flat colour is required (conic, or a gradient with <2 stops) falls
          // back to its last stop. `__stops` are `[offset, r, g, b, a]` tuples (see `makeGrad`).
          if (v && v.__grad) { var st = v.__stops.length ? v.__stops[v.__stops.length-1] : null;
                               return st ? [st[1], st[2], st[3], st[4]] : [0,0,0,1]; }
          var s = String(v == null ? '#000' : v).trim().toLowerCase();
          var NAMED = { black:[0,0,0], white:[255,255,255], red:[255,0,0], green:[0,128,0],
                        blue:[0,0,255], gray:[128,128,128], grey:[128,128,128], silver:[192,192,192],
                        yellow:[255,255,0], orange:[255,165,0], purple:[128,0,128], transparent:[0,0,0,0] };
          if (NAMED[s]) { var n = NAMED[s]; return [n[0], n[1], n[2], n.length > 3 ? n[3] : 1]; }
          var m;
          if ((m = /^#([0-9a-f]{3})$/.exec(s))) {
            return [parseInt(m[1][0]+m[1][0],16), parseInt(m[1][1]+m[1][1],16), parseInt(m[1][2]+m[1][2],16), 1];
          }
          if ((m = /^#([0-9a-f]{6})$/.exec(s))) {
            return [parseInt(s.slice(1,3),16), parseInt(s.slice(3,5),16), parseInt(s.slice(5,7),16), 1];
          }
          if ((m = /^#([0-9a-f]{8})$/.exec(s))) {
            return [parseInt(s.slice(1,3),16), parseInt(s.slice(3,5),16), parseInt(s.slice(5,7),16),
                    parseInt(s.slice(7,9),16)/255];
          }
          if ((m = /^rgba?\(([^)]+)\)$/.exec(s))) {
            var p = m[1].split(/[,\s\/]+/).filter(function(x){ return x.length; });
            var c = function(i){ var t = p[i] || '0';
              return t.indexOf('%') >= 0 ? Math.round(parseFloat(t) * 2.55) : parseInt(t, 10) || 0; };
            return [c(0), c(1), c(2), p.length > 3 ? parseFloat(p[3]) : 1];
          }
          return [0, 0, 0, 1];   // unparseable: black, exactly as a browser does
        }

        // ── TRANSFORM. A 2x3 matrix stack, multiplied in JS. Rust receives it already resolved.
        function mul(a, b) {
          return [a[0]*b[0] + a[2]*b[1],       a[1]*b[0] + a[3]*b[1],
                  a[0]*b[2] + a[2]*b[3],       a[1]*b[2] + a[3]*b[3],
                  a[0]*b[4] + a[2]*b[5] + a[4], a[1]*b[4] + a[3]*b[5] + a[5]];
        }

        el.getContext = function(kind) {
          kind = String(kind || '2d').toLowerCase();
          if (kind !== '2d') {
            // The spec's "cannot": every library already branches on a null WebGL context, because that
            // is what a machine without a GPU returns. We have no GPU tier here yet.
            return null;
          }
          if (el.__ctx) { return el.__ctx; }
          el.__cvInit(el.width || 300, el.height || 150);

          var ctx = {
            canvas: el,
            fillStyle: '#000', strokeStyle: '#000', lineWidth: 1, globalAlpha: 1,
            lineCap: 'butt', lineJoin: 'miter', miterLimit: 10, lineDashOffset: 0,
            font: '10px sans-serif', textAlign: 'start', textBaseline: 'alphabetic', direction: 'inherit',
            globalCompositeOperation: 'source-over', imageSmoothingEnabled: true,
            shadowBlur: 0, shadowColor: 'rgba(0,0,0,0)', shadowOffsetX: 0, shadowOffsetY: 0, filter: 'none',
          };
          var M = [1, 0, 0, 1, 0, 0];      // current transform
          var STACK = [];                  // save()/restore()
          var P = [];                      // the current path, as the flat command stream Rust reads

          function rgba(style) {
            var c = color(style);
            return [c[0], c[1], c[2], (c.length > 3 ? c[3] : 1) * (ctx.globalAlpha == null ? 1 : ctx.globalAlpha)];
          }

          // A real (linear/radial) gradient with >=2 stops rasterizes through the native shader. Conic
          // gradients (no tiny-skia SweepGradient in this build) and single-stop gradients fall back to
          // the flat last-stop colour via `color()`, so they are excluded here.
          function isGrad(style) {
            return !!(style && style.__grad && style.__stops && style.__stops.length >= 2);
          }
          function isPat(style) { return !!(style && style.__pattern); }
          function curAlpha() { return ctx.globalAlpha == null ? 1 : ctx.globalAlpha; }
          // Flatten a gradient to the spec Rust reads: [kind, x0,y0,r0, x1,y1,r1, off,r,g,b,a, …].
          // globalAlpha folds into each stop's alpha, matching how it modulates a flat fill.
          function gradSpec(g) {
            var ga = (ctx.globalAlpha == null ? 1 : ctx.globalAlpha);
            var spec = [g.__kind, g.__geo[0], g.__geo[1], g.__geo[2], g.__geo[3], g.__geo[4], g.__geo[5]];
            for (var i = 0; i < g.__stops.length; i++) {
              var s = g.__stops[i];
              spec.push(s[0], s[1], s[2], s[3], s[4] * ga);
            }
            return spec;
          }

          // ── State
          ctx.save = function(){ STACK.push({ m: M.slice(), fs: ctx.fillStyle, ss: ctx.strokeStyle,
                                              lw: ctx.lineWidth, ga: ctx.globalAlpha }); };
          ctx.restore = function(){ var s = STACK.pop(); if (!s) return;
                                    M = s.m; ctx.fillStyle = s.fs; ctx.strokeStyle = s.ss;
                                    ctx.lineWidth = s.lw; ctx.globalAlpha = s.ga; };
          ctx.translate = function(x, y){ M = mul(M, [1, 0, 0, 1, +x || 0, +y || 0]); };
          ctx.scale     = function(x, y){ M = mul(M, [+x || 0, 0, 0, +y || 0, 0, 0]); };
          ctx.rotate    = function(a){ var c = Math.cos(+a || 0), s = Math.sin(+a || 0);
                                       M = mul(M, [c, s, -s, c, 0, 0]); };
          ctx.transform = function(a,b,c,d,e,f){ M = mul(M, [+a||0, +b||0, +c||0, +d||0, +e||0, +f||0]); };
          ctx.setTransform = function(a,b,c,d,e,f){
            M = (a && typeof a === 'object')
              ? [a.a||1, a.b||0, a.c||0, a.d||1, a.e||0, a.f||0]
              : [+a||0, +b||0, +c||0, +d||0, +e||0, +f||0];
          };
          ctx.resetTransform = function(){ M = [1, 0, 0, 1, 0, 0]; };
          ctx.getTransform = function(){ return { a:M[0], b:M[1], c:M[2], d:M[3], e:M[4], f:M[5] }; };

          // ── Rects
          ctx.fillRect = function(x, y, w, h){
            var fs = ctx.fillStyle, rc = [5, +x||0, +y||0, +w||0, +h||0];
            if (isPat(fs)) { el.__cvPathPattern(rc, true, fs.__nodeId, fs.__rep, curAlpha(), 0, M); return; }
            if (isGrad(fs)) { el.__cvPathGradient(rc, true, gradSpec(fs), 0, M); return; }
            var c = rgba(fs);
            el.__cvRect(+x||0, +y||0, +w||0, +h||0, c[0], c[1], c[2], c[3], 0, M);
          };
          ctx.strokeRect = function(x, y, w, h){
            var lw = Math.max(+ctx.lineWidth || 1, 0.01);
            var ss = ctx.strokeStyle, rc = [5, +x||0, +y||0, +w||0, +h||0];
            if (isPat(ss)) { el.__cvPathPattern(rc, false, ss.__nodeId, ss.__rep, curAlpha(), lw, M); return; }
            if (isGrad(ss)) { el.__cvPathGradient(rc, false, gradSpec(ss), lw, M); return; }
            var c = rgba(ss);
            el.__cvRect(+x||0, +y||0, +w||0, +h||0, c[0], c[1], c[2], c[3], lw, M);
          };
          ctx.clearRect = function(x, y, w, h){ el.__cvClear(+x||0, +y||0, +w||0, +h||0, M); };

          // ── Paths. Accumulated as [op, args...] and rasterized in ONE native call, because a chart
          // with 10,000 points must not pay 10,000 FFI crossings.
          ctx.beginPath = function(){ P = []; };
          ctx.closePath = function(){ P.push(4); };
          ctx.moveTo = function(x, y){ P.push(0, +x||0, +y||0); };
          ctx.lineTo = function(x, y){ P.push(1, +x||0, +y||0); };
          ctx.quadraticCurveTo = function(cx, cy, x, y){ P.push(2, +cx||0, +cy||0, +x||0, +y||0); };
          ctx.bezierCurveTo = function(a,b,c,d,e,f){ P.push(3, +a||0,+b||0,+c||0,+d||0,+e||0,+f||0); };
          ctx.rect = function(x, y, w, h){ P.push(5, +x||0, +y||0, +w||0, +h||0); };
          ctx.roundRect = function(x, y, w, h){ P.push(5, +x||0, +y||0, +w||0, +h||0); };
          // `arc` is flattened to cubics here rather than added as a Rust op: it keeps the command
          // stream to six primitives, and the error at this segment count is well under a pixel.
          ctx.arc = function(cx, cy, r, a0, a1, ccw){
            cx = +cx||0; cy = +cy||0; r = +r||0; a0 = +a0||0; a1 = +a1||0;
            var span = a1 - a0;
            if (ccw) { if (span > 0) span -= 2*Math.PI; } else { if (span < 0) span += 2*Math.PI; }
            var n = Math.max(2, Math.ceil(Math.abs(span) / (Math.PI/8)));
            for (var i = 0; i <= n; i++) {
              var t = a0 + span * (i/n), x = cx + r*Math.cos(t), y = cy + r*Math.sin(t);
              P.push(i === 0 ? 0 : 1, x, y);
            }
          };
          ctx.arcTo = function(x1, y1, x2, y2){ ctx.lineTo(x1, y1); ctx.lineTo(x2, y2); };
          ctx.ellipse = function(cx, cy, rx, ry, rot, a0, a1, ccw){ ctx.arc(cx, cy, Math.max(+rx||0, +ry||0), a0, a1, ccw); };
          // `fill(path?, rule?)` / `stroke(path?)` — a `Path2D` first argument rasterizes ITS command
          // stream instead of the context's current path, which is how charting/graphics libraries
          // reuse a pre-built shape (`ctx.fill(new Path2D(iconD))`) without re-issuing every segment.
          // Duck-typed on `__cmds` so a bare fill-rule string (`ctx.fill('evenodd')`) still falls to `P`.
          ctx.fill = function(arg){
            var cmds = (arg && arg.__cmds) ? arg.__cmds : P;
            var fs = ctx.fillStyle;
            if (isPat(fs)) { el.__cvPathPattern(cmds, true, fs.__nodeId, fs.__rep, curAlpha(), 0, M); return; }
            if (isGrad(fs)) { el.__cvPathGradient(cmds, true, gradSpec(fs), 0, M); return; }
            var c = rgba(fs);
            el.__cvPath(cmds, true, c[0], c[1], c[2], c[3], 0, M);
          };
          ctx.stroke = function(arg){
            var cmds = (arg && arg.__cmds) ? arg.__cmds : P;
            var lw = Math.max(+ctx.lineWidth || 1, 0.01);
            var ss = ctx.strokeStyle;
            if (isPat(ss)) { el.__cvPathPattern(cmds, false, ss.__nodeId, ss.__rep, curAlpha(), lw, M); return; }
            if (isGrad(ss)) { el.__cvPathGradient(cmds, false, gradSpec(ss), lw, M); return; }
            var c = rgba(ss);
            el.__cvPath(cmds, false, c[0], c[1], c[2], c[3], lw, M);
          };
          ctx.clip = function(){};                      // honest no-op: clipping is not wired yet
          ctx.isPointInPath = function(){ return false; };

          // ── Text. Rasterized through the SAME swash pipeline as DOM text (see `canvas.rs`).
          //
          // The parsing and the arithmetic live here; only a resolved pen origin, colour, size and
          // family list cross into Rust — the division of labour every other op in this file uses.

          // The `ctx.font` CSS shorthand. Order is [style] [variant] [weight] [stretch] size[/lh] family,
          // and the family is everything after the size — which is what makes the size token the anchor
          // to parse around rather than trying to tokenize left-to-right.
          var parseFont = function(spec) {
            var s = String(spec == null ? '' : spec).trim();
            var bold = false, italic = false, size = 10, family = 'sans-serif';
            // The size token: the first length, optionally followed by /line-height (which canvas
            // ignores — there is no line box here to apply it to).
            var m = s.match(/(^|\s)(-?[\d.]+)(px|pt|pc|in|cm|mm|em|rem|%)(\s*\/\s*[^\s]+)?\s+(.+)$/);
            if (m) {
              var n = parseFloat(m[2]);
              var unit = m[3];
              // Absolute units only; em/rem/% have no element context inside a canvas, so they resolve
              // against the 16px initial font size rather than silently becoming pixels.
              var mul = unit === 'pt' ? (96/72) : unit === 'pc' ? 16 : unit === 'in' ? 96 :
                        unit === 'cm' ? (96/2.54) : unit === 'mm' ? (96/25.4) :
                        (unit === 'em' || unit === 'rem') ? 16 : unit === '%' ? 0.16 : 1;
              if (n === n && n > 0) { size = n * mul; }
              family = m[5].trim();
              var pre = s.slice(0, m.index).toLowerCase();
              italic = /(^|\s)(italic|oblique)(\s|$)/.test(pre);
              // 'bold', 'bolder', or a numeric weight >= 600 — sites write all three.
              bold = /(^|\s)(bold|bolder)(\s|$)/.test(pre) || /(^|\s)([6-9]\d\d|1000)(\s|$)/.test(pre);
            }
            return { size: size, family: family, bold: bold, italic: italic };
          };

          var measureRaw = function(t, f) {
            var r = el.__cvMeasureText(String(t == null ? '' : t), f.size, f.family, f.bold, f.italic);
            return r || [0, 0, 0];
          };

          // textAlign/textBaseline are pen-origin offsets, and they are the difference between a
          // centred chart label and one starting at the centre. 'start'/'end' follow `direction`.
          var alignDx = function(w, rtl) {
            var a = ctx.textAlign;
            if (a === 'center') { return -w / 2; }
            if (a === 'right')  { return -w; }
            if (a === 'left')   { return 0; }
            if (a === 'end')    { return rtl ? 0 : -w; }
            return rtl ? -w : 0;                      // 'start' (the initial value)
          };
          var baselineDy = function(asc, desc) {
            var b = ctx.textBaseline;
            if (b === 'top' || b === 'hanging') { return asc; }
            if (b === 'middle') { return (asc - desc) / 2; }
            if (b === 'bottom') { return -desc; }
            return 0;                                  // 'alphabetic' / 'ideographic'
          };

          var drawText = function(t, x, y, maxWidth, style) {
            t = String(t == null ? '' : t);
            if (!t) { return; }
            var f = parseFont(ctx.font);
            var rtl = ctx.direction === 'rtl';
            var mt = measureRaw(t, f);
            var w = mt[0];
            // maxWidth is condensed inside Rust (it must be applied to the SHAPED width), so the
            // alignment offset uses the width the text will actually occupy.
            if (maxWidth > 0 && w > maxWidth) { w = maxWidth; }
            var c = color(style);
            el.__cvText(t, x + alignDx(w, rtl), y + baselineDy(mt[1], mt[2]),
                        c[0], c[1], c[2], c[3] * ctx.globalAlpha,
                        f.size, f.family, f.bold, f.italic, rtl,
                        (maxWidth > 0 ? maxWidth : 0), M);
          };

          ctx.fillText = function(t, x, y, maxWidth){
            drawText(t, +x, +y, arguments.length > 3 ? +maxWidth : 0, ctx.fillStyle);
          };
          // strokeText renders FILLED in the stroke colour. An outline-only glyph needs the outline
          // path rather than the coverage bitmap, which the raster does not hand back; filling is the
          // bounded approximation, and it is much closer to right than drawing nothing (the idiom is
          // stroke-behind-fill for text over imagery, where absence is a hole).
          ctx.strokeText = function(t, x, y, maxWidth){
            drawText(t, +x, +y, arguments.length > 3 ? +maxWidth : 0, ctx.strokeStyle);
          };
          ctx.measureText = function(t){
            var f = parseFont(ctx.font);
            var mt = measureRaw(t, f);
            var w = mt[0], asc = mt[1], desc = mt[2];
            var rtl = ctx.direction === 'rtl';
            var dx = alignDx(w, rtl), dy = baselineDy(asc, desc);
            // The `actualBoundingBox*` values are reported relative to the alignment point, which is
            // what a page uses them for (hit-testing a label it just drew, sizing a background pill).
            return { width: w,
                     actualBoundingBoxLeft: -dx, actualBoundingBoxRight: w + dx,
                     actualBoundingBoxAscent: asc + dy, actualBoundingBoxDescent: desc - dy,
                     fontBoundingBoxAscent: asc, fontBoundingBoxDescent: desc,
                     emHeightAscent: asc, emHeightDescent: desc,
                     alphabeticBaseline: 0, hangingBaseline: asc, ideographicBaseline: -desc };
          };

          // ── Pixels. Real ones.
          //
          // ⚠⚠⚠ **BAR 0: `w = Math.max(1, w|0)` HANDED 85 GB TO A `vec![0u8; …]` AND KILLED THE
          //    PROCESS.** `getImageData(10, 0xffffffff, 2147483647, 10)` is a real WPT test
          //    (`2d.imageData.get.large.crash.html`) and it was reachable from any page for as long
          //    as this API has existed — invisible only because `html/canvas` was outside the
          //    primary metric until t1388. A crash loses every tab, so it outranks everything.
          //
          //    The four arguments are WebIDL `[EnforceRange] long`, and the whole error surface is
          //    Chrome-measured (`--headless=new`):
          //
          //      getImageData(10, 0xffffffff, 2147483647, 10)  TypeError   outside the long range
          //      getImageData(0, 0, 1e10, 1) / NaN / Infinity  TypeError
          //      getImageData(0, 0, 2147483647, 10)            RangeError  out of memory
          //      getImageData(0, 0, 23000, 23000)              OK          2.116e9 bytes
          //      getImageData(0, 0, 32768, 32768)              RangeError  4.295e9 bytes
          //      getImageData(0, 0, 0, 10)                     DOMException  "source width is 0"
          //      getImageData(0, 0, -5, 10)                    OK  w=5 h=10   the rect NORMALISES
          //      getImageData(5, 5, -5, -5)                    OK  w=5 h=5
          //
          //    ⭐ **The negative row is the one that stops this being a clamp.** `Math.max(1, …)`
          //    turned `-5` into `1`; the spec normalises the rectangle, so `-5` is a FIVE-pixel-wide
          //    read starting five pixels to the LEFT. A clamp silently returns the wrong pixels
          //    where a normalisation returns the right ones.
          //
          //    ⭐ **The zero row is a DOMException, not a TypeError and not an empty ImageData.**
          //    Three different failure kinds in one function, and a caller that branches on the
          //    exception type — which is what a feature-detecting library does — sees all three.
          var __cvLong = function(v, what){
            // WebIDL `[EnforceRange] long`: non-finite or outside int32 is a TypeError, and the
            // value is truncated toward zero rather than wrapped. `v|0` WRAPS, which is what made
            // 0xffffffff read as -1 instead of throwing.
            v = Number(v);
            if (!isFinite(v)) {
              throw new TypeError("Failed to execute 'getImageData': " + what +
                                  " is not a finite number");
            }
            v = v < 0 ? Math.ceil(v) : Math.floor(v);
            if (v < -2147483648 || v > 2147483647) {
              throw new TypeError("Failed to execute 'getImageData': " + what +
                                  " is outside the 'long' value range");
            }
            return v;
          };
          // The ImageData allocation ceiling, Chrome-measured: `w * h * 4` must fit in an int32
          // count of bytes. 23000x23000 (2.116e9) is allowed; 32768x32768 (4.295e9) is not.
          var __cvFitsImageData = function(w, h){ return w * h * 4 <= 2147483647; };
          ctx.getImageData = function(x, y, w, h){
            x = __cvLong(x, 'x'); y = __cvLong(y, 'y');
            w = __cvLong(w, 'sw'); h = __cvLong(h, 'sh');
            if (w === 0) { throw new DOMException('The source width is 0.', 'IndexSizeError'); }
            if (h === 0) { throw new DOMException('The source height is 0.', 'IndexSizeError'); }
            // Normalise, do not clamp: a negative extent moves the origin and flips the rectangle.
            if (w < 0) { x += w; w = -w; }
            if (h < 0) { y += h; h = -h; }
            if (!__cvFitsImageData(w, h)) {
              throw new RangeError("Failed to execute 'getImageData': " +
                                   'Out of memory at ImageData creation');
            }
            var raw = el.__cvGetImageData(x, y, w, h);
            if (raw === null) {
              // The host refused the allocation. It applies the SAME ceiling as the guard above, so
              // reaching this means the two disagreed — and the honest answer is the host's.
              throw new RangeError("Failed to execute 'getImageData': " +
                                   'Out of memory at ImageData creation');
            }
            return new globalThis.ImageData(new Uint8ClampedArray(raw || []), w, h);
          };
          ctx.createImageData = function(w, h){
            // createImageData(w, h) — or createImageData(existingImageData), copying its dimensions.
            if (w && typeof w === 'object') { h = w.height; w = w.width; }
            w = __cvLong(w, 'sw'); h = __cvLong(h, 'sh');
            if (w === 0) { throw new DOMException('The source width is 0.', 'IndexSizeError'); }
            if (h === 0) { throw new DOMException('The source height is 0.', 'IndexSizeError'); }
            if (w < 0) { w = -w; }
            if (h < 0) { h = -h; }
            if (!__cvFitsImageData(w, h)) {
              throw new RangeError("Failed to execute 'createImageData': " +
                                   'Out of memory at ImageData creation');
            }
            return new globalThis.ImageData(w, h);
          };
          // putImageData — a raw pixel REPLACE (no transform, globalAlpha or compositing, per spec).
          // Two overloads: (img, dx, dy) writes the whole ImageData; the 7-arg form writes only the
          // (dirtyX, dirtyY, dirtyW, dirtyH) sub-rectangle of the source. `__cvPutImageData` reads a
          // plain Array (not a typed array), so the source bytes are copied out with slice/loop.
          ctx.putImageData = function(img, dx, dy, dirtyX, dirtyY, dirtyW, dirtyH){
            if (!img || !img.data) return;
            dx = dx|0; dy = dy|0;
            var iw = img.width|0, ih = img.height|0, src = img.data;
            if (arguments.length >= 7) {
              dirtyX = dirtyX|0; dirtyY = dirtyY|0; dirtyW = dirtyW|0; dirtyH = dirtyH|0;
              if (dirtyW < 0) { dirtyX += dirtyW; dirtyW = -dirtyW; }
              if (dirtyH < 0) { dirtyY += dirtyH; dirtyH = -dirtyH; }
              if (dirtyX < 0) { dirtyW += dirtyX; dirtyX = 0; }
              if (dirtyY < 0) { dirtyH += dirtyY; dirtyY = 0; }
              if (dirtyX + dirtyW > iw) dirtyW = iw - dirtyX;
              if (dirtyY + dirtyH > ih) dirtyH = ih - dirtyY;
              if (dirtyW <= 0 || dirtyH <= 0) return;
              var sub = new Array(dirtyW * dirtyH * 4);
              for (var ry = 0; ry < dirtyH; ry++) {
                for (var rx = 0; rx < dirtyW; rx++) {
                  var so = ((dirtyY + ry) * iw + (dirtyX + rx)) * 4;
                  var to = (ry * dirtyW + rx) * 4;
                  sub[to] = src[so]; sub[to+1] = src[so+1]; sub[to+2] = src[so+2]; sub[to+3] = src[so+3];
                }
              }
              el.__cvPutImageData(dx + dirtyX, dy + dirtyY, dirtyW, dirtyH, sub);
            } else {
              el.__cvPutImageData(dx, dy, iw, ih, Array.prototype.slice.call(src));
            }
          };

          // ── drawImage. Three overloads, normalised HERE to one nine-argument shape so the FFI has a
          // single signature — argument COUNT is the only thing that distinguishes them, and that is
          // knowable only on this side of the boundary.
          //   (img, dx, dy)                          — intrinsic size
          //   (img, dx, dy, dw, dh)                  — scaled
          //   (img, sx, sy, sw, sh, dx, dy, dw, dh)  — cropped and scaled
          ctx.drawImage = function(src, a, b, c, d, e, f, g, h){
            if (!src) return;
            // A source is identified by NODE, not by its pixels: an image is megabytes and a sprite
            // blitted every animation frame would otherwise copy it 60 times a second.
            var id = src.__nodeId;
            if (id == null) return;   // OffscreenCanvas / <video>: no pixels of ours yet
            var sz = el.__cvSourceSize(id);
            // Not decoded yet. Per spec drawing an unloaded image is a silent no-op, and a chart that
            // draws on every frame will simply land it once the bytes arrive.
            if (!sz) return;
            // A `createImageBitmap` result carries a crop rect into the underlying node's pixels; its
            // intrinsic size is the crop, and any explicit source rect is relative to that crop.
            var iw = sz[0], ih = sz[1], cropX = 0, cropY = 0;
            if (src.__crop) { cropX = src.__crop[0]; cropY = src.__crop[1]; iw = src.__crop[2]; ih = src.__crop[3]; }
            var n = arguments.length;
            var sx, sy, sw, sh, dx, dy, dw, dh;
            if (n >= 9)      { sx=+a; sy=+b; sw=+c; sh=+d; dx=+e; dy=+f; dw=+g; dh=+h; }
            else if (n >= 5) { sx=0; sy=0; sw=iw; sh=ih; dx=+a; dy=+b; dw=+c; dh=+d; }
            else             { sx=0; sy=0; sw=iw; sh=ih; dx=+a; dy=+b; dw=iw; dh=ih; }
            sx += cropX; sy += cropY;   // shift the source rect into the crop's origin
            // `M`, the closure's live transform — NOT `ctx.M`, which does not exist. Reading the
            // wrong one hands the native `undefined`, the matrix decodes as identity, and every
            // transformed draw silently lands at the untransformed origin.
            el.__cvDrawImage(id, sx, sy, sw, sh, dx, dy, dw, dh,
                             ctx.globalAlpha == null ? 1 : ctx.globalAlpha, M);
          };

          // ── Gradients. A gradient carries its geometry and `[offset, r, g, b, a]` stops, and
          // `ctx.fill`/`fillRect`/`stroke` rasterize them through a real tiny-skia shader
          // (`__cvPathGradient`). `kind` 0 = linear `(x0,y0)→(x1,y1)`; 1 = radial focal `(x0,y0,r0)` →
          // outer circle `(x1,y1,r1)`; 2 = conic/sweep, centre `(x0,y0)`, start angle in the `r0` slot.
          function makeGrad(kind, x0, y0, r0, x1, y1, r1) {
            var g = { __grad: true, __kind: kind,
                      __geo: [+x0||0, +y0||0, +r0||0, +x1||0, +y1||0, +r1||0], __stops: [] };
            g.addColorStop = function(off, c){
              var col = color(c);
              g.__stops.push([+off||0, col[0], col[1], col[2], (col.length > 3 ? col[3] : 1)]);
            };
            return g;
          }
          ctx.createLinearGradient = function(x0, y0, x1, y1){ return makeGrad(0, x0, y0, 0, x1, y1, 0); };
          ctx.createRadialGradient = function(x0, y0, r0, x1, y1, r1){ return makeGrad(1, x0, y0, r0, x1, y1, r1); };
          // Conic (sweep): kind 2, centre (x,y), r0 slot carries the start angle (radians).
          ctx.createConicGradient = function(startAngle, x, y){ return makeGrad(2, x, y, +startAngle||0, x, y, 0); };
          // A pattern tiles a source image (an `<img>` or `<canvas>` — anything with published pixels)
          // across the filled shape. It is identified by NODE, the same handle `drawImage` uses, so no
          // pixels cross here. `null` when the source is not a usable image yet (spec behaviour).
          ctx.createPattern = function(image, repetition){
            if (!image || image.__nodeId == null) { return null; }
            var rep = ({ 'repeat': 0, '': 0, 'repeat-x': 1, 'repeat-y': 2, 'no-repeat': 3 })[
                       repetition == null ? 'repeat' : String(repetition)];
            if (rep == null) { rep = 0; }
            return { __pattern: true, __nodeId: image.__nodeId, __rep: rep };
          };
          ctx.setLineDash = function(){};
          ctx.getLineDash = function(){ return []; };

          Object.defineProperty(el, '__ctx', { value: ctx, enumerable: false });
          return ctx;
        };

        el.toDataURL = function(){ return el.__cvToDataURL(); };
        // `toBlob` is the export half of the canvas: chart-download buttons, image editors' "save",
        // and every "upload this canvas" flow do `canvas.toBlob(b => fd.append('file', b))`. The old
        // stub handed back `null`, which is what a real browser gives a *tainted* canvas — so a page
        // testing for that took the cross-origin-taint branch and silently refused to export a canvas
        // it had every right to. The bytes already exist: `__cvToDataURL` rasterises what was drawn to
        // a real `data:image/png;base64,…`. Decode that ONE representation into a Blob rather than mint
        // a second raster path that could disagree with `toDataURL`.
        el.toBlob = function(cb, type){
            if (typeof cb !== 'function') { return; }
            var out = null;
            try {
                var url = el.__cvToDataURL();               // data:image/png;base64,....
                var comma = url.indexOf(',');
                if (comma >= 0 && url.slice(0, 5) === 'data:') {
                    var meta = url.slice(5, comma);          // e.g. "image/png;base64"
                    // We only ever encode PNG (that is what `toDataURL` produces). Report the type we
                    // ACTUALLY made, not the `type` argument — a Blob labelled image/jpeg whose bytes
                    // are a PNG is the exact lie this project refuses. `type` is accepted and ignored.
                    var mt = (meta.split(';')[0]) || 'image/png';
                    var bin = (typeof globalThis.atob === 'function') ? globalThis.atob(url.slice(comma + 1)) : '';
                    out = new globalThis.Blob([bin], { type: mt });
                }
            } catch (e) { out = null; }
            // Asynchronous by spec — the callback must land on a later turn, never inline, or a page
            // that reads a variable the callback sets finds it still undefined.
            var run = function(){ cb(out); };
            if (typeof globalThis.queueMicrotask === 'function') { globalThis.queueMicrotask(run); }
            else { setTimeout(run, 0); }
        };
        return el;
      };

      // (No `localStorage` shim here. A REAL one already exists — `manuk_net::webstorage`, persisted
      // and per-origin, behind the `__storage` native seam in `dom_bindings`. I nearly wrote a worse
      // duplicate on the strength of a capability probe that reported `localStorage=THROW`.
      //
      // It threw because **the probe was a `file://` URL** — an opaque origin, which gets no storage in
      // *every* browser, and correctly returns a QuotaExceededError. The bug was in the measurement.
      //
      // Which is the whole lesson of this project stated one more time: **the instrument is part of the
      // experiment.** A capability audit run from the wrong origin reports the browser as broken, and I
      // would have "fixed" a 27%-of-the-web outage that did not exist, and reported the win.)

      // (No `FormData` / `URLSearchParams` here. **Real ones already exist**, in the `dom_bindings`
      // prelude, and they harvest a form's successful controls exactly as they should.
      //
      // I wrote duplicates anyway, behind a `typeof === 'undefined'` guard, so they were dead the moment
      // they compiled — and I only noticed because the behaviour did not change when I "fixed" them.
      // This is the SECOND time in two ticks: `localStorage` was the first. Both times the cause was the
      // same, and it was not carelessness about the code — it was **trusting a capability probe that did
      // not test the capability.**
      //
      // The probe is the authority. If it does not test something, its status is UNKNOWN, and "unknown"
      // must not be silently read as "missing". `docs/loop/capability-probe.html` now tests these.)

      // ── **A MISSING CONSTRUCTOR IS A THROWN EXCEPTION, and its blast radius is whatever was
      //    rendering at the time.**
      //
      // This is the single most expensive shape of gap in this project, and it keeps recurring:
      // `canvas.getContext` was used by 3% of sites and BROKE 100% of them. `WebSocket` was missing and
      // took an entire news front page with it — 2,591 server-rendered elements down to 141, because a
      // live-blog client constructed one at boot, React's render threw, and the error boundary showed a
      // skeleton where the article had been.
      //
      // So: **construct successfully, and answer honestly.** A blank canvas, an unopened socket, an
      // empty Blob are all survivable — every library on the web is written to survive them, because
      // real browsers produce them behind captive portals, in private windows, and with permissions
      // denied. A `ReferenceError` is survivable by nothing.
      //
      // Each of these is what a page gets when it *asks*; none of them pretends to work.
      if (typeof globalThis.Blob === 'undefined') {
        globalThis.Blob = function Blob(parts, opts) {
          parts = parts || [];
          var text = '';
          for (var i = 0; i < parts.length; i++) {
            var p = parts[i];
            // A BINARY part (ArrayBuffer / typed-array view / DataView) is its raw BYTES, not a string.
            // `String(new Uint8Array([1,2,3]))` is `"1,2,3"` (5 chars) — so a Blob built from decoded
            // image/audio bytes, a file upload, or `canvas.toBlob` silently held the wrong data and the
            // wrong `size`. Represent bytes as a binary string (one char per byte, 0-255): `arrayBuffer`,
            // `size`, `slice`, `stream` and `readAs*` all already read `__blobText` that way, and STRING
            // parts keep their exact prior char-per-char behaviour (no change to text-blob consumers).
            if (p && p.__blobText !== undefined) { text += p.__blobText; }        // nested Blob/File
            else if (p instanceof ArrayBuffer) {
              var ua = new Uint8Array(p);
              for (var j = 0; j < ua.length; j++) { text += String.fromCharCode(ua[j]); }
            } else if (ArrayBuffer.isView(p) && p.buffer instanceof ArrayBuffer) {
              var uv = new Uint8Array(p.buffer, p.byteOffset, p.byteLength);
              for (var k = 0; k < uv.length; k++) { text += String.fromCharCode(uv[k]); }
            } else { text += String(p); }
          }
          this.__blobText = text;
          this.size = text.length;
          this.type = (opts && opts.type) || '';
        };
        globalThis.Blob.prototype.slice = function (a, b, t) {
          return new globalThis.Blob([String(this.__blobText).slice(a, b)], { type: t || this.type });
        };
        globalThis.Blob.prototype.text = function () { return Promise.resolve(this.__blobText); };
        globalThis.Blob.prototype.arrayBuffer = function () {
          var s = this.__blobText, buf = new ArrayBuffer(s.length), v = new Uint8Array(buf);
          for (var i = 0; i < s.length; i++) { v[i] = s.charCodeAt(i) & 0xff; }
          return Promise.resolve(buf);
        };
        // `blob.stream()` — a real ReadableStream of the blob's BYTES (a `Uint8Array` chunk), not the
        // `null` it used to return. This is what lets `blob.stream().pipeThrough(new TextDecoderStream())`
        // read a File/Blob incrementally, and it composes with the streams made real in ticks 298/299.
        globalThis.Blob.prototype.stream = function () {
          var s = String(this.__blobText);
          return new globalThis.ReadableStream({
            start: function (c) {
              var buf = new Uint8Array(s.length);
              for (var i = 0; i < s.length; i++) { buf[i] = s.charCodeAt(i) & 0xff; }
              c.enqueue(buf);
              c.close();
            }
          });
        };
      }
      if (typeof globalThis.File === 'undefined') {
        globalThis.File = function File(parts, name, opts) {
          globalThis.Blob.call(this, parts, opts);
          this.name = String(name || '');
          this.lastModified = 0;
        };
        globalThis.File.prototype = Object.create(globalThis.Blob.prototype);
        globalThis.File.prototype.constructor = globalThis.File;
      }
      if (typeof globalThis.FileReader === 'undefined') {
        globalThis.FileReader = function FileReader() {
          this.result = null; this.error = null; this.readyState = 0;
          this.onload = null; this.onloadend = null; this.onerror = null;
          this.__ls = {};
        };
        var FRp = globalThis.FileReader.prototype;
        FRp.addEventListener = function (t, fn) { (this.__ls[t] = this.__ls[t] || []).push(fn); };
        FRp.removeEventListener = function (t, fn) {
          var a = this.__ls[t]; if (a) { var i = a.indexOf(fn); if (i >= 0) { a.splice(i, 1); } }
        };
        FRp.__done = function (result) {
          var self = this;
          self.result = result; self.readyState = 2;
          setTimeout(function () {
            var ev = { type: 'load', target: self };
            if (typeof self.onload === 'function') { try { self.onload(ev); } catch (e) {} }
            (self.__ls['load'] || []).forEach(function (f) { try { f.call(self, ev); } catch (e) {} });
            var e2 = { type: 'loadend', target: self };
            if (typeof self.onloadend === 'function') { try { self.onloadend(e2); } catch (e) {} }
            (self.__ls['loadend'] || []).forEach(function (f) { try { f.call(self, e2); } catch (e) {} });
          }, 0);
        };
        FRp.readAsText = function (b) { this.__done(b && b.__blobText !== undefined ? b.__blobText : ''); };
        FRp.readAsDataURL = function (b) {
          var t = (b && b.__blobText) || '';
          this.__done('data:' + ((b && b.type) || 'application/octet-stream') + ';base64,' + btoa(t));
        };
        FRp.readAsArrayBuffer = function (b) {
          // Was a `new ArrayBuffer(0)` stub — every reader of a File/Blob's bytes (an upload preview,
          // a WASM/image decoder fed from a drop, `FileReader` polyfills) got an EMPTY buffer. Read the
          // blob's binary string into a real byte buffer, matching `Blob.prototype.arrayBuffer`.
          var s = (b && b.__blobText !== undefined) ? String(b.__blobText) : '';
          var buf = new ArrayBuffer(s.length), v = new Uint8Array(buf);
          for (var i = 0; i < s.length; i++) { v[i] = s.charCodeAt(i) & 0xff; }
          this.__done(buf);
        };
        FRp.abort = function () { this.readyState = 2; };
      }

      // `new ImageData(w, h)` / `new ImageData(Uint8ClampedArray, w [, h])` — the pixel buffer every
      // image-processing library, filter, histogram and WebGL software fallback constructs to hand to
      // `putImageData`. Absent, `new ImageData(...)` threw "not defined" and the whole pixel pipeline
      // died on the first line. The data is always straight-alpha RGBA, `w*h*4` bytes; the array
      // overload lets a library build pixels itself and wrap them without a canvas.
      if (typeof globalThis.ImageData === 'undefined') {
        globalThis.ImageData = function ImageData(a, b, c) {
          var data, w, h;
          if (a instanceof Uint8ClampedArray) {
            data = a; w = b | 0;
            if (w <= 0) { throw new RangeError('ImageData: width must be positive'); }
            if (data.length === 0 || data.length % 4 !== 0) { throw new RangeError('ImageData: data length must be a positive multiple of 4'); }
            var px = data.length / 4;
            if (px % w !== 0) { throw new RangeError('ImageData: data length is not a multiple of (width * 4)'); }
            h = (c !== undefined) ? (c | 0) : (px / w);
            if (h <= 0 || px !== w * h) { throw new RangeError('ImageData: dimensions do not match data length'); }
          } else {
            w = a | 0; h = b | 0;
            if (w <= 0 || h <= 0) { throw new RangeError('ImageData: dimensions must be positive'); }
            data = new Uint8ClampedArray(w * h * 4);
          }
          this.width = w; this.height = h; this.colorSpace = 'srgb'; this.data = data;
        };
      }

      // `new Image()` / `new Audio()` / `new Option()` — these are ELEMENT factories, and a page that
      // preloads with `new Image().src = …` is doing the single most common thing in web performance.
      if (typeof globalThis.Image === 'undefined') {
        globalThis.Image = function Image(w, h) {
          var el = document.createElement('img');
          if (w !== undefined) { el.setAttribute('width', String(w)); }
          if (h !== undefined) { el.setAttribute('height', String(h)); }
          return el;
        };
      }
      if (typeof globalThis.Audio === 'undefined') {
        globalThis.Audio = function Audio(src) {
          var el = document.createElement('audio');
          if (src !== undefined) { el.setAttribute('src', String(src)); }
          return el;   // gets the honest HTMLMediaElement surface — see __manukMedia
        };
      }
      if (typeof globalThis.Option === 'undefined') {
        globalThis.Option = function Option(text, value, defaultSelected) {
          var el = document.createElement('option');
          if (text !== undefined) { el.textContent = String(text); }
          if (value !== undefined) { el.setAttribute('value', String(value)); }
          // The 3rd argument is `defaultSelected` — it reflects the `selected` content attribute (which is
          // what `.selected` reads for an option that has not yet been dirtied in a rendered select). The
          // 4th `selected` (selectedness) argument agrees with it in every non-pathological call, so the
          // attribute captures both: `new Option('t','v',true)` comes back selected, as it must.
          if (defaultSelected) { el.setAttribute('selected', ''); }
          return el;
        };
      }

      // `DOMParser` / `XMLSerializer` — parsing an HTML string into nodes is what every sanitiser,
      // every markdown renderer and every template engine does.
      if (typeof globalThis.DOMParser === 'undefined') {
        globalThis.DOMParser = function DOMParser() {};
        globalThis.DOMParser.prototype.parseFromString = function (str, type) {
          // **A REAL second document, not an object literal wearing `nodeType: 9` (tick 643).**
          //
          // This used to return a hand-built duck: `{ documentElement, body, head, querySelector,
          // …, nodeType: 9 }` around a detached `<html>` element. It answered the handful of
          // questions someone had needed at the time, and it was not a node — which broke
          // everything that treats the result as one:
          //
          //   * `parsed.ownerDocument !== doc`, because the tree's real root was the `<html>`
          //     ELEMENT and the returned object was not in the arena at all;
          //   * `doc.createNodeIterator` and the rest of the Document surface were simply absent.
          //
          // **DOMPurify is the measured casualty.** Its walk is
          // `createNodeIterator.call(root.ownerDocument || root, root, …)`, so with a fake document
          // it iterated a tree the root was not in, found no nodes, and returned **the empty
          // string** for any input containing a tag: `sanitize('<b>hi</b>')` → `''`. Every site
          // that renders user-supplied HTML — comments, CMS bodies, rendered markdown — showed
          // nothing, silently.
          //
          // `createHTMLDocument` already builds the real thing (doctype + html + head + body, a
          // reflector carrying `Document.prototype`, and its identity seeded into the node cache so
          // `el.ownerDocument === doc` holds). Two ways to make a document, one real and one
          // pretend, is the one-rule-two-implementations defect; this deletes the pretend one.
          var s = String(str == null ? '' : str);
          // **The MIME type is an INSTRUCTION, not a label.** Every type below is parsed by the XML
          // tree builder (case-sensitive, real namespaces, `parsererror` on malformed input); only
          // `text/html` goes through the HTML path. Before this, all five were HTML-parsed — which
          // lowercases `<clipPath>`/`<linearGradient>`, puts everything in the XHTML namespace, and
          // silently recovers from errors XML says are fatal.
          var t = String(type == null ? '' : type).toLowerCase().split(';')[0].trim();
          if (t === 'text/xml' || t === 'application/xml' ||
              t === 'application/xhtml+xml' || t === 'image/svg+xml') {
            return document.__parseXML(s, t);
          }
          var doc = document.implementation.createHTMLDocument('');
          // A full-document string is set on the documentElement so `<head>` content lands in the
          // head; anything else is a fragment and belongs in the body, which is where an innerHTML
          // parse would put it anyway.
          if (/^\s*(<!doctype|<html)/i.test(s)) {
            doc.documentElement.innerHTML = s.replace(/^\s*<!doctype[^>]*>/i, '');
          } else {
            doc.body.innerHTML = s;
          }
          // (No `doc.contentType = …` here any more. That assignment was a silent no-op — the
          // getter is native and has no setter, so the `catch` swallowed the failure and the
          // document went on reporting `text/html` whatever it was handed. The only type that
          // still reaches this line IS `text/html`, which is now the honest default.)
          return doc;
        };
      }
      if (typeof globalThis.XMLSerializer === 'undefined') {
        globalThis.XMLSerializer = function XMLSerializer() {};
        globalThis.XMLSerializer.prototype.serializeToString = function (node) {
          return (node && (node.outerHTML || node.innerHTML)) || '';
        };
      }

      // `DOMRect` — constructed by every layout/measurement library.
      if (typeof globalThis.DOMRect === 'undefined') {
        globalThis.DOMRect = function DOMRect(x, y, w, h) {
          this.x = x || 0; this.y = y || 0; this.width = w || 0; this.height = h || 0;
          this.left = this.x; this.top = this.y;
          this.right = this.x + this.width; this.bottom = this.y + this.height;
        };
        globalThis.DOMRect.fromRect = function (r) {
          r = r || {}; return new globalThis.DOMRect(r.x, r.y, r.width, r.height);
        };
        globalThis.DOMRectReadOnly = globalThis.DOMRect;
      }

      // **`PerformanceObserver`** — every RUM/analytics bundle constructs one on its first line. It
      // observes nothing here, and it says so by never delivering an entry — which is exactly what it
      // does in a browser where the entry types are unsupported.
      if (typeof globalThis.PerformanceObserver === 'undefined') {
        globalThis.PerformanceObserver = function PerformanceObserver(cb) { this.__cb = cb; };
        globalThis.PerformanceObserver.prototype.observe = function () {};
        globalThis.PerformanceObserver.prototype.disconnect = function () {};
        globalThis.PerformanceObserver.prototype.takeRecords = function () { return []; };
        globalThis.PerformanceObserver.supportedEntryTypes = [];
      }

      // **`EventSource` (SSE) — it CONNECTS now (tick 205).** It used to construct and then report
      // that it could not connect, which was honest but left every live-updates page dead: score
      // tickers, deploy/CI log tails, notification streams, dashboard metrics, and the many AI chats
      // that use SSE rather than fetch-streaming.
      //
      // **Built ON TOP of our own `fetch`, which is the whole reason this is small.** Ticks 196-198
      // made `response.body` a real ReadableStream fed incrementally off the wire, and SSE is
      // precisely "a text stream cut into frames on blank lines". So this needs NO new Rust
      // plumbing at all — it is the same code path a polyfill would take, except our fetch is real.
      if (typeof globalThis.EventSource === 'undefined') {
        globalThis.EventSource = function EventSource(url, init) {
          this.url = String(url || ''); this.readyState = 0;
          this.withCredentials = !!(init && init.withCredentials);
          this.onopen = null; this.onmessage = null; this.onerror = null;
          this.__ls = {};
          this.__closed = false;
          this.__lastId = '';
          var self = this;

          var fire = function (type, ev) {
            var on = self['on' + type];
            if (typeof on === 'function') { try { on.call(self, ev); } catch (e) {} }
            var a = (self.__ls[type] || []).slice();
            for (var i = 0; i < a.length; i++) { try { a[i].call(self, ev); } catch (e) {} }
          };
          self.__fire = fire;

          // One SSE frame: blank-line separated, `field: value` lines. `data` accumulates across
          // lines (joined with \n — a multi-line payload is one message, not several).
          var dispatchFrame = function (raw) {
            var type = 'message', data = [], id = null;
            raw.split('\n').forEach(function (line) {
              if (!line || line.charAt(0) === ':') { return; }   // blank or comment (the keepalive)
              var i = line.indexOf(':');
              var field = i < 0 ? line : line.slice(0, i);
              var value = i < 0 ? '' : line.slice(i + 1);
              if (value.charAt(0) === ' ') { value = value.slice(1); }  // ONE leading space, per spec
              if (field === 'data') { data.push(value); }
              else if (field === 'event') { type = value; }
              else if (field === 'id') { id = value; }
              else if (field === 'retry') {
                // The SERVER sets the reconnect delay. Honouring it is not optional politeness:
                // it is how a server sheds load after an incident instead of being hammered by
                // every reconnecting client at its own fixed interval.
                var ms = parseInt(value, 10);
                if (!isNaN(ms) && ms >= 0) { self.__retry = ms; }
              }
            });
            if (id !== null) { self.__lastId = id; }
            if (!data.length) { return; }   // a frame with no data dispatches nothing
            fire(type, {
              type: type, target: self, data: data.join('\n'),
              lastEventId: self.__lastId, origin: self.url
            });
          };

          // **Reconnection is the defining feature of SSE, not a nicety.** The contract a page is
          // written against is "this stream stays alive": servers close idle connections, proxies
          // time out, laptops sleep. Without this, one blip ends the live updates permanently and
          // the page has no way to know it should care.
          self.__retry = 3000;                       // spec default, overridden by `retry:`
          var reconnect = function () {
            if (self.__closed) { return; }
            self.readyState = 0;                     // CONNECTING
            fire('error', { type: 'error', target: self });
            // A MACROtask, so a stream that fails instantly cannot spin the microtask queue
            // without yielding — the same reason the old honest-failure stub used setTimeout.
            setTimeout(function () { if (!self.__closed) { connect(); } }, self.__retry);
          };

          var connect = function () {
          var headers = { 'Accept': 'text/event-stream' };
          // `Last-Event-ID` is what makes a reconnect RESUME rather than restart: the server
          // replays what was missed instead of the page silently losing every event during the gap.
          if (self.__lastId) { headers['Last-Event-ID'] = self.__lastId; }
          fetch(self.url, { headers: headers }).then(function (res) {
            if (self.__closed) { return; }
            // A 204 or a client error is the server saying "stop"; anything else transient
            // gets a retry. Reconnecting into a 404 forever would be a self-inflicted DoS.
            if (res.status === 204 || (res.status >= 400 && res.status < 500)) {
              self.readyState = 2; fire('error', { type: 'error', target: self }); return;
            }
            if (!res.ok || !res.body) { reconnect(); return; }
            self.readyState = 1;                                   // OPEN
            fire('open', { type: 'open', target: self });

            var reader = res.body.getReader();
            var dec = new TextDecoder();
            var buf = '';
            var pump = function () {
              return reader.read().then(function (step) {
                if (self.__closed) { return; }
                if (step.done) {
                  // The stream ended — reconnect, resuming from `Last-Event-ID`.
                  buf = '';
                  reconnect();
                  return;
                }
                // `{stream:true}` — a chunk boundary can split a multi-byte character.
                buf += dec.decode(step.value, { stream: true });
                // Frames are separated by a blank line. Normalise CRLF/CR first: a server that
                // sends \r\n would otherwise never appear to terminate a frame.
                buf = buf.replace(/\r\n/g, '\n').replace(/\r/g, '\n');
                var parts = buf.split('\n\n');
                buf = parts.pop();          // the trailing partial frame stays buffered
                parts.forEach(dispatchFrame);
                return pump();
              });
            };
            return pump();
          }).catch(function () {
            if (self.__closed) { return; }
            reconnect();
          });
          };
          connect();
        };
        globalThis.EventSource.prototype.addEventListener = function (t, fn) {
          (this.__ls[t] = this.__ls[t] || []).push(fn);
        };
        globalThis.EventSource.prototype.removeEventListener = function (t, fn) {
          var a = this.__ls[t]; if (!a) { return; }
          var i = a.indexOf(fn); if (i >= 0) { a.splice(i, 1); }
        };
        globalThis.EventSource.prototype.close = function () {
          this.__closed = true; this.readyState = 2;
        };
        globalThis.EventSource.CONNECTING = 0;
        globalThis.EventSource.OPEN = 1;
        globalThis.EventSource.CLOSED = 2;
      }
      if (typeof globalThis.BroadcastChannel === 'undefined') {
        globalThis.BroadcastChannel = function BroadcastChannel(name) {
          this.name = String(name || ''); this.onmessage = null; this.onmessageerror = null;
        };
        globalThis.BroadcastChannel.prototype.postMessage = function () {};
        globalThis.BroadcastChannel.prototype.close = function () {};
        globalThis.BroadcastChannel.prototype.addEventListener = function () {};
        globalThis.BroadcastChannel.prototype.removeEventListener = function () {};
      }

      // **`Worker`** — the worker script actually RUNS, and messages actually round-trip.
      //
      // It used to construct and then immediately fire `error`, which is what a browser does when
      // the worker script 404s. That was honest, and it was also the end of the road for every page
      // that does its real work in a worker: the parse never happens, the search index never
      // builds, the diff never comes back, and the page sits on a spinner forever because its
      // fallback path is usually "show the error" rather than "do it on the main thread".
      //
      // What runs here is a **dedicated worker in its own scope, on this thread**. The script is
      // evaluated inside a `with (scope)` whose scope object has a NULL PROTOTYPE — so no
      // `Object.prototype` name (`constructor`, `toString`, `valueOf`) silently shadows a global —
      // and messages cross in both directions as macrotasks carrying a structured clone. The
      // honest divergence, written down rather than discovered: there is no second thread, so a
      // worker that spins does not keep the UI responsive. What it buys is that the work COMPLETES
      // and the answer ARRIVES, which is the difference between a page that loads and one that
      // does not.
      //
      // The scope shadows the DOM-only globals with `undefined` rather than leaving them to fall
      // through the `with` to the real page globals. That is not tidiness: `typeof document ===
      // 'undefined'` is the single most common way a shared module decides whether it is running in
      // a worker, and a worker that can see `document` takes the main-thread branch and then
      // touches a DOM that must not exist there. Everything NOT on that list falls through on
      // purpose — `fetch`, `Promise`, `TextDecoder`, `crypto`, even a nested `Worker` — so the
      // scope stays a deny-list of what a worker must not have, not an ever-stale allow-list of
      // what it may.
      if (typeof globalThis.Worker === 'undefined' || globalThis.Worker.__manukErrorStub) {
        (function () {
          var G = globalThis;

          // A worker script's source, when we can get it without touching the network. Blob URLs
          // are how every bundler ships a worker (`new Worker(URL.createObjectURL(new Blob([src])))`)
          // and `data:` is how small inline ones travel; both resolve synchronously, so the worker
          // starts in the same turn it was constructed.
          function sourceOf(url) {
            var u = String(url);
            if (u.indexOf('blob:') === 0 && typeof G.__mseLookup === 'function') {
              var o = G.__mseLookup(u);
              if (o && typeof o.__blobText === 'string') { return o.__blobText; }
              if (o && typeof o.__blobText !== 'undefined') { return String(o.__blobText); }
            }
            if (u.indexOf('data:') === 0) {
              var c = u.indexOf(',');
              if (c >= 0) {
                var head = u.slice(0, c), body = u.slice(c + 1);
                if (/;base64/i.test(head)) { return typeof G.atob === 'function' ? G.atob(body) : null; }
                try { return decodeURIComponent(body); } catch (e) { return body; }
              }
            }
            return null;
          }

          function clone(v) {
            if (typeof G.structuredClone === 'function') {
              try { return G.structuredClone(v); } catch (e) { /* fall through */ }
            }
            try { return JSON.parse(JSON.stringify(v)); } catch (e) { return v; }
          }

          function messageEvent(data) {
            return { type: 'message', data: data, origin: '', lastEventId: '', source: null, ports: [] };
          }

          // Fire a DOM-ish event at an object carrying `on<type>` plus an `__ls` listener map.
          // A listener that throws must not stop the ones after it, exactly as in a real dispatch.
          function fire(target, type, ev) {
            ev.target = ev.currentTarget = target;
            var on = target['on' + type];
            if (typeof on === 'function') { try { on.call(target, ev); } catch (e) { reportError(target, e); } }
            var ls = (target.__ls && target.__ls[type]) || [];
            for (var i = 0; i < ls.length; i++) {
              try { ls[i].call(target, ev); } catch (e) { reportError(target, e); }
            }
          }

          // An uncaught error inside the worker surfaces on the WORKER OBJECT as `error`, because
          // that is the only place the page can see it. Swallowing it is how a page waits forever.
          function reportError(target, e) {
            var w = target.__worker || target;
            if (!w || !w.__isWorker) { return; }
            setTimeout(function () {
              fire(w, 'error', {
                type: 'error', message: (e && e.message) ? String(e.message) : String(e),
                filename: w.__url, lineno: 0, colno: 0, error: e
              });
            }, 0);
          }

          function listenerAdd(t, fn) {
            if (typeof fn !== 'function') { return; }
            (this.__ls[t] = this.__ls[t] || []).push(fn);
          }
          function listenerRemove(t, fn) {
            var ls = this.__ls[t]; if (!ls) { return; }
            var i = ls.indexOf(fn); if (i >= 0) { ls.splice(i, 1); }
          }

          // The globals a worker MUST NOT see. Each one is something a library feature-detects on
          // to decide "am I on the main thread"; leaving any of them visible makes the answer wrong.
          var DENIED = [
            'document', 'window', 'parent', 'top', 'opener', 'frames', 'frameElement',
            'localStorage', 'sessionStorage', 'history', 'screen', 'alert', 'confirm', 'prompt',
            'matchMedia', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame',
            'getSelection', 'print', 'scrollTo', 'scrollBy', 'moveTo', 'resizeTo',
            'HTMLElement', 'Element', 'Node', 'Document', 'Image', 'DOMParser', 'CSS'
          ];

          function buildScope(worker, url, name) {
            // Null prototype: a `with` over a plain object resolves `constructor`, `toString` and
            // every other Object.prototype name to the object, shadowing the real globals inside
            // the worker script. That is a bug you would find weeks later inside someone's library.
            var scope = Object.create(null);

            scope.self = scope;
            scope.globalThis = scope;
            scope.name = String(name || '');
            scope.__ls = {};
            scope.__worker = worker;
            scope.onmessage = null;
            scope.onmessageerror = null;
            scope.onerror = null;
            scope.location = {
              href: String(url), origin: (G.location && G.location.origin) || 'null',
              protocol: (G.location && G.location.protocol) || '', host: (G.location && G.location.host) || '',
              hostname: (G.location && G.location.hostname) || '', port: '', pathname: String(url),
              search: '', hash: '', toString: function () { return String(url); }
            };

            for (var i = 0; i < DENIED.length; i++) { scope[DENIED[i]] = undefined; }

            scope.addEventListener = listenerAdd;
            scope.removeEventListener = listenerRemove;
            scope.dispatchEvent = function (ev) { fire(scope, ev && ev.type, ev || {}); return true; };

            // Worker -> page. The clone happens at POST time, not at delivery: mutating the object
            // after posting must not change what the other side receives, which is the whole
            // observable point of structured cloning rather than passing the reference.
            scope.postMessage = function (data) {
              if (worker.__dead) { return; }
              var copy = clone(data);
              setTimeout(function () {
                if (worker.__dead) { return; }
                fire(worker, 'message', messageEvent(copy));
              }, 0);
            };

            scope.close = function () { worker.__dead = true; };

            // `importScripts` is synchronous by spec and we have no synchronous network. Sources
            // that resolve without one (blob:, data:, and anything already pulled in by the
            // pre-scan below) run; anything else throws a NetworkError, which is what a real worker
            // throws when the import fails — not a silent no-op that leaves the symbol undefined.
            scope.importScripts = function () {
              for (var i = 0; i < arguments.length; i++) {
                var u = String(arguments[i]);
                var src = (worker.__imports && worker.__imports[u] != null)
                  ? worker.__imports[u] : sourceOf(u);
                if (src == null) {
                  var err = new Error("importScripts: could not load '" + u + "' synchronously");
                  err.name = 'NetworkError';
                  throw err;
                }
                evaluateIn(scope, src, worker);
              }
            };

            return scope;
          }

          // The one place worker code is evaluated. `with` needs sloppy mode, and a Function body
          // gets it as long as the body itself does not open with a directive — a `"use strict"` at
          // the top of the worker script lands INSIDE the with-block, where it is an expression
          // statement rather than a directive, so a strict worker script does not break the scope.
          function evaluateIn(scope, src, worker) {
            var f = Function('__scope', 'with (__scope) {\n' + src + '\n}');
            f.call(undefined, scope);
          }

          function Worker(url, options) {
            if (!(this instanceof Worker)) { throw new TypeError("Failed to construct 'Worker': please use the 'new' operator"); }
            var worker = this;
            this.__isWorker = true;
            this.__url = String(url == null ? '' : url);
            this.__ls = {};
            this.__dead = false;
            this.__ready = false;
            this.__pending = [];
            this.__imports = Object.create(null);
            this.onmessage = null;
            this.onmessageerror = null;
            this.onerror = null;

            var name = (options && options.name) || '';

            var boot = function (src) {
              if (worker.__dead) { return; }
              var scope = buildScope(worker, worker.__url, name);
              worker.__scope = scope;

              // Pre-scan for `importScripts('...')` with literal URLs and resolve what we can
              // BEFORE the script runs, because by the time the call happens it is too late to go
              // to the network. The common shape — a literal list at the top of the file — works;
              // a computed URL does not, and says so.
              var re = /importScripts\s*\(([^)]*)\)/g, m;
              while ((m = re.exec(src)) !== null) {
                var lits = m[1].match(/'[^']*'|"[^"]*"/g) || [];
                for (var i = 0; i < lits.length; i++) {
                  var u = lits[i].slice(1, -1);
                  var s = sourceOf(u);
                  if (s != null) { worker.__imports[u] = s; }
                }
              }

              try {
                evaluateIn(scope, src, worker);
              } catch (e) {
                worker.__dead = true;
                setTimeout(function () {
                  fire(worker, 'error', {
                    type: 'error', message: (e && e.message) ? String(e.message) : String(e),
                    filename: worker.__url, lineno: 0, colno: 0, error: e
                  });
                }, 0);
                return;
              }

              // Messages posted between `new Worker(...)` and the script finishing evaluation are
              // not lost — a page that posts its job on the very next line is the normal case, not
              // a race the author got wrong.
              worker.__ready = true;
              var q = worker.__pending; worker.__pending = [];
              for (var j = 0; j < q.length; j++) { deliverIn(worker, q[j]); }
            };

            var fail = function (e) {
              worker.__dead = true;
              setTimeout(function () {
                fire(worker, 'error', {
                  type: 'error', message: 'could not load worker script ' + worker.__url,
                  filename: worker.__url, lineno: 0, colno: 0, error: e || null
                });
              }, 0);
            };

            var src = sourceOf(this.__url);
            if (src != null) {
              boot(src);
            } else if (typeof G.fetch === 'function' && this.__url) {
              // A same-origin `new Worker('/w.js')` goes over the network like any subresource.
              G.fetch(this.__url).then(function (r) {
                if (!r || (r.status && r.status >= 400)) { throw new Error('HTTP ' + (r && r.status)); }
                return r.text();
              }).then(boot, fail);
            } else {
              fail(new Error('no loader'));
            }
          }

          function deliverIn(worker, copy) {
            setTimeout(function () {
              if (worker.__dead || !worker.__scope) { return; }
              fire(worker.__scope, 'message', messageEvent(copy));
            }, 0);
          }

          // Page -> worker.
          Worker.prototype.postMessage = function (data) {
            if (this.__dead) { return; }
            var copy = clone(data);
            if (!this.__ready) { this.__pending.push(copy); return; }
            deliverIn(this, copy);
          };
          // `terminate()` is immediate and final: nothing queued in either direction is delivered
          // after it. A terminate that let one more message through would resurrect exactly the
          // work the page just cancelled.
          Worker.prototype.terminate = function () { this.__dead = true; this.__pending.length = 0; };
          Worker.prototype.addEventListener = listenerAdd;
          Worker.prototype.removeEventListener = listenerRemove;
          Worker.prototype.dispatchEvent = function (ev) { fire(this, ev && ev.type, ev || {}); return true; };

          G.Worker = Worker;

          // The internals a Service Worker needs, published on ONE object rather than copied. A
          // service worker is a worker scope plus a lifecycle plus fetch interception; if it grew
          // its own `sourceOf`/`evaluate`/deny-list, the two would drift and the DOM deny-list —
          // the load-bearing half of both — would end up enforced in one place and not the other.
          G.__manukWorkerInternals = {
            source: sourceOf, evaluate: evaluateIn, denied: DENIED, clone: clone,
            fire: fire, listenerAdd: listenerAdd, listenerRemove: listenerRemove
          };

          // `SharedWorker` is NOT this, and must not pretend to be. It is deliberately left as the
          // honest load-failure stub — but one that carries a real `port` object, because a shim
          // that fires `error` and then TypeErrors on `sw.port.postMessage` fails in the wrong
          // place, before the page's own error path ever gets to run.
          if (typeof G.SharedWorker === 'undefined' || G.SharedWorker === Worker) {
            G.SharedWorker = function SharedWorker(url) {
              this.__url = String(url || ''); this.onerror = null; this.__ls = {};
              this.port = {
                onmessage: null, onmessageerror: null, __ls: {},
                postMessage: function () {}, start: function () {}, close: function () {},
                addEventListener: listenerAdd, removeEventListener: listenerRemove
              };
              var sw = this;
              setTimeout(function () {
                fire(sw, 'error', { type: 'error', message: 'SharedWorker is not supported', filename: sw.__url, lineno: 0, colno: 0 });
              }, 0);
            };
            G.SharedWorker.prototype.addEventListener = listenerAdd;
            G.SharedWorker.prototype.removeEventListener = listenerRemove;
          }
        })();
      }

      // **`navigator.serviceWorker`** — registration, the install/activate lifecycle, and `fetch`
      // interception. Tick 279 built the service worker's STORE (the Cache API) and tick 280 built
      // the scope a worker script runs in; this is the third side, and it is the one that makes the
      // other two do anything on their own.
      //
      // What a page loses without it is not "offline mode". It is that `navigator.serviceWorker`
      // being absent takes the *whole* PWA branch off the table — no offline shell, no instant
      // repeat visit, and on a growing number of sites no first render at all, because the page
      // waits on `.ready` before it will paint. That wait is the failure shape: nothing throws.
      //
      // The bounded slice: registration, `install` -> `activate` with `waitUntil` **awaited between
      // them**, `controller`, `ready`, and interception of `fetch()` from the page via
      // `respondWith`. NOT here: navigation interception, update/redundant lifecycle, `clients`,
      // push, background sync, or scope matching beyond a path prefix.
      if (typeof globalThis.navigator === 'object' && globalThis.navigator &&
          typeof globalThis.navigator.serviceWorker === 'undefined' &&
          globalThis.__manukWorkerInternals) {
        (function () {
          var G = globalThis;
          var W = G.__manukWorkerInternals;

          // Captured BEFORE the wrapper is installed. A service worker that calls `fetch` must
          // reach the network, not re-enter its own handler — that is an infinite recursion whose
          // symptom is a hang, and it is the single easiest way to get interception wrong.
          var networkFetch = G.fetch;

          var active = null;      // the scope of the activated worker, or null
          var registration = null;
          var readyResolve = null;
          var readyPromise = new Promise(function (res) { readyResolve = res; });

          function buildSwScope(url, scopePath) {
            var scope = Object.create(null);
            scope.self = scope;
            scope.globalThis = scope;
            scope.__ls = {};
            scope.oninstall = null; scope.onactivate = null; scope.onfetch = null; scope.onmessage = null;
            // The same deny-list the dedicated worker uses, from the same array — a service worker
            // is even more emphatically not on the main thread than a dedicated one is.
            for (var i = 0; i < W.denied.length; i++) { scope[W.denied[i]] = undefined; }
            scope.addEventListener = W.listenerAdd;
            scope.removeEventListener = W.listenerRemove;
            scope.dispatchEvent = function (ev) { W.fire(scope, ev && ev.type, ev || {}); return true; };
            scope.location = { href: String(url), toString: function () { return String(url); } };
            scope.fetch = networkFetch;   // see above: NOT the wrapper
            scope.skipWaiting = function () { return Promise.resolve(); };
            scope.clients = {
              claim: function () { return Promise.resolve(); },
              matchAll: function () { return Promise.resolve([]); },
              get: function () { return Promise.resolve(undefined); }
            };
            return scope;
          }

          // Dispatch a lifecycle event and return a promise for everything its handlers passed to
          // `waitUntil`. This is the part that must not be faked: `install` extending its own
          // lifetime until the cache is filled is the ENTIRE contract of an offline install step.
          // Fire `activate` without awaiting it and the worker starts serving from a cache it has
          // not finished writing — which fails as a miss on the first offline load, long after.
          function dispatchLifecycle(scope, type) {
            var waits = [];
            var ev = {
              type: type, target: scope,
              waitUntil: function (p) { waits.push(Promise.resolve(p)); }
            };
            W.fire(scope, type, ev);
            return Promise.all(waits);
          }

          function ServiceWorkerRegistration(scope, url, scopePath) {
            this.scope = scopePath;
            this.installing = null;
            this.waiting = null;
            this.active = null;
            this.__scope = scope;
            this.__url = url;
          }
          ServiceWorkerRegistration.prototype.update = function () { return Promise.resolve(this); };
          ServiceWorkerRegistration.prototype.unregister = function () {
            if (active === this.__scope) { active = null; sw.controller = null; }
            this.active = null;
            return Promise.resolve(true);
          };

          function register(url, opts) {
            var u = String(url == null ? '' : url);
            var scopePath = (opts && opts.scope) ? String(opts.scope) : '/';

            // SEC.DID.12.c: a worker script must be same-origin with the page (or a blob: the page
            // minted), and its scope must be same-origin and inside the script's directory — the
            // worker intercepts every fetch the page makes, so a foreign script would own them.
            try {
              var base = String(G.location && G.location.href || '');
              if (!/^blob:/i.test(u)) {
                var su = new URL(u, base), pu = new URL(base);
                if (su.origin !== pu.origin) {
                  return Promise.reject(new Error('SecurityError: service worker script must be same-origin'));
                }
                if (opts && opts.scope) {
                  var sc = new URL(scopePath, base);
                  var dir = su.pathname.replace(/[^\/]*$/, '');
                  if (sc.origin !== su.origin || sc.pathname.indexOf(dir) !== 0) {
                    return Promise.reject(new Error('SecurityError: service worker scope is outside the script directory'));
                  }
                }
              } else if (opts && opts.scope) {
                if (new URL(scopePath, base).origin !== new URL(base).origin) {
                  return Promise.reject(new Error('SecurityError: service worker scope must be same-origin'));
                }
              }
            } catch (e) {
              return Promise.reject(new Error('SecurityError: invalid service worker url'));
            }

            return new Promise(function (resolve, reject) {
              var boot = function (src) {
                var scope = buildSwScope(u, scopePath);
                try {
                  W.evaluate(scope, src);
                } catch (e) {
                  reject(e);
                  return;
                }
                var reg = new ServiceWorkerRegistration(scope, u, scopePath);
                registration = reg;
                var worker = { scriptURL: u, state: 'installing', postMessage: function () {} };
                reg.installing = worker;

                // install -> (await every waitUntil) -> activate -> controlling. The ordering IS
                // the capability; anything that collapses it passes an API-shaped test and serves
                // an empty cache in production.
                dispatchLifecycle(scope, 'install').then(function () {
                  worker.state = 'installed';
                  reg.installing = null; reg.waiting = worker;
                  return dispatchLifecycle(scope, 'activate');
                }).then(function () {
                  worker.state = 'activated';
                  reg.waiting = null; reg.active = worker;
                  active = scope;
                  sw.controller = worker;
                  if (readyResolve) { readyResolve(reg); readyResolve = null; }
                  resolve(reg);
                }, reject);
              };

              var src = W.source(u);
              if (src != null) { boot(src); return; }
              if (typeof networkFetch === 'function' && u) {
                networkFetch(u).then(function (r) {
                  if (!r || (r.status && r.status >= 400)) { throw new Error('HTTP ' + (r && r.status)); }
                  return r.text();
                }).then(boot, reject);
              } else {
                reject(new TypeError('could not load service worker script ' + u));
              }
            });
          }

          var sw = {
            controller: null,
            register: register,
            getRegistration: function () { return Promise.resolve(registration || undefined); },
            getRegistrations: function () { return Promise.resolve(registration ? [registration] : []); },
            addEventListener: function () {}, removeEventListener: function () {},
            oncontrollerchange: null, onmessage: null,
            startMessages: function () {}
          };
          Object.defineProperty(sw, 'ready', { get: function () { return readyPromise; } });

          try { G.navigator.serviceWorker = sw; } catch (e) { /* frozen navigator */ }

          // ── Interception. Every `fetch()` from the page passes through the active worker's
          // `fetch` handlers first; if one calls `respondWith`, that is the response and the
          // network is never touched.
          G.fetch = function (url, opts) {
            if (!active) { return networkFetch.apply(this, arguments); }
            var ls = (active.__ls && active.__ls['fetch']) || [];
            var hasHandler = ls.length > 0 || typeof active.onfetch === 'function';
            if (!hasHandler) { return networkFetch.apply(this, arguments); }

            var responded = null;
            var request;
            try {
              request = (typeof G.Request === 'function' && !(url && url.__isRequest))
                ? new G.Request(String(url), opts || {})
                : url;
            } catch (e) { request = { url: String(url), method: (opts && opts.method) || 'GET' }; }

            var ev = {
              type: 'fetch', request: request, target: active,
              // `respondWith` must be recorded SYNCHRONOUSLY during dispatch. A handler that calls
              // it after an await has already lost the race in a real browser too, so deferring the
              // check would make us pass code that is broken everywhere else.
              respondWith: function (r) { responded = Promise.resolve(r); }
            };
            W.fire(active, 'fetch', ev);

            if (responded === null) { return networkFetch.apply(this, arguments); }
            // A handler that responds with `undefined` is a bug in the page, not a reason to
            // silently fall back — falling back would hide it and make the cache look like it
            // worked. Surface it the way a browser does.
            return responded.then(function (r) {
              if (r === undefined || r === null) {
                throw new TypeError('ServiceWorker responded with an invalid response');
              }
              return r;
            });
          };
        })();
      }

      // **`window.PublicKeyCredential` + `navigator.credentials`** — the passkey (WebAuthn) feature-detect
      // surface. We have NO authenticator (no platform TPM binding, no roaming key), and that is the honest
      // state to report — but reporting it by being ABSENT is the failure this fixes. A passkey login page
      // runs `navigator.credentials.get({publicKey})` inside a click handler; when `navigator.credentials`
      // is missing that is a SYNCHRONOUS `TypeError` ("navigator.credentials is undefined"), which the
      // page's `.catch()` — attached to the promise it expected, not to the call — never sees, so sign-in
      // dies with an uncaught error and NO fallback. With the surface present the call returns a promise
      // that REJECTS with a `NotAllowedError` DOMException — exactly what a real browser yields when the
      // user has no credential or dismisses the prompt — and the page's existing catch path shows its
      // password / TOTP fallback. `PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()` and
      // `isConditionalMediationAvailable()` resolve to `false`, so a site that asks first simply never
      // offers the platform-passkey button. This is DETECTION + graceful degradation, NOT a WebAuthn
      // implementation: minting a real assertion needs an authenticator, which is the vault/passkey
      // subsystem still ahead. The seam is the honest rejection — a decoder-style registry that lets a
      // future authenticator resolve instead would replace exactly the two `Promise.reject` lines below.
      (function () {
        var G = globalThis;
        if (typeof G.PublicKeyCredential === 'undefined') {
          // A real browser exposes PublicKeyCredential as a constructor whose `new` throws
          // "Illegal constructor" — sites feature-detect it by truthiness, never by constructing it.
          var PKC = function PublicKeyCredential() { throw new TypeError('Illegal constructor'); };
          PKC.isUserVerifyingPlatformAuthenticatorAvailable = function () { return Promise.resolve(false); };
          PKC.isConditionalMediationAvailable = function () { return Promise.resolve(false); };
          G.PublicKeyCredential = PKC;
        }
        if (typeof G.navigator === 'object' && G.navigator &&
            typeof G.navigator.credentials === 'undefined') {
          var noAuth = function () {
            // The spec resolution when no credential is available and the ceremony cannot complete —
            // the same DOMException a browser throws when the user cancels the platform prompt.
            try { return new DOMException('The operation either timed out or was not allowed.', 'NotAllowedError'); }
            catch (e) { var er = new Error('The operation either timed out or was not allowed.'); er.name = 'NotAllowedError'; return er; }
          };
          var creds = {
            // `create({publicKey})` (registration) and `get({publicKey})` (assertion) both need an
            // authenticator we do not have → NotAllowedError, the "no passkey / cancelled" signal a
            // site branches on to reveal its password fallback. A password/federated request with no
            // publicKey member resolves to `null` (no stored credential), which is NOT an error.
            create: function (options) {
              if (options && options.publicKey) { return Promise.reject(noAuth()); }
              return Promise.resolve(null);
            },
            get: function (options) {
              if (options && options.publicKey) { return Promise.reject(noAuth()); }
              return Promise.resolve(null);
            },
            // `store`/`preventSilentAccess` complete quietly — a page saving a password credential and a
            // page logging out both expect a resolved promise, never a throw.
            store: function (cred) { return Promise.resolve(cred || null); },
            preventSilentAccess: function () { return Promise.resolve(); }
          };
          try { G.navigator.credentials = creds; } catch (e) { /* frozen navigator */ }
        }
      })();

      // `window.getSelection()` — editors and "copy link" widgets call it unconditionally.
      //
      // The old stub returned a FRESH inert object on every call: `rangeCount` was 0 forever, every
      // mutator a no-op, and `getSelection() !== getSelection()`. The silent-failure shape is a "copy
      // this code block" button that runs `sel.selectAllChildren(pre); navigator.clipboard.writeText(
      // sel.toString())` — `toString()` answered `''`, so the button copied nothing and threw nothing.
      //
      // Now it is a SINGLE persistent Selection per window, backed by `document.createRange()`
      // (range_js.rs is a real Range). The programmatic surface every editor and share widget drives —
      // `selectAllChildren` / `addRange` / `collapse` / `extend` / `setBaseAndExtent` / `toString` —
      // reflects and mutates a live range. What is NOT modelled: the geometry of a USER mouse-drag
      // selection, which is a layout/hit-test concern, not a scripting one. A Selection is directional
      // (anchor is the fixed end, focus the moving one) where a Range is not, so the direction is
      // tracked here and `extend()` to the left of the anchor is an honest backwards selection.
      (function () {
        if (typeof globalThis.Selection !== 'undefined') { return; }
        var Selection = function Selection() { this._r = null; this._dir = 'fwd'; };

        // Rebuild the backing range from an anchor point and a focus point, deciding order HERE (a
        // Range auto-normalises start<=end and would silently swap a backwards selection's ends).
        Selection.prototype.__set = function (an, ao, fn, fo) {
          if (an == null || fn == null) { this._r = null; return; }
          var probe = document.createRange();
          probe.setStart(an, ao || 0);
          var fwd = true;
          try { fwd = probe.comparePoint(fn, fo || 0) >= 0; } catch (e) { fwd = true; }
          var r = document.createRange();
          if (fwd) { r.setStart(an, ao || 0); r.setEnd(fn, fo || 0); this._dir = 'fwd'; }
          else     { r.setStart(fn, fo || 0); r.setEnd(an, ao || 0); this._dir = 'bwd'; }
          this._r = r;
        };
        var anchor = function (s) { return s._dir === 'fwd'
          ? { n: s._r.startContainer, o: s._r.startOffset }
          : { n: s._r.endContainer,   o: s._r.endOffset }; };
        var focus = function (s) { return s._dir === 'fwd'
          ? { n: s._r.endContainer,   o: s._r.endOffset }
          : { n: s._r.startContainer, o: s._r.startOffset }; };

        var sdef = function (name, get) {
          Object.defineProperty(Selection.prototype, name, { get: get, configurable: true });
        };
        sdef('rangeCount',   function () { return this._r ? 1 : 0; });
        sdef('isCollapsed',  function () { return !this._r || this._r.collapsed; });
        sdef('type',         function () { return !this._r ? 'None' : (this._r.collapsed ? 'Caret' : 'Range'); });
        sdef('anchorNode',   function () { return this._r ? anchor(this).n : null; });
        sdef('anchorOffset', function () { return this._r ? anchor(this).o : 0; });
        sdef('focusNode',    function () { return this._r ? focus(this).n : null; });
        sdef('focusOffset',  function () { return this._r ? focus(this).o : 0; });

        Selection.prototype.getRangeAt = function (i) {
          if (i !== 0 || !this._r) { throw new DOMException('index out of range', 'IndexSizeError'); }
          return this._r;
        };
        // Chrome keeps at most one range; a second addRange is ignored rather than throwing.
        Selection.prototype.addRange = function (range) {
          if (this._r || !range) { return; }
          this._r = range.cloneRange ? range.cloneRange() : range;
          this._dir = 'fwd';
        };
        Selection.prototype.removeAllRanges = function () { this._r = null; };
        Selection.prototype.empty = function () { this._r = null; };
        Selection.prototype.removeRange = function (range) { if (range === this._r) { this._r = null; } };
        Selection.prototype.collapse = function (node, offset) {
          if (node == null) { this._r = null; return; }
          this.__set(node, offset || 0, node, offset || 0);
        };
        Selection.prototype.setPosition = Selection.prototype.collapse;
        Selection.prototype.collapseToStart = function () {
          if (!this._r) { throw new DOMException('no range to collapse', 'InvalidStateError'); }
          this.__set(this._r.startContainer, this._r.startOffset, this._r.startContainer, this._r.startOffset);
        };
        Selection.prototype.collapseToEnd = function () {
          if (!this._r) { throw new DOMException('no range to collapse', 'InvalidStateError'); }
          this.__set(this._r.endContainer, this._r.endOffset, this._r.endContainer, this._r.endOffset);
        };
        Selection.prototype.extend = function (node, offset) {
          var a = this._r ? anchor(this) : { n: node, o: offset || 0 };
          this.__set(a.n, a.o, node, offset || 0);
        };
        Selection.prototype.setBaseAndExtent = function (an, ao, fn, fo) { this.__set(an, ao, fn, fo); };
        Selection.prototype.selectAllChildren = function (node) {
          var r = document.createRange();
          r.selectNodeContents(node);
          this._r = r; this._dir = 'fwd';
        };
        Selection.prototype.deleteFromDocument = function () { if (this._r) { this._r.deleteContents(); } };
        Selection.prototype.toString = function () { return this._r ? this._r.toString() : ''; };

        globalThis.Selection = Selection;
      })();

      if (typeof globalThis.getSelection === 'undefined') {
        globalThis.getSelection = function () {
          if (!globalThis.__selection) { globalThis.__selection = new globalThis.Selection(); }
          return globalThis.__selection;
        };
      }
      // `document.getSelection()` is the same object as `window.getSelection()` per spec.
      if (typeof document.getSelection !== 'function') { document.getSelection = globalThis.getSelection; }

      // `document.execCommand` — the LEGACY editing/clipboard command API. Deprecated, but still the
      // DOMINANT "copy to clipboard" implementation on the web: countless sites and pre-2020 libraries
      // (clipboard.js and its clones) select a hidden <textarea> and call `document.execCommand('copy')`,
      // often as the fallback when the async Clipboard API is unavailable. Absent, that call was a
      // `TypeError: document.execCommand is not a function` that took the copy handler — and whatever ran
      // after it — down. We honour the commands that need NO editable DOM mutation: `copy` (copy the
      // current selection to the clipboard, synchronously, through the same host bridge as
      // `navigator.clipboard.writeText`) and `selectAll` (select the document / focused editable).
      // `insertText` is the FIRST brick of the contenteditable EDITING subsystem — it inserts text at
      // the caret inside an editing host and fires the `beforeinput`/`input` (`inputType:'insertText'`)
      // pair every rich editor keys its model + undo stack on. The remaining FORMATTING commands
      // (bold/italic/…) and `cut` still mutate editable content in ways not yet built — they honestly
      // return `false`, and `queryCommandSupported` says so, so a page feature-detects the truth instead
      // of believing a lie.
      // The shared EDITING primitive: insert `text` at the caret inside editing `host`, firing the
      // `beforeinput`→(mutate)→`input` pair with `inputType`. Both `execCommand('insertText')` and the
      // default typed-character action (a printable keydown into a contenteditable) funnel through it,
      // so the two paths cannot drift. A cancelled `beforeinput` VETOES: the DOM is left untouched and
      // `input` never fires (the spec contract a framework editor runs its own model on). Returns
      // whether the command "ran" (true even on a veto — it ran, the insert was declined).
      if (typeof globalThis.__insertTextAtCaret !== 'function') {
        globalThis.__insertTextAtCaret = function (host, text, inputType) {
          if (!host) { return false; }
          text = String(text == null ? '' : text);
          inputType = inputType || 'insertText';
          var bi = new Event('beforeinput', { bubbles: true, cancelable: true });
          bi.inputType = inputType; bi.data = text;
          host.dispatchEvent(bi);
          if (bi.defaultPrevented) { return true; } // ran, but the insert was vetoed — no mutation

          // Caret: a live selection inside the host (replacing any non-collapsed run), else host end.
          var sel = globalThis.getSelection();
          var anchor = (sel && sel._r) ? sel._r.startContainer : null;
          var inHost = false;
          for (var a = anchor; a; a = a.parentNode) { if (a === host) { inHost = true; break; } }
          var r;
          if (inHost && sel && sel._r) {
            r = sel._r;
            if (!r.collapsed) { r.deleteContents(); }
          } else {
            r = document.createRange();
            r.selectNodeContents(host);
            r.collapse(false);
          }
          var sc = r.startContainer, so = r.startOffset;
          if (sc && sc.nodeType === 3) {
            sc.insertData(so, text);                       // merge into the existing text run
            r.setStart(sc, so + text.length); r.collapse(true);
          } else {
            var tn = document.createTextNode(text);
            r.insertNode(tn);
            r.setStartAfter(tn); r.collapse(true);
          }
          if (sel && sel.__set) {
            sel.__set(r.startContainer, r.startOffset, r.startContainer, r.startOffset);
          }
          var inp = new Event('input', { bubbles: true, cancelable: false });
          inp.inputType = inputType; inp.data = text;
          host.dispatchEvent(inp);
          return true;
        };
      }

      // The DELETE counterpart to `__insertTextAtCaret`: remove one grapheme adjacent to the caret (or
      // the current non-collapsed selection) inside editing `host`, firing `beforeinput`→(mutate)→`input`.
      // `forward===false` is Backspace (delete BEFORE the caret, `inputType:'deleteContentBackward'`);
      // `forward===true` is the Delete key (delete AFTER the caret, `inputType:'deleteContentForward'`).
      // A cancelled `beforeinput` vetoes; when there is genuinely nothing to delete (caret at the very
      // start/end of the run, or no caret in host) the DOM is untouched and `input` does not fire, exactly
      // as a browser leaves a no-op Backspace/Delete. Cross-node boundary deletion (merging an adjacent
      // block) is a later, larger brick — this handles collapsed-caret-in-a-text-run and delete-selection.
      if (typeof globalThis.__deleteAtCaret !== 'function') {
        globalThis.__deleteAtCaret = function (host, forward, inputTypeOverride) {
          if (!host) { return false; }
          // `inputTypeOverride` lets `cut` reuse this scaffold with `inputType:'deleteByCut'`; Backspace/
          // Delete pass none and get the default backward/forward delete inputType.
          var inputType = inputTypeOverride || (forward ? 'deleteContentForward' : 'deleteContentBackward');
          var bi = new Event('beforeinput', { bubbles: true, cancelable: true });
          bi.inputType = inputType; bi.data = null;
          host.dispatchEvent(bi);
          if (bi.defaultPrevented) { return true; } // ran, but the delete was vetoed

          var sel = globalThis.getSelection();
          var r = sel && sel._r;
          var anchor = r ? r.startContainer : null;
          var inHost = false;
          for (var a = anchor; a; a = a.parentNode) { if (a === host) { inHost = true; break; } }
          if (!inHost || !r) { return true; } // no caret in host — nothing to delete, no `input`

          var deleted = false;
          if (!r.collapsed) {
            r.deleteContents();
            deleted = true;
          } else {
            var sc = r.startContainer, so = r.startOffset;
            if (sc && sc.nodeType === 3) {
              var len = sc.data.length;
              if (forward && so < len) {
                // Delete a whole code point AFTER the caret; step over a leading high surrogate.
                var n = 1, hi = sc.data.charCodeAt(so);
                if (so + 1 < len && hi >= 0xD800 && hi <= 0xDBFF) {
                  var lo2 = sc.data.charCodeAt(so + 1);
                  if (lo2 >= 0xDC00 && lo2 <= 0xDFFF) { n = 2; }
                }
                sc.deleteData(so, n);
                r.setStart(sc, so); r.collapse(true);          // caret stays put
                if (sel.__set) { sel.__set(sc, so, sc, so); }
                deleted = true;
              } else if (!forward && so > 0) {
                // Delete a whole code point BEFORE the caret; back up over a trailing low surrogate.
                var m = 1, lo = sc.data.charCodeAt(so - 1);
                if (so >= 2 && lo >= 0xDC00 && lo <= 0xDFFF) {
                  var hi2 = sc.data.charCodeAt(so - 2);
                  if (hi2 >= 0xD800 && hi2 <= 0xDBFF) { m = 2; }
                }
                sc.deleteData(so - m, m);
                r.setStart(sc, so - m); r.collapse(true);
                if (sel.__set) { sel.__set(sc, so - m, sc, so - m); }
                deleted = true;
              }
            }
            // caret at a text-node/element boundary — a no-op for this brick (cross-node merge is later)
          }
          if (deleted) {
            var inp = new Event('input', { bubbles: true, cancelable: false });
            inp.inputType = inputType; inp.data = null;
            host.dispatchEvent(inp);
          }
          return true;
        };
      }

      // Insert a hard LINE BREAK (`<br>`) at the caret inside editing `host`, firing
      // `beforeinput`→(mutate)→`input` with `inputType:'insertLineBreak'` — the soft newline a
      // `<pre>`-style editor / an "insert line break" toolbar button produces (and the eventual
      // Shift+Enter default). Same caret-resolution + veto contract as `__insertTextAtCaret`; it inserts a
      // `<br>` element rather than text, splitting the current text run if the caret sits inside one.
      if (typeof globalThis.__insertLineBreakAtCaret !== 'function') {
        globalThis.__insertLineBreakAtCaret = function (host) {
          if (!host) { return false; }
          var bi = new Event('beforeinput', { bubbles: true, cancelable: true });
          bi.inputType = 'insertLineBreak'; bi.data = null;
          host.dispatchEvent(bi);
          if (bi.defaultPrevented) { return true; } // ran, but the break was vetoed

          var sel = globalThis.getSelection();
          var anchor = (sel && sel._r) ? sel._r.startContainer : null;
          var inHost = false;
          for (var a = anchor; a; a = a.parentNode) { if (a === host) { inHost = true; break; } }
          var r;
          if (inHost && sel && sel._r) {
            r = sel._r;
            if (!r.collapsed) { r.deleteContents(); }
          } else {
            r = document.createRange();
            r.selectNodeContents(host);
            r.collapse(false);
          }
          var br = document.createElement('br');
          r.insertNode(br);
          r.setStartAfter(br); r.collapse(true);
          if (sel && sel.__set) {
            sel.__set(r.startContainer, r.startOffset, r.startContainer, r.startOffset);
          }
          var inp = new Event('input', { bubbles: true, cancelable: false });
          inp.inputType = 'insertLineBreak'; inp.data = null;
          host.dispatchEvent(inp);
          return true;
        };
      }

      // Wrap the current NON-COLLAPSED selection inside editing `host` in an inline formatting element
      // (`<b>` for bold, `<i>` for italic), firing `beforeinput`→(mutate)→`input` with
      // `inputType:'formatBold'`/`'formatItalic'` — the write half of a rich-text toolbar's Bold/Italic
      // button (Gmail compose, Slack, comment editors). Same veto contract as the insert helpers: a
      // cancelled `beforeinput` leaves the DOM untouched and fires no `input`. It REQUIRES a non-collapsed
      // selection in the host — a collapsed caret would, in a browser, arm a "typing style" so the NEXT
      // keystroke is bold; that stateful toggle, and the un-format of already-bold text (a true toggle),
      // are the larger follow-on brick. This wraps, honestly, and `queryCommandSupported` says so.
      if (typeof globalThis.__wrapSelectionFormat !== 'function') {
        // `attrs` (optional) sets attributes on the wrapper — undefined for bold/italic, `{href:url}` for
        // createLink; `data` (optional) rides the beforeinput/input events (the URL for insertLink).
        globalThis.__wrapSelectionFormat = function (host, tag, inputType, attrs, data) {
          if (!host) { return false; }
          var sel = globalThis.getSelection();
          var r = sel && sel._r;
          if (!r || r.collapsed) { return false; }        // nothing selected — no wrap this brick
          var anchor = r.startContainer;
          var inHost = false;
          for (var a = anchor; a; a = a.parentNode) { if (a === host) { inHost = true; break; } }
          if (!inHost) { return false; }                  // selection not in this editable
          var bi = new Event('beforeinput', { bubbles: true, cancelable: true });
          bi.inputType = inputType; bi.data = (data == null ? null : data);
          host.dispatchEvent(bi);
          if (bi.defaultPrevented) { return true; }       // ran, but the format was vetoed — no mutation
          var frag = r.extractContents();
          var wrap = document.createElement(tag);
          if (attrs) { for (var an in attrs) { if (attrs.hasOwnProperty(an)) { wrap.setAttribute(an, attrs[an]); } } }
          wrap.appendChild(frag);
          r.insertNode(wrap);
          // Leave the newly-formatted run selected, exactly as a browser does after a Bold/Italic click.
          var nr = document.createRange();
          nr.selectNodeContents(wrap);
          if (sel.__set) { sel.__set(nr.startContainer, nr.startOffset, nr.endContainer, nr.endOffset); }
          var inp = new Event('input', { bubbles: true, cancelable: false });
          inp.inputType = inputType; inp.data = (data == null ? null : data);
          host.dispatchEvent(inp);
          return true;
        };
      }

      if (typeof document.execCommand !== 'function') {
        var __EXEC_SUPPORTED = { copy: 1, cut: 1, selectall: 1, inserttext: 1, insertlinebreak: 1, inserthtml: 1, bold: 1, italic: 1, createlink: 1 };
        document.execCommand = function (cmd) {
          cmd = String(cmd || '').toLowerCase();
          if (cmd === 'copy') {
            var text = '';
            try { text = String(globalThis.getSelection().toString() || ''); } catch (e) {}
            if (!text) { return false; }
            var nav = globalThis.navigator;
            if (nav && nav.clipboard && typeof nav.clipboard.writeText === 'function') {
              nav.clipboard.writeText(text); // synchronously queues the host write; the Promise is ignored
              return true;
            }
            if (typeof globalThis.__clipboardWrite === 'function') {
              globalThis.__clipboardText = text; globalThis.__clipboardWrite(text); return true;
            }
            return false;
          }
          if (cmd === 'cut') {
            // Cut = copy the selection to the clipboard (same host bridge as `copy`), then delete it,
            // firing `beforeinput`→`input` with `inputType:'deleteByCut'`. It REQUIRES a non-collapsed
            // selection inside an editing host: a cut with nothing selected, or a selection in a
            // non-editable region (you cannot remove text you cannot edit), is a no-op returning `false`,
            // honestly. On a vetoed `beforeinput` the text was already copied but not removed.
            try {
              var xsel = globalThis.getSelection();
              var xtext = String((xsel && xsel.toString()) || '');
              if (!xtext) { return false; }
              var xanchor = (xsel && xsel._r) ? xsel._r.startContainer : null;
              var xhost = null;
              for (var xn = xanchor; xn; xn = xn.parentNode) {
                if (xn.nodeType === 1 && xn.isContentEditable) { xhost = xn; break; }
              }
              if (!xhost) { return false; } // selection not in an editable — cannot cut
              var xnav = globalThis.navigator;
              if (xnav && xnav.clipboard && typeof xnav.clipboard.writeText === 'function') {
                xnav.clipboard.writeText(xtext);
              } else if (typeof globalThis.__clipboardWrite === 'function') {
                globalThis.__clipboardText = xtext; globalThis.__clipboardWrite(xtext);
              } else { return false; } // no clipboard sink — do not silently drop the cut
              globalThis.__deleteAtCaret(xhost, false, 'deleteByCut');
              return true;
            } catch (e) { return false; }
          }
          if (cmd === 'selectall') {
            try {
              var ae = document.activeElement;
              var target = (ae && ae.isContentEditable) ? ae : document.body;
              globalThis.getSelection().selectAllChildren(target);
              return true;
            } catch (e) { return false; }
          }
          if (cmd === 'inserttext') {
            // The editing primitive: insert `value` at the caret inside the editing host, firing the
            // `beforeinput`→(mutate)→`input` pair, `inputType:'insertText'`. A page/editor that vetoes
            // the insert does it by cancelling `beforeinput` (the only cancelable step); on a veto the
            // DOM is left untouched and `input` never fires, per the UI Events spec. This is the path
            // an "insert emoji/snippet" toolbar button, a paste-as-plaintext handler, and the default
            // typed-character action all funnel through.
            var text = arguments.length > 2 && arguments[2] != null ? String(arguments[2]) : '';
            try {
              var sel = globalThis.getSelection();
              var anchor = (sel && sel._r) ? sel._r.startContainer : null;
              // The editing host = the nearest editable element ancestor of the caret; failing that
              // (no selection yet) the focused editable, then designMode's <body>.
              var host = null;
              for (var n = anchor; n; n = n.parentNode) {
                if (n.nodeType === 1 && n.isContentEditable) { host = n; break; }
              }
              if (!host) {
                var ae = document.activeElement;
                if (ae && ae.isContentEditable) { host = ae; }
                else if (document.designMode === 'on') { host = document.body; }
              }
              if (!host) { return false; }
              return globalThis.__insertTextAtCaret(host, text, 'insertText');
            } catch (e) { return false; }
          }
          if (cmd === 'insertlinebreak') {
            // Insert a `<br>` at the caret — the `execCommand` entry to `__insertLineBreakAtCaret`.
            try {
              var lsel = globalThis.getSelection();
              var lanchor = (lsel && lsel._r) ? lsel._r.startContainer : null;
              var lhost = null;
              for (var ln = lanchor; ln; ln = ln.parentNode) {
                if (ln.nodeType === 1 && ln.isContentEditable) { lhost = ln; break; }
              }
              if (!lhost) {
                var lae = document.activeElement;
                if (lae && lae.isContentEditable) { lhost = lae; }
                else if (document.designMode === 'on') { lhost = document.body; }
              }
              if (!lhost) { return false; }
              return globalThis.__insertLineBreakAtCaret(lhost);
            } catch (e) { return false; }
          }
          if (cmd === 'inserthtml') {
            // Insert an HTML FRAGMENT at the caret (replacing any non-collapsed selection), firing the
            // `beforeinput`→(mutate)→`input` pair with `inputType:'insertHTML'`. Unlike insertText this
            // parses markup: an editor's "insert snippet / rich paste / merge tag" path funnels through it,
            // and the DOM result is UNAMBIGUOUS (exactly the parsed fragment at the caret) — no
            // browser-divergent block heuristic. A cancelled `beforeinput` vetoes with no mutation.
            var html = arguments.length > 2 && arguments[2] != null ? String(arguments[2]) : '';
            try {
              var hsel = globalThis.getSelection();
              var hanchor = (hsel && hsel._r) ? hsel._r.startContainer : null;
              var hhost = null;
              for (var hn = hanchor; hn; hn = hn.parentNode) {
                if (hn.nodeType === 1 && hn.isContentEditable) { hhost = hn; break; }
              }
              if (!hhost) {
                var hae = document.activeElement;
                if (hae && hae.isContentEditable) { hhost = hae; }
                else if (document.designMode === 'on') { hhost = document.body; }
              }
              if (!hhost) { return false; }
              var hbi = new Event('beforeinput', { bubbles: true, cancelable: true });
              hbi.inputType = 'insertHTML'; hbi.data = html;
              hhost.dispatchEvent(hbi);
              if (hbi.defaultPrevented) { return true; } // vetoed — no mutation, no input
              var hin = false;
              for (var ha = hanchor; ha; ha = ha.parentNode) { if (ha === hhost) { hin = true; break; } }
              var hr;
              if (hin && hsel && hsel._r) {
                hr = hsel._r;
                if (!hr.collapsed) { hr.deleteContents(); }
              } else {
                hr = document.createRange();
                hr.selectNodeContents(hhost);
                hr.collapse(false);
              }
              var frag = hr.createContextualFragment(html);
              var hlast = frag.lastChild;      // capture BEFORE insertNode empties the fragment
              hr.insertNode(frag);
              if (hlast) { hr.setStartAfter(hlast); hr.collapse(true); }
              if (hsel && hsel.__set) { hsel.__set(hr.startContainer, hr.startOffset, hr.startContainer, hr.startOffset); }
              var hinp = new Event('input', { bubbles: true, cancelable: false });
              hinp.inputType = 'insertHTML'; hinp.data = html;
              hhost.dispatchEvent(hinp);
              return true;
            } catch (e) { return false; }
          }
          if (cmd === 'bold' || cmd === 'italic') {
            // Wrap the selection in <b>/<i>, firing beforeinput/input (formatBold/formatItalic). The host
            // is the editable ancestor of the SELECTION anchor (formatting needs a selection, not just a
            // focused field), so a selection outside any editable, or a collapsed caret, returns false.
            try {
              var fsel = globalThis.getSelection();
              var fanchor = (fsel && fsel._r) ? fsel._r.startContainer : null;
              var fhost = null;
              for (var fn = fanchor; fn; fn = fn.parentNode) {
                if (fn.nodeType === 1 && fn.isContentEditable) { fhost = fn; break; }
              }
              if (!fhost) { return false; }
              var ftag = cmd === 'bold' ? 'b' : 'i';
              var ftype = cmd === 'bold' ? 'formatBold' : 'formatItalic';
              return globalThis.__wrapSelectionFormat(fhost, ftag, ftype);
            } catch (e) { return false; }
          }
          if (cmd === 'createlink') {
            // Wrap the selection in <a href="url">, firing beforeinput/input (inputType:insertLink,
            // data:url) — an editor's "add link" button. Requires a non-collapsed selection in an editable
            // and a URL argument; an empty URL is a no-op (unlinking is a separate 'unlink' command, not
            // built). The URL is used verbatim (an editor sanitizes its own input before calling).
            var url = arguments.length > 2 && arguments[2] != null ? String(arguments[2]) : '';
            if (!url) { return false; }
            try {
              var lsel2 = globalThis.getSelection();
              var lanchor2 = (lsel2 && lsel2._r) ? lsel2._r.startContainer : null;
              var lhost2 = null;
              for (var ln2 = lanchor2; ln2; ln2 = ln2.parentNode) {
                if (ln2.nodeType === 1 && ln2.isContentEditable) { lhost2 = ln2; break; }
              }
              if (!lhost2) { return false; }
              return globalThis.__wrapSelectionFormat(lhost2, 'a', 'insertLink', { href: url }, url);
            } catch (e) { return false; }
          }
          return false; // every other command is the editing subsystem — honestly not built
        };
        document.queryCommandSupported = function (cmd) {
          return !!__EXEC_SUPPORTED[String(cmd || '').toLowerCase()];
        };
        document.queryCommandEnabled = document.queryCommandSupported;
        // `queryCommandState('bold'|'italic')` — the toolbar's read-back: is the CURRENT selection (or
        // caret) already bold/italic, so the Bold/Italic button should render pressed? A rich-text editor
        // calls this on every `selectionchange` to keep its toolbar in sync, and a missing method is a
        // `TypeError` that takes the toolbar's render path down (the aljazeera "referenced name that does
        // not exist" lesson). It works with a COLLAPSED caret too — that is how a button lights up as the
        // caret moves through already-bold text — so it does NOT share the write path's non-collapsed
        // requirement. This mirrors what `execCommand('bold')` PRODUCES: a `<b>`/`<strong>` (bold) or
        // `<i>`/`<em>` (italic) ancestor of the selection anchor, inside an editing host.
        document.queryCommandState = function (cmd) {
          cmd = String(cmd || '').toLowerCase();
          if (cmd !== 'bold' && cmd !== 'italic') { return false; }
          try {
            var sel = globalThis.getSelection();
            var n = (sel && sel._r) ? sel._r.startContainer : null;
            var bold = { B: 1, STRONG: 1 };
            var ital = { I: 1, EM: 1 };
            var want = cmd === 'bold' ? bold : ital;
            var sawEditable = false;
            for (var x = n; x && x !== document.documentElement; x = x.parentNode) {
              if (x.nodeType !== 1) { continue; }
              if (x.isContentEditable) { sawEditable = true; }
              if (want[(x.nodeName || '').toUpperCase()]) { return true; }
              // Do not count formatting that lives OUTSIDE the editable host (page chrome in a <b>).
              if (sawEditable && !x.isContentEditable) { break; }
            }
          } catch (e) {}
          return false;
        };
      }

      // ── **The interface surface.** Every name here is one a bundle may *reference* — in an
      //    `instanceof`, a `typeof`, a prototype patch — and **a referenced name that does not exist is a
      //    `ReferenceError`, not a `false`.**
      //
      // That distinction is the whole point and it took a news front page to learn it. The wipe on
      // aljazeera.com peeled one layer at a time: `WebSocket` missing → fix → `Blob` missing → fix →
      // `FileList` missing → … Each was a *different* library's first line, and each took down whatever
      // was rendering. A page does not get to run its fallback path if the check for the fallback throws.
      //
      // These are **inert**: they exist, they are named, and they claim nothing. `x instanceof FileList`
      // answers `false`, which is the truth. The ones that need a real `Symbol.hasInstance` (Node,
      // Element, HTMLElement, Text, Comment, DocumentFragment) get it from `iface()` above — those are
      // load-bearing for custom elements and framework dispatch, and are not in this list.
      //
      // ⚠ **THE NAMES ARE ONLY COLLECTED HERE. THEY ARE INSTALLED AT THE VERY END OF THIS PRELUDE.**
      // This is not a style choice — it is a bug fix, and the bug is instructive:
      //
      //   `AbortSignal` was in this list. The list ran FIRST, so by the time the *real* `AbortSignal`
      //   (a few hundred lines below, with a working listener array) checked
      //   `typeof globalThis.AbortSignal === 'undefined'`, the answer was **false** — its own inert
      //   stub was already sitting there. The real implementation never installed. Every
      //   `new AbortController().abort()` then threw `TypeError: s.__ls is undefined`.
      //
      // **A stub meant to prevent a ReferenceError had silently DISABLED a working implementation.**
      // And `G_GLOBALS` could not see it: that gate asserts `typeof X !== 'undefined'`, which an inert
      // stub satisfies *perfectly*. Existence was never the property worth asserting — **behaviour**
      // was.
      //
      // Installing last makes the `typeof === 'undefined'` guard mean what it was always supposed to
      // mean: **"fill in only what nobody actually implemented."** The ordering is now the mechanism,
      // so this cannot recur the next time someone adds a real implementation for a name on this list.
      var __inertNames = [];
      [
        // Files / data transfer
        'FileList', 'DataTransfer', 'DataTransferItem', 'DataTransferItemList',
        // Streams / requests
        'NodeList', 'HTMLCollection', 'ShadowRoot', 'StyleSheet', 'ResizeObserverEntry',
        'Request', 'Response', 'Headers', 'ReadableStream', 'WritableStream', 'TransformStream',
        'ReadableStreamDefaultReader', 'AbortSignal',
        // Events — a bundle that patches or sniffs one of these references it by name
        'UIEvent', 'FocusEvent', 'InputEvent', 'CompositionEvent', 'WheelEvent', 'PointerEvent',
        'TouchEvent', 'Touch', 'TouchList', 'DragEvent', 'ClipboardEvent', 'ProgressEvent',
        'StorageEvent', 'CloseEvent', 'HashChangeEvent', 'PageTransitionEvent', 'SubmitEvent',
        'AnimationEvent', 'TransitionEvent', 'BeforeUnloadEvent', 'SecurityPolicyViolationEvent',
        // Element interfaces referenced by name in type checks
        'HTMLFormElement', 'HTMLAnchorElement', 'HTMLButtonElement', 'HTMLSelectElement',
        'HTMLTextAreaElement', 'HTMLLabelElement', 'HTMLIFrameElement', 'HTMLLinkElement',
        'HTMLStyleElement', 'HTMLTableElement', 'HTMLVideoElement', 'HTMLAudioElement',
        'HTMLSourceElement', 'HTMLPictureElement', 'HTMLTemplateElement', 'HTMLSlotElement',
        'SVGSVGElement', 'SVGGraphicsElement',
        // Misc platform objects
        'MessagePort', 'Range', 'DOMTokenList', 'NamedNodeMap', 'Attr',
        'CSSRule', 'CSSStyleRule', 'MediaQueryList', 'PerformanceEntry', 'IdleDeadline'
        // ⚠ **`Screen`, `History`, `Location` and `VisualViewport` WERE ON THIS LIST, AND THIS LIST'S
        // OWN COMMENT SAYS THEY MUST NOT BE** (removed t777). The inert-stub doctrine is only sound
        // for a name whose object this engine never builds — `x instanceof FileList` answering `false`
        // is CORRECT here because there is no `FileList`. All four of these name an object the engine
        // builds on **every** page (`window.screen`, `window.history`, `window.location`,
        // `window.visualViewport`), so an inert stub made `location instanceof Location` answer
        // `false` about the one `Location` there is. That is precisely the defect t773 fixed for
        // `CSSStyleRule` — it went past these four because the re-probe ranked by ABSENT names, and
        // these were present-but-lying. They now carry real `Symbol.hasInstance` predicates below.
        // ── **THE t773 RE-MEASURE ADDED NOTHING TO THIS LIST, AND THAT IS THE POINT.** A probe of 262 platform globals
        // found 59 absent. Almost all of them named something this engine really builds, so they got
        // real `Symbol.hasInstance` predicates up with `iface()` rather than a stub — an inert
        // `CSSMediaRule` would answer `false` about an object that IS one, which is the failure this
        // list's own comment says it is not allowed to cause.
        //
        // ⚠ **The rest were deliberately LEFT ABSENT, and that is the load-bearing half of the
        // decision.** Tick 608's rule stands: *"An interface object is defined IFF the thing it names
        // exists in this engine"* — `OffscreenCanvas`, `TrustedTypePolicyFactory`,
        // `XMLHttpRequestUpload`, `ReportingObserver`, `PerformanceResourceTiming`,
        // `PerformanceObserverEntryList`, `StaticRange`, `CSSKeyframeRule`, `DeviceMotionEvent`,
        // `DeviceOrientationEvent`, `GamepadEvent`, `TrackEvent`, `ToggleEvent`, `FormDataEvent`,
        // `ContentVisibilityAutoStateChangeEvent` and `CDATASection` each name a capability we do
        // not have, and `'DeviceMotionEvent' in window` is precisely how a page decides whether to
        // run a motion-permission flow. Naming them would defeat the feature detection that is a
        // page's only way to route around us — the same trap in the other direction as t772's
        // half-installed `performance`. `G_IFACE_SURFACE_2` asserts those absences.
        //
        // `DOMStringMap` was the residue tick 608 left here; FL.H1.3 gave `dataset` its prototype
        // (dom_bindings.rs), so it is a real interface and not a stub.
      ].forEach(function (n) { __inertNames.push(n); });

      // ── **`WebSocket` — it did not exist, and on a live-news site that is the whole page.**
      //
      // Found by the aljazeera.com wipe: 2,591 server-rendered elements became 141. React had cleared its
      // container and re-rendered to a 19-element skeleton — the classic hydration-failure fallback. The
      // only page-level error in the whole load was **"WebSocket implementation missing"**. A live-blog
      // client constructs one at boot; the constructor was a `ReferenceError`; React's render threw; the
      // error boundary showed a skeleton; and the article was gone.
      //
      // **A missing constructor is not a missing feature — it is a thrown exception**, and the blast
      // radius is whatever was rendering at the time. That is the same lesson as `canvas.getContext`
      // (3% of sites, 100% of them broken) and it keeps being the most expensive kind of gap.
      //
      // This does not connect. It **honestly reports that it cannot**: the socket constructs, sits in
      // CONNECTING, and then asynchronously fires `error` and `close` — which is exactly what a real
      // browser does behind a captive portal, and every client on the web is written to survive it. What
      // it must not do is throw at construction, because then nothing is written to survive anything.
      // **It CONNECTS now (tick 201).** The comment above is the history of the stub this replaced;
      // it is kept because the lesson is the expensive one. What changed: the constructor no longer
      // schedules its own failure, it QUEUES a connect op for the host, which owns the socket (the
      // same shape `fetch` uses — the page asks, the host performs, the result is delivered back).
      // A page that still cannot connect gets the identical honest `error`+`close` it always did,
      // now because the connection genuinely failed rather than because we never tried.
      globalThis.__wsOps = [];
      globalThis.__wsObj = {};
      globalThis.__wsId = 0;
      if (typeof globalThis.WebSocket === 'undefined') {
        var WS = function WebSocket(url, protocols) {
          this.url = String(url || '');
          // `protocol` is what the SERVER selects, and it is empty until it does. Pre-filling it with
          // the client's first offer (as the stub did) tells the page a subprotocol was negotiated
          // when nothing has been negotiated yet.
          this.protocol = '';
          this.readyState = 0;                    // CONNECTING
          this.bufferedAmount = 0;
          this.extensions = '';
          this.binaryType = 'blob';
          this.onopen = null; this.onmessage = null; this.onerror = null; this.onclose = null;
          this.__ls = {};
          var offered = Array.isArray(protocols) ? protocols
                      : (protocols ? [String(protocols)] : []);
          this.__id = ++globalThis.__wsId;
          globalThis.__wsObj[this.__id] = this;
          globalThis.__wsOps.push(this.__id + '\x01c\x01' + this.url + '\x01' + offered.join(','));
        };
        WS.prototype.__fire = function (type, ev) {
          var on = this['on' + type];
          if (typeof on === 'function') { try { on.call(this, ev); } catch (e) {} }
          var a = (this.__ls[type] || []).slice();
          for (var i = 0; i < a.length; i++) { try { a[i].call(this, ev); } catch (e) {} }
        };
        WS.prototype.addEventListener = function (t, fn) {
          if (typeof fn === 'function') { (this.__ls[t] = this.__ls[t] || []).push(fn); }
        };
        WS.prototype.removeEventListener = function (t, fn) {
          var a = this.__ls[t]; if (!a) { return; }
          var i = a.indexOf(fn); if (i >= 0) { a.splice(i, 1); }
        };
        WS.prototype.dispatchEvent = function (ev) { this.__fire(ev && ev.type, ev); return true; };
        // `send` on a socket that is not open THROWS in a real browser (InvalidStateError), and clients
        // are written for it. Ours is never open, so this is the honest answer — but it is a *caught*
        // error in every client, not a boot-time ReferenceError, and that is the entire difference.
        // `send` before OPEN still throws InvalidStateError — that is the spec, and clients are
        // written for it. What is new is that a socket can actually BE open.
        WS.prototype.send = function (data) {
          if (this.readyState === 0) {
            throw new DOMException('still connecting', 'InvalidStateError');
          }
          if (this.readyState !== 1) { return; }  // CLOSING/CLOSED: drop, per spec
          var payload, kind;
          if (typeof data === 'string') {
            payload = data; kind = 's';
          } else {
            // ArrayBuffer / typed array / DataView → one char per byte, the convention the whole
            // Rust↔JS byte boundary uses.
            var b = (data instanceof Uint8Array) ? data
                  : (data && data.buffer instanceof ArrayBuffer)
                    ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
                    : (data instanceof ArrayBuffer) ? new Uint8Array(data)
                    : new Uint8Array(0);
            var out = '';
            for (var i = 0; i < b.length; i++) { out += String.fromCharCode(b[i]); }
            payload = out; kind = 'b';
          }
          // `bufferedAmount` is what a client polls to avoid flooding a slow socket. It rises here
          // and falls when the host reports the frame written.
          this.bufferedAmount += payload.length;
          globalThis.__wsOps.push(this.__id + '\x01' + kind + '\x01' + payload + '\x01');
        };
        WS.prototype.close = function (code, reason) {
          if (this.readyState === 2 || this.readyState === 3) { return; }
          this.readyState = 2;                    // CLOSING — the handshake is not instant
          globalThis.__wsOps.push(
            this.__id + '\x01x\x01' + (code === undefined ? '' : String(code)) + '\x01' + (reason || '')
          );
        };
        WS.CONNECTING = 0; WS.OPEN = 1; WS.CLOSING = 2; WS.CLOSED = 3;
        WS.prototype.CONNECTING = 0; WS.prototype.OPEN = 1;
        WS.prototype.CLOSING = 2; WS.prototype.CLOSED = 3;
        globalThis.WebSocket = WS;
      }

      // ── Host → page delivery. One entry point per event the transport can produce. ────────────
      // Unknown ids are a no-op throughout: the page may have dropped the socket, or the document
      // may have been torn down while a frame was in flight.
      globalThis.__wsOpen = function (id, protocol, extensions) {
        var w = globalThis.__wsObj[id]; if (!w || w.readyState !== 0) { return; }
        w.readyState = 1;                          // OPEN
        w.protocol = protocol || '';               // what the SERVER chose
        w.extensions = extensions || '';
        w.__fire('open', { type: 'open', target: w });
      };
      globalThis.__wsMessage = function (id, data, isBinary) {
        var w = globalThis.__wsObj[id]; if (!w || w.readyState !== 1) { return; }
        var payload = data;
        if (isBinary) {
          var b = globalThis.__bytesFromLatin1(data);
          // `binaryType` decides the shape a page receives, and a client that set 'arraybuffer'
          // and got a Blob (or vice versa) breaks on the first byte it reads.
          payload = (w.binaryType === 'arraybuffer') ? b.buffer : new globalThis.Blob([data]);
        }
        w.__fire('message', { type: 'message', target: w, data: payload, origin: w.url });
      };
      globalThis.__wsSent = function (id, n) {
        var w = globalThis.__wsObj[id]; if (!w) { return; }
        w.bufferedAmount = Math.max(0, w.bufferedAmount - (n || 0));
      };
      globalThis.__wsError = function (id, message) {
        var w = globalThis.__wsObj[id]; if (!w) { return; }
        // The spec's `error` event carries NO detail (deliberately — it would be a cross-origin
        // information leak). The message is for our own logging, not for the page.
        w.__fire('error', { type: 'error', target: w });
      };
      globalThis.__wsClose = function (id, code, reason, clean) {
        var w = globalThis.__wsObj[id]; if (!w || w.readyState === 3) { return; }
        w.readyState = 3;                          // CLOSED
        delete globalThis.__wsObj[id];
        w.__fire('close', {
          type: 'close', target: w, code: code || 1006, reason: reason || '', wasClean: !!clean
        });
      };

      // **`Notification`** — 14% of the corpus. Almost always feature-detected, so the honest answer is
      // the useful one: the constructor exists, permission is `"denied"`, and `requestPermission()`
      // resolves to `"denied"`. A site asked, and was told no. Nothing throws, and no user is nagged.
      if (typeof globalThis.Notification === 'undefined') {
        globalThis.Notification = function Notification(){ this.close = function(){}; };
        globalThis.Notification.permission = 'denied';
        globalThis.Notification.requestPermission = function(){ return Promise.resolve('denied'); };
      }

      if (typeof globalThis.MediaError === 'undefined') {
        globalThis.MediaError = function MediaError(code) { this.code = code || 4; this.message = ''; };
        globalThis.MediaError.MEDIA_ERR_ABORTED = 1;
        globalThis.MediaError.MEDIA_ERR_NETWORK = 2;
        globalThis.MediaError.MEDIA_ERR_DECODE = 3;
        globalThis.MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED = 4;
      }
      iface('HTMLMediaElement', function(o){
        return !!o && o.nodeType === 1 && (o.tagName === 'VIDEO' || o.tagName === 'AUDIO');
      });
      iface('HTMLVideoElement', function(o){ return !!o && o.nodeType === 1 && o.tagName === 'VIDEO'; });
      iface('HTMLAudioElement', function(o){ return !!o && o.nodeType === 1 && o.tagName === 'AUDIO'; });
      // The media methods on the PROTOTYPE too. The per-element surface below is own properties, so
      // `HTMLMediaElement.prototype.play` was `undefined`, and tiktok's signing VM calls
      // `HTMLMediaElement.prototype.play.toString()` — it threw, and the API requests it signs went
      // unsigned (FL.H1.5.a). Each delegates to the element it is called on.
      (function (media) {
        ['play', 'pause', 'load', 'canPlayType'].forEach(function (name) {
          if (Object.getOwnPropertyDescriptor(media, name)) { return; }
          var fn = { [name](type) {
            var d = this && this.nodeType === 1 && (this.tagName === 'VIDEO' || this.tagName === 'AUDIO')
              && Object.getOwnPropertyDescriptor(globalThis.__manukMedia(this), name);
            if (!d || d.value === fn) { throw new TypeError('Illegal invocation'); }
            return d.value.apply(this, arguments);
          } }[name];
          Object.defineProperty(media, name, { value: fn, writable: true, enumerable: true, configurable: true });
        });
        [globalThis.HTMLVideoElement, globalThis.HTMLAudioElement].forEach(function (C) {
          if (C.prototype !== media && Object.getPrototypeOf(C.prototype) === Object.prototype) {
            Object.setPrototypeOf(C.prototype, media);
          }
        });
      })(globalThis.HTMLMediaElement.prototype);

      // Installed on every media element as it is reflected. Own properties, like the rest of our DOM
      // surface — see the prototype bridge above for why that is not the same as having a prototype.
      globalThis.__manukMedia = function(el) {
        if (!el || el.__mediaReady) { return el; }
        Object.defineProperty(el, '__mediaReady', { value: true, enumerable: false });

        var ro = function(name, value) {
          Object.defineProperty(el, name, { get: function(){ return value; }, configurable: true });
        };

        // ── `error` / `readyState` — REPORTED BY THE HOST, not guessed here.
        //
        // `error` was eagerly `MediaError(4)` (MEDIA_ERR_SRC_NOT_SUPPORTED) on every media element
        // the moment it was reflected. That was the honest signal while nothing could decode: a
        // player read it, gave up immediately, and showed its fallback. Once tick 263 made
        // Constrained-Baseline MP4 genuinely play, it became a lie that CONTRADICTS `canPlayType`
        // saying `'probably'` — and a player that checks `error` first (most do) still gave up on a
        // video that was about to work.
        //
        // **The fix could not be "default it to null" alone, and that is the whole point of this
        // bridge.** Spec-initial `null` is right for a fresh element, but on its own it means a
        // `<video src="x.webm">` we genuinely cannot decode reports NO error and simply hangs —
        // trading a false negative for a false positive, which is worse: a site that would have
        // shown a fallback now shows a dead player. So neither fixed value is honest. **The only
        // honest answer is the real one**, and the host is the only layer that has it — the shell
        // fetches the bytes and knows whether they decoded (`MediaSet` already records exactly
        // this). `__setOutcome` is that report arriving.
        //
        // Until it arrives, `null` is correct in the spec's own terms: no load has been ATTEMPTED,
        // so there is no error to report yet.
        var err = null;
        var readyState = 0;         // HAVE_NOTHING until a frame is genuinely decoded
        var netState = null;        // null = defer to the MediaSource-aware getter below
        Object.defineProperty(el, 'error', { configurable: true, get: function(){ return err; } });
        Object.defineProperty(el, 'readyState', { configurable: true, get: function(){ return readyState; } });

        // **The host's verdict on this element's media.** `ok === true` means bytes arrived and
        // decoded; `false` means they arrived and did not, or could not be fetched at all.
        //
        // Fires the events too, because a state change no event announces is a state change no
        // player notices — every one of them binds `onerror`/`oncanplay` rather than polling.
        Object.defineProperty(el, '__setOutcome', {
          configurable: true,
          value: function(ok) {
            if (ok) {
              err = null; readyState = 4; netState = 1;   // HAVE_ENOUGH_DATA / NETWORK_IDLE
              el.dispatchEvent && el.dispatchEvent(new globalThis.Event('loadedmetadata'));
              el.dispatchEvent && el.dispatchEvent(new globalThis.Event('loadeddata'));
              el.dispatchEvent && el.dispatchEvent(new globalThis.Event('canplay'));
            } else {
              err = new globalThis.MediaError(4);         // MEDIA_ERR_SRC_NOT_SUPPORTED
              readyState = 0; netState = 3;              // HAVE_NOTHING / NETWORK_NO_SOURCE
              el.dispatchEvent && el.dispatchEvent(new globalThis.Event('error'));
            }
          }
        });
        // `paused` was a getter-only `true`, which was correct while `play()` could only reject.
        // Now that it resolves, an assignment to a getter-only property is a SILENT no-op in sloppy
        // mode (and a TypeError in strict), so `play()` would have flipped nothing and every player
        // would paint a play button over a running video. Backed by a real flag, spec-initial `true`.
        var paused = true;
        Object.defineProperty(el, 'paused', {
          configurable: true,
          get: function(){ return paused; },
          set: function(v){ paused = !!v; }
        });
        // `ended` is a REAL flag now, not a frozen `false`. The playback clock (`__advance`
        // below) sets it when `currentTime` reaches `duration`, and `play()` clears it on
        // replay — every playlist/autoplay-next handler binds `ended`, and a value stuck at
        // `false` is a queue that never advances to the next track.
        el.__ended = false;
        Object.defineProperty(el, 'ended', {
          configurable: true, get: function () { return el.__ended; }
        });
        // `seeking` is a REAL flag now (tick 522): the `currentTime` setter raises it for the
        // duration of a seek. A player's scrub UI reads it to show the buffering spinner while the
        // new position loads.
        el.__seeking = false;
        Object.defineProperty(el, 'seeking', {
          configurable: true, get: function () { return el.__seeking; }
        });

        // ── The three members a MediaSource makes LIVE.
        //
        // These were fixed-value closures, which is fine while the element can never have a source
        // — but MSE gives it one, and a player polls exactly these to decide whether to append more.
        // A `duration` frozen at NaN after the page set `mediaSource.duration = 600` reads as "this
        // stream has no length", and the append loop has nothing to measure its progress against.
        var live = function(name, get) {
          Object.defineProperty(el, name, { get: get, configurable: true });
        };
        // NETWORK_LOADING once a MediaSource is attached: the element genuinely is being fed.
        // The host's report wins when it has one; otherwise NETWORK_LOADING while a MediaSource is
        // attached (the element genuinely is being fed) and NETWORK_NO_SOURCE when it is not.
        live('networkState', function(){ return netState !== null ? netState : (el.__ms ? 2 : 3); });
        live('duration',     function(){ return el.__ms ? el.__ms.duration : NaN; });
        // The union of the source buffers' ranges — empty today, because nothing is demuxed, and
        // reporting an empty range is the honest answer rather than a fabricated one.
        live('buffered', function() {
          if (!el.__ms) { return { length: 0, start: function(){ return 0; }, end: function(){ return 0; } }; }
          var sbs = el.__ms.sourceBuffers;
          return sbs.length ? sbs[0].buffered : new globalThis.TimeRanges([]);
        });
        // `played` is the union of the spans the clock has ACTUALLY advanced through — distinct
        // from `buffered` (what has been fetched) and `seekable` (what may be jumped to). It is the
        // ground truth behind watch-progress analytics ("you've watched 80%"), the "continue
        // watching" resume marker, and engagement heatmaps. Accumulated by `__addPlayed` as the
        // playback clock (tick 521) advances, and read as a live TimeRanges (tick 523).
        el.__played = [];
        // Insert [a, b] into the sorted, non-overlapping played list, merging any range it touches
        // or overlaps (adjacency counts — playing [0,5] then [5,8] is one span [0,8], not two).
        el.__addPlayed = function (a, b) {
          if (!(b > a)) { return; }
          var r = el.__played, out = [], i = 0, n = r.length;
          while (i < n && r[i][1] < a) { out.push(r[i]); i++; }
          while (i < n && r[i][0] <= b) { a = Math.min(a, r[i][0]); b = Math.max(b, r[i][1]); i++; }
          out.push([a, b]);
          while (i < n) { out.push(r[i]); i++; }
          el.__played = out;
        };
        live('played', function () {
          return el.__played.length ? new globalThis.TimeRanges(el.__played)
                                    : { length: 0, start: function(){ return 0; }, end: function(){ return 0; } };
        });
        // `seekable` is the extent a scrub bar lets you jump within. Once a finite duration is
        // known (tick 522) it is the whole `[0, duration]` span — a single range, which is what a
        // fully-buffered progressive video reports; before that, honestly empty.
        live('seekable', function () {
          var dur = Number(el.duration);
          if (isFinite(dur) && dur > 0) { return new globalThis.TimeRanges([[0, dur]]); }
          return { length: 0, start: function(){ return 0; }, end: function(){ return 0; } };
        });
        // `textTracks` is the live list the player enumerates to find the language the user picked.
        live('textTracks', function () {
          var list = el.__textTracks || [];
          list.getTrackById = function (id) {
            for (var i = 0; i < this.length; i++) { if (this[i].id === id) { return this[i]; } }
            return null;
          };
          return list;
        });
        ro('videoWidth', 0);
        ro('videoHeight', 0);

        // Live accessors (tick 360): they stick AND they reach the host. `v.muted = true` /
        // `v.volume = 0.3` are what a player's mute button and volume slider execute — the
        // attribute path never sees them. Published via __mediaProp; getters return the stored
        // value so read-back semantics are unchanged. playbackRate applies host-side since tick
        // 361 (scaled wall clock; audio mutes honestly at rate != 1 — no time-stretch yet).
        (function () {
          var live = { volume: 1, muted: false, playbackRate: 1 };
          var defineLive = function (name, coerce) {
            Object.defineProperty(el, name, {
              configurable: true,
              get: function () { return live[name]; },
              set: function (v) {
                live[name] = coerce(v);
                if (typeof __mediaProp === 'function' && el.__nodeId != null) {
                  __mediaProp(String(el.__nodeId), name, Number(live[name]));
                }
                // The change events every player's slider/rate-menu binds to repaint its
                // control. `playbackRate` fires `ratechange`; `volume` AND `muted` both fire
                // `volumechange` (the spec routes them to the same event).
                if (el.dispatchEvent) {
                  try {
                    el.dispatchEvent(new globalThis.Event(
                      name === 'playbackRate' ? 'ratechange' : 'volumechange'));
                  } catch (e) {}
                }
              }
            });
          };
          defineLive('volume', function (v) {
            var n = Number(v); if (n !== n) { n = 1; }
            return n < 0 ? 0 : (n > 1 ? 1 : n);
          });
          defineLive('muted', function (v) { return !!v; });
          defineLive('playbackRate', function (v) {
            var n = Number(v); return n === n ? n : 1;
          });
        })();
        // `currentTime` is NOT a plain data property, because it is the CLOCK the caption timeline
        // runs on. Storing the number and telling nobody is what made `cuechange` unreachable: a
        // page can only learn that the caption changed by being told, and the only thing that knows
        // is the write that moved the clock past a cue boundary.
        el.__currentTime = 0;
        Object.defineProperty(el, 'currentTime', {
          configurable: true,
          get: function () { return el.__currentTime; },
          set: function (v) {
            var n = Number(v);
            if (!isFinite(n)) { n = 0; }
            // Clamp into the seekable range: past the end lands on the end, negative on 0. A scrub
            // to 9999 on a 30s clip must not leave the clock in a place the media has no frames for.
            if (n < 0) { n = 0; }
            var dur = Number(el.duration);
            if (isFinite(dur) && dur > 0 && n > dur) { n = dur; }
            // A write to the SAME position is not a seek — players re-assign `currentTime` every
            // frame, and firing seeking/seeked on each would be a storm of events over a still clock.
            if (n === el.__currentTime) { return; }
            // ── THE SEEK (tick 522). `seeking` → reposition → `seeked`, the sequence every scrub
            // bar, chapter jump and resume-position write drives. A seek that lands before the end
            // clears `ended`, so the element is playable again from the new point.
            if (el.__ended && n < el.__currentTime) { el.__ended = false; }
            el.__seeking = true;
            if (el.dispatchEvent) { el.dispatchEvent(new globalThis.Event('seeking')); }
            el.__currentTime = n;
            // Tell the host to reposition its decoder (the same live-write channel volume/rate use).
            if (typeof __mediaProp === 'function' && el.__nodeId != null) {
              __mediaProp(String(el.__nodeId), 'currentTime', n);
            }
            if (el.__syncTextTracks) { el.__syncTextTracks(); }
            el.__seeking = false;
            if (el.dispatchEvent) {
              el.dispatchEvent(new globalThis.Event('seeked'));
              el.dispatchEvent(new globalThis.Event('timeupdate'));
            }
          }
        });
        // `fastSeek(t)` is the approximate seek (jump to the nearest keyframe, no exact-frame
        // wait). Here it shares the seek path — the distinction is a decoder optimisation, not a
        // JS-visible difference, and a player calling it must not throw.
        el.fastSeek = function (t) { el.currentTime = Number(t); };
        el.autoplay = el.autoplay || false; el.loop = el.loop || false;
        el.__ms = null;

        // ── `video.src = URL.createObjectURL(mediaSource)` — the MSE attachment handshake.
        //
        // This assignment is the ONLY moment the element learns which MediaSource it is playing,
        // and every player library performs it. Without an interception here the object URL is
        // stored as an ordinary attribute, the source stays 'closed', `sourceopen` never fires, and
        // the player waits on that event forever — a hang with nothing in the DOM to see.
        //
        // The reflected accessor is found lazily on the prototype chain rather than captured now,
        // because reflection installs `src` on the prototype and this runs per-element; looking it
        // up eagerly would depend on an install order that is not ours to rely on.
        var reflected = function() {
          var p = Object.getPrototypeOf(el);
          while (p) {
            var d = Object.getOwnPropertyDescriptor(p, 'src');
            if (d && (d.get || d.set)) { return d; }
            p = Object.getPrototypeOf(p);
          }
          return null;
        };
        Object.defineProperty(el, 'src', {
          configurable: true,
          get: function() {
            // An object URL is returned verbatim: it is already absolute and has no base to
            // resolve against, so round-tripping it through URL reflection would corrupt it.
            if (el.__objectSrc) { return el.__objectSrc; }
            var d = reflected();
            if (d && d.get) { return d.get.call(el); }
            return (el.getAttribute && el.getAttribute('src')) || '';
          },
          set: function(v) {
            var s = String(v);
            el.__objectSrc = s.indexOf('blob:') === 0 ? s : null;
            var d = reflected();
            if (d && d.set) { d.set.call(el, s); }
            else if (el.setAttribute) { el.setAttribute('src', s); }
            if (globalThis.__mseAttach) { globalThis.__mseAttach(el, s); }
          }
        });

        // `srcObject = mediaSource` — the newer attachment form, no object URL in between.
        Object.defineProperty(el, 'srcObject', {
          configurable: true,
          get: function() { return el.__ms; },
          set: function(v) {
            if (v && globalThis.MediaSource && v instanceof globalThis.MediaSource) {
              el.__ms = v; v.__element = el; v.__setReadyState('open');
            } else if (el.__ms) {
              var old = el.__ms; el.__ms = null; old.__element = null; old.__setReadyState('closed');
            }
          }
        });

        el.HAVE_NOTHING = 0; el.HAVE_METADATA = 1; el.HAVE_CURRENT_DATA = 2;
        el.HAVE_FUTURE_DATA = 3; el.HAVE_ENOUGH_DATA = 4;
        el.NETWORK_EMPTY = 0; el.NETWORK_IDLE = 1; el.NETWORK_LOADING = 2; el.NETWORK_NO_SOURCE = 3;

        // ── `canPlayType` — and as of tick 263, `''` for everything became the LIE.
        //
        // This answered `''` unconditionally, which was exactly right when nothing could decode.
        // Tick 263 wired the shell's media drive, so a plain `<video src="movie.mp4">` carrying
        // Constrained-Baseline H.264 now fetches, decodes and PLAYS on screen. Keeping the blanket
        // `''` means every site that politely feature-detects is told no about something that
        // works, hides its `<video>`, and shows the "your browser cannot play this" fallback over a
        // player that would have run. **An honest no becomes a lie the moment the answer changes,
        // and this file is the only place that knows.**
        //
        // The three answers are the spec's own, and the distinction is real rather than decorative:
        // `'probably'` means the codecs were NAMED and we have them; `'maybe'` means the container
        // is one we read but the codec string was absent, so it cannot be promised; `''` is no.
        // Answering `'probably'` to a bare `video/mp4` would be the same class of lie in reverse —
        // that container carries HEVC and High-profile H.264 too, and neither decodes here.
        el.canPlayType = function(type) {
          if (typeof type !== 'string' || type === '') { return ''; }
          var t = type.toLowerCase().replace(/\s+/g, '');
          // Anything we can name and cannot decode is refused UP FRONT, before the container is
          // even considered — an mp4 carrying HEVC is still an mp4.
          // av01 left OFF this refuse-list since tick 354, mp3 t363, flac/vorbis t364: they
          // genuinely play in the shell lane, and refusing them became the lie in reverse.
          // Opus stays: symphonia has no Opus decoder, so codecs="opus" is an honest no.
          if (/vp8|vp9|vp09|hev1|hvc1|theora|opus|ac-3/.test(t)) { return ''; }
          // ── WebM carrying AV1 (tick 634) — the one webm form that genuinely plays.
          //
          // `re_rav1d` decodes AV1 whatever container it arrived in, and t633's EBML reader now
          // supplies the sample table, so a <source> that NAMES av01 in a WebM is something this
          // tree renders (`G_MEDIA_WEBM_AV1` decodes real EBML samples to real 480x360 pictures).
          // Answering `''` to it was a false absence — and canPlayType is precisely what decides
          // which <source> a <video> selects, so it is the answer that gates playback in practice.
          //
          // **ONE rule, read rather than restated**: `__manukWebmCodecsDecodable` lives in mse.js
          // and `isTypeSupported` reads the same function. A second regex here is how the two
          // answers drift apart. The `typeof` guard is not decoration either — if mse.js somehow
          // did not install, falling through to the blanket `''` below is the honest degradation.
          //
          // The **bare** `video/webm` form stays `''` on the line below, unmoved from t633 and for
          // its reason: bare webm on the open web is overwhelmingly VP9+Opus, so 'maybe' would
          // steer a <video> onto a .webm <source> listed ahead of the .mp4 we can decode.
          if (/^video\/webm;/.test(t) && typeof globalThis.__manukWebmCodecsDecodable === 'function') {
            var wq = t.indexOf('codecs=');
            if (wq >= 0 && globalThis.__manukWebmCodecsDecodable(t.slice(wq + 7))) { return 'probably'; }
          }
          if (/webm|matroska|x-flv/.test(t)) { return ''; }
          // Raw audio streams (t363/364): mp3 and flac decode outright; an Ogg is 'probably'
          // only when it NAMES vorbis — a bare audio/ogg may be Opus, so the container being
          // readable earns exactly 'maybe' and no more.
          if (/^audio\/(mpeg|mp3|flac|x-flac|wav|x-wav|wave)($|;)/.test(t)) { return 'probably'; }
          if (/^audio\/ogg/.test(t)) {
            if (t.indexOf('codecs=') === -1) { return 'maybe'; }
            return /vorbis/.test(t) ? 'probably' : '';
          }
          if (/ogg/.test(t)) { return ''; }
          if (!/^(video|audio)\/mp4/.test(t)) { return ''; }
          if (t.indexOf('codecs=') === -1) { return 'maybe'; }
          // `avc1.42xxxx` is Constrained Baseline — the ONLY profile openh264 decodes here. The
          // profile lives in the two hex digits after the dot, and 42 is the one that plays;
          // `avc1.4d`/`avc1.64` (Main/High) are most of the real web and are refused.
          var ok = true;
          // W7.H8.d: Main/High are playable exactly when the confined OS decoder is bound.
          var osdec = typeof globalThis.__mseOsDecoder === 'function' && globalThis.__mseOsDecoder();
          if (/avc1\./.test(t) && !/avc1\.42/.test(t) && !(osdec && /avc1\.(4d|64)/.test(t))) { ok = false; }
          if (/mp4a\./.test(t) && !/mp4a\.40/.test(t)) { ok = false; }
          return ok ? 'probably' : '';
        };

        // `play()` returned a REJECTED promise, which was honest for the same window and is now
        // the same lie: the shell autoplays a decoded `<video>`, so a page whose play button
        // awaits this promise lands in its own catch branch while the video plays behind it.
        // Resolves, and flips `paused` — the property every player reads back to paint its button.
        el.play = function() {
          // Replaying from the end restarts at 0 (HTML §"If playback has ended... seek to 0").
          if (el.__ended) { el.__ended = false; el.__currentTime = 0; }
          var wasPaused = el.paused;
          el.paused = false;
          // `play` announces intent; `playing` announces that playback is actually running.
          // Both fire only on the paused→playing edge, because a player that calls play() on an
          // already-running element must not see a second pair.
          if (wasPaused && el.dispatchEvent) {
            el.dispatchEvent(new globalThis.Event('play'));
            el.dispatchEvent(new globalThis.Event('playing'));
          }
          return Promise.resolve();
        };
        el.pause = function() {
          if (!el.paused) {
            el.paused = true;
            if (el.dispatchEvent) { el.dispatchEvent(new globalThis.Event('pause')); }
          }
        };
        el.load  = function() {};

        // ── THE PLAYBACK CLOCK — `currentTime` advances, `timeupdate`/`ended` fire.
        //
        // `play()` above flips `paused` but nothing moved the clock: `currentTime` sat at 0, so
        // `timeupdate` (the single most-bound media event — progress bars, "% watched" analytics,
        // synchronized transcripts, ad-insertion points, chapter markers all listen on it) never
        // fired, and `ended` (playlist advance, autoplay-next, loop restart) never arrived. A
        // `<video autoplay>` looked like it was playing and reported a frozen timeline.
        //
        // **The clock is HOST-DRIVEN, not self-pumping, and that is deliberate.** The audio device
        // clock is the master when there is an audio track and the wall clock otherwise (MEDIA.md
        // trap #9); both live in the shell, which owns the real frame timer and a bounded render
        // budget. A self-rescheduling `setTimeout` pump would spin forever on the commonest web
        // video of all — the muted `autoplay loop` background clip — because `loop` has no natural
        // stop. So the host calls `__mediaAdvance(nodeId, elapsedSeconds)` each frame with the real
        // elapsed time, and this element only moves when told. In headless tests the gate is the
        // host, driving the same entry point.
        el.__advance = function (delta) {
          delta = Number(delta);
          if (!isFinite(delta) || delta <= 0) { return; }
          if (el.paused || el.__ended) { return; }
          var rate = Number(el.playbackRate); if (!(rate > 0)) { rate = 1; }
          var from = el.__currentTime;        // the span [from, new] is what just got PLAYED
          var t = from + delta * rate;
          var dur = Number(el.duration);
          var known = isFinite(dur) && dur > 0;
          if (known && t >= dur) {
            if (el.loop) {
              // Wrap to the start and keep running — a looping clip never ends.
              el.__addPlayed(from, dur);       // the tail up to the end was played before the wrap
              el.__currentTime = 0;
              if (el.__syncTextTracks) { el.__syncTextTracks(); }
              if (el.dispatchEvent) { el.dispatchEvent(new globalThis.Event('timeupdate')); }
              return;
            }
            el.__addPlayed(from, dur);
            el.__currentTime = dur;
            el.paused = true;      // the property, NOT pause(): `ended` fires, `pause` must not
            el.__ended = true;
            if (el.__syncTextTracks) { el.__syncTextTracks(); }
            if (el.dispatchEvent) {
              el.dispatchEvent(new globalThis.Event('timeupdate'));
              el.dispatchEvent(new globalThis.Event('ended'));
            }
            return;
          }
          el.__addPlayed(from, t);
          el.__currentTime = t;               // private: the caption sync is called explicitly below
          if (el.__syncTextTracks) { el.__syncTextTracks(); }
          if (el.dispatchEvent) { el.dispatchEvent(new globalThis.Event('timeupdate')); }
        };
        // ── TEXT TRACKS — a REAL TextTrack, because this is the API captions actually arrive
        //    through on streaming sites.
        //
        // hls.js and dash.js ship their OWN WebVTT parsers and call `addTextTrack` + `addCue`,
        // because a segmented stream carries captions inside the media segments rather than as a
        // separate file. So `<track src>` is not the path that matters for the sites this track is
        // aimed at — this is.
        //
        // The stub returned `{cues: [], activeCues: [], mode: 'disabled'}`: an object that accepts
        // every call, reports success, and holds nothing. A player added 900 cues to it and
        // rendered none.
        // `VTTCue` — what hls.js/dash.js construct before calling `addCue`. Absent, it was a
        // ReferenceError inside the player's own caption path, which is a throw rather than a
        // missing feature: the player stops, and whatever it had not yet done stays undone.
        if (typeof globalThis.VTTCue === 'undefined') {
          globalThis.VTTCue = function (startTime, endTime, text) {
            this.startTime = Number(startTime) || 0;
            this.endTime = Number(endTime) || 0;
            this.text = String(text === undefined ? '' : text);
            this.id = '';
            this.track = null;
            // Cue settings are accepted and inert — see the residue note in the journal. Accepting
            // them matters: a player that sets `cue.line = -3` must not throw.
            this.line = 'auto'; this.position = 'auto'; this.size = 100;
            this.align = 'center'; this.vertical = ''; this.snapToLines = true;
          };
          // Players feature-detect `TextTrackCue` before `VTTCue`.
          globalThis.TextTrackCue = globalThis.TextTrackCue || globalThis.VTTCue;
        }

        el.__textTracks = el.__textTracks || [];

        // ── THE CAPTION TIMELINE — `cuechange`, which is the ONLY way a caption ever reaches a
        //    screen.
        //
        // `activeCues` alone is a POLL-ONLY surface, and nothing polls it. Every caption renderer
        // there is — the players' own overlays, and the `<track>` UI — is
        // `track.addEventListener('cuechange', render)`. So a track that answers `activeCues`
        // correctly and never fires is a track whose captions are computed and never shown: the
        // same shape as the inert object tick 256 replaced, one layer further along.
        //
        // The event fires on CHANGE, not on every clock write. A player writes `currentTime` on
        // every frame; a listener that re-renders its caption node each time is a DOM write per
        // frame for a line of text that did not change.
        var sameCues = function (a, b) {
          if (a.length !== b.length) { return false; }
          // Identity, position by position — NOT length. Seeking from one single-cue line straight
          // to another is the common case (a click on the transcript), both sets are length 1, and
          // a length comparison reports "no change" while the viewer sits on the previous line.
          for (var i = 0; i < a.length; i++) { if (a[i] !== b[i]) { return false; } }
          return true;
        };
        el.__syncTextTracks = function () {
          var tracks = el.__textTracks || [];
          var changed = false;
          for (var i = 0; i < tracks.length; i++) {
            var tr = tracks[i];
            var now = tr.activeCues;
            if (sameCues(now, tr.__lastActive || [])) { continue; }
            tr.__lastActive = now;
            changed = true;
            tr.__fire('cuechange');
          }
          if (changed) { el.__publishCues(); }
        };

        // Hand the on-screen cue set to the UA's own caption overlay (the painter, in Rust).
        //
        // Only 'showing' tracks paint. `activeCues` deliberately answers for 'hidden' tracks too —
        // a hidden track is one whose cues are live and whose `cuechange` still fires, so a page's
        // own renderer keeps working — but 'hidden' means EXACTLY "do not display this", and it is
        // the mode a player sets when it draws captions itself. Painting them would double every
        // caption on every site that has a player.
        el.__publishCues = function () {
          if (el.__nodeId == null || !globalThis.__setActiveCues) { return; }
          var out = [];
          var tracks = el.__textTracks || [];
          for (var i = 0; i < tracks.length; i++) {
            var tr = tracks[i];
            if (tr.mode !== 'showing') { continue; }
            var act = tr.activeCues;
            for (var j = 0; j < act.length; j++) {
              var c = act[j];
              // `VTTCue.line` carries THREE distinct things in one property, and each has to come
              // apart correctly: 'auto', a bare number (a LINE COUNT, possibly negative), or a
              // '%'-suffixed string (a percentage of the box). `Number('10%')` is NaN and
              // `parseFloat` on a line count silently loses the distinction, so neither alone will
              // do. Getting this wrong is invisible for `line:0` — which reads the same either way
              // — and wrong for every other value.
              var ln = c.line, lnPct = false, lnVal = null;
              if (ln !== 'auto' && ln != null) {
                if (typeof ln === 'string' && ln.charAt(ln.length - 1) === '%') {
                  lnPct = true; lnVal = parseFloat(ln);
                } else {
                  lnVal = Number(ln);
                }
                if (!isFinite(lnVal)) { lnVal = null; lnPct = false; }
              }
              out.push({
                text: String(c.text == null ? '' : c.text),
                // 'auto' is the string the VTTCue API uses for what the parser calls null, and it
                // must reach the renderer as null — `line: 0` is the top of the frame, `auto` is
                // the bottom, so collapsing one into the other inverts the picture.
                line: lnVal,
                linePct: lnPct,
                position: c.position === 'auto' || c.position == null ? null : Number(c.position),
                size: c.size == null ? 100 : Number(c.size),
                align: String(c.align || 'center'),
                vertical: String(c.vertical || '')
              });
            }
          }
          try { globalThis.__setActiveCues(String(el.__nodeId), JSON.stringify(out)); } catch (e) {}
        };

        el.addTextTrack = function (kind, label, language) {
          var track = {
            kind: kind || 'subtitles',
            label: label || '',
            language: language || '',
            id: '',
            // **`disabled` is the spec default, and it is how "captions off" is represented.**
            // Every player sets `mode = 'showing'` as a deliberate separate step for exactly this
            // reason; a track that served cues regardless of mode would render subtitles the user
            // turned off.
            __mode: 'disabled',
            cues: [],
            __lastActive: [],
            __listeners: [],
            oncuechange: null,
            addCue: function (cue) {
              if (!cue) { return; }
              cue.track = this;
              this.cues.push(cue);
              // Start order, so the caption a viewer sees first is first.
              this.cues.sort(function (a, b) { return a.startTime - b.startTime; });
              // A cue appended over the CURRENT time is on screen the moment it lands — this is the
              // normal case for a live/segmented stream, where cues arrive while the clock runs.
              el.__syncTextTracks();
            },
            removeCue: function (cue) {
              var i = this.cues.indexOf(cue);
              if (i >= 0) { this.cues.splice(i, 1); el.__syncTextTracks(); }
            },
            addEventListener: function (type, fn) {
              if (typeof fn === 'function') { this.__listeners.push({ type: String(type), fn: fn }); }
            },
            removeEventListener: function (type, fn) {
              for (var i = 0; i < this.__listeners.length; i++) {
                if (this.__listeners[i].type === String(type) && this.__listeners[i].fn === fn) {
                  this.__listeners.splice(i, 1); return;
                }
              }
            },
            __fire: function (type) {
              var ev = { type: type, target: this, currentTarget: this, bubbles: false, cancelable: false };
              var on = this['on' + type];
              if (typeof on === 'function') { on.call(this, ev); }
              // A copy, because a listener that removes itself while we iterate must not make the
              // loop skip its neighbour.
              var ls = this.__listeners.slice();
              for (var i = 0; i < ls.length; i++) {
                if (ls[i].type === type) { ls[i].fn.call(this, ev); }
              }
            }
          };
          // `mode` is an accessor for the same reason `currentTime` is: turning captions ON is a
          // state change the renderer must be told about. `mode = 'showing'` with a cue already
          // under the playhead means a caption is now on screen, and the listener that draws it has
          // no other moment to learn that.
          Object.defineProperty(track, 'mode', {
            configurable: true,
            get: function () { return this.__mode; },
            set: function (v) {
              var m = String(v);
              if (m !== 'disabled' && m !== 'hidden' && m !== 'showing') { return; }
              this.__mode = m;
              el.__syncTextTracks();
              // ...and publish REGARDLESS of whether the active set changed. Flipping 'showing' to
              // 'hidden' leaves `activeCues` identical — a hidden track's cues are still live — so
              // `__syncTextTracks` correctly sees no change and fires nothing, and the overlay
              // would keep painting a caption the user just turned off.
              if (el.__publishCues) { el.__publishCues(); }
            }
          });
          Object.defineProperty(track, 'activeCues', {
            configurable: true,
            get: function () {
              // A disabled track has no active cues — that IS "off".
              if (this.mode === 'disabled') { return []; }
              var t = el.currentTime || 0;
              // A LIST: cues overlap (two speakers at once, a label held across lines). Answering
              // this plural question in the singular drops the second speaker for the whole
              // overlap. Half-open [start, end) so back-to-back cues never both render.
              return this.cues.filter(function (c) {
                return t >= c.startTime && t < c.endTime;
              });
            }
          });
          el.__textTracks.push(track);
          return track;
        };
        // ── `<track src>` — the way captions arrive on a plain `<video>`, with no player library.
        //
        // Ticks 255-257 built the parser, the TextTrack and the cuechange timeline, and left them
        // with NO PATH BETWEEN THEM: the parser had no caller outside its own unit tests, and the
        // only cues a page could hold were ones its own JavaScript constructed. That covers the
        // adaptive players and covers nothing else — a news clip, a course video, a documentation
        // screencast all ship `<track src="subs.vtt">` and no JS at all, and got nothing.
        //
        // The fetch goes through the page's OWN `fetch()` rather than a new host path, so it
        // inherits the one set of rules that already exist here: base-URL resolution, the host
        // pump, and whatever the network layer decides.
        el.__loadTracks = function () {
          var kids = el.children || [];
          for (var i = 0; i < kids.length; i++) {
            (function (te) {
              if (!te || te.tagName !== 'TRACK' || te.__loading) { return; }
              var src = te.getAttribute && te.getAttribute('src');
              if (!src) { return; }
              te.__loading = true;
              // NONE(0) -> LOADING(1) -> LOADED(2) / ERROR(3), the values a page reads to decide
              // whether to show its caption button yet.
              te.readyState = 1;
              var track = el.addTextTrack(
                te.getAttribute('kind') || 'subtitles',
                te.getAttribute('label') || '',
                te.getAttribute('srclang') || ''
              );
              te.track = track;
              // `default` is the author saying "on unless the user says otherwise". It is the ONLY
              // way a plain `<video>` ever shows a caption, because there is no script to set
              // `mode` and our chrome has no captions button — without honouring it, every
              // `<track default>` on the web renders exactly nothing.
              if (te.hasAttribute && te.hasAttribute('default')) { track.mode = 'showing'; }

              var fail = function () {
                te.readyState = 3;
                if (typeof te.onerror === 'function') { te.onerror({ type: 'error', target: te }); }
              };
              try {
                globalThis.fetch(src).then(function (r) {
                  if (!r || !r.ok) { fail(); return; }
                  return r.text().then(function (body) {
                    // The REAL parser, not a second one written in JS. A file that is not WebVTT
                    // reports rather than throws — an .srt renamed, or an HTML error page served
                    // with a 200, is a track that fails to load, not a page that dies.
                    var res = JSON.parse(globalThis.__parseVtt(body));
                    if (!res.ok) { fail(); return; }
                    for (var c = 0; c < res.cues.length; c++) {
                      var cue = new globalThis.VTTCue(res.cues[c].start, res.cues[c].end, res.cues[c].text);
                      cue.id = res.cues[c].id || '';
                      // The PLACEMENT half. A player's overlay reads exactly these to position the
                      // caption; leaving them at their defaults puts every cue bottom-centre, which
                      // is the one place an author who set `line:0` was deliberately avoiding.
                      // `null` means `auto` and must stay the string 'auto', not become 0 — `line:0`
                      // is the TOP of the frame and `auto` is the bottom.
                      var sp = res.cues[c];
                      cue.vertical = sp.vertical || '';
                      cue.line = (sp.line === null) ? 'auto' : (sp.linePct ? sp.line + '%' : sp.line);
                      cue.position = (sp.position === null) ? 'auto' : sp.position;
                      cue.size = sp.size;
                      cue.align = sp.align;
                      track.addCue(cue);
                    }
                    te.readyState = 2;
                    if (typeof te.onload === 'function') { te.onload({ type: 'load', target: te }); }
                  });
                }).catch(fail);
              } catch (e) { fail(); }
            })(kids[i]);
          }
        };

        el.requestPictureInPicture = function() {
          return Promise.reject(new DOMException('picture-in-picture is not supported', 'NotSupportedError'));
        };
        return el;
      };

      // ── `__mediaAdvance(nodeId, elapsedSeconds)` — the ONE host entry into the playback clock.
      //
      // The shell's frame loop (which holds the real audio/wall clock) calls this per frame with
      // the seconds elapsed since the last; it looks the element up by node id and drives its
      // `__advance`. A single, node-addressed entry point (mirroring `__mediaProp`/`__msePublish`)
      // so the host and the headless gate exercise byte-for-byte the same path. A node that is not
      // a reflected media element, or has never been through `__manukMedia`, is a silent no-op —
      // the host must never crash on a stale id.
      globalThis.__mediaAdvance = function (nodeId, elapsedSeconds) {
        var map = globalThis.__nodes;
        var el = map && map[nodeId];
        if (el && typeof el.__advance === 'function') { el.__advance(elapsedSeconds); }
      };

      // NO BRIDGES ANY MORE — and removing them is not tidying, it is required.
      //
      // `bridge()` defined an accessor on the prototype that forwarded to the INSTANCE's own property
      // descriptor. It existed precisely BECAUSE the members were own-properties of every element. They
      // are not any more — they live on the real prototype chain. A forwarding accessor left in place
      // would sit in FRONT of the real one, look for an own property that no longer exists, and return
      // `undefined` for every DOM read on the page.
      // `instanceof Document` must recognise EVERY document — the main one, an `<iframe>`'s, and one from
      // `DOMImplementation.createHTMLDocument()`/`createDocument()` — not just the singleton `document`.
      // A Document node has nodeType 9; the old `o === document` predicate made `createHTMLDocument()
      // instanceof Document` false, which is the FIRST assertion in `DOMImplementation-createHTMLDocument`.
      iface('Document', function(o){ return !!o && o.nodeType === 9; });
      // `XMLDocument` — a Document subclass, and its ABSENCE was the loud failure: a test that says
      // `doc instanceof XMLDocument` does not fail that assertion when the global is missing, it
      // throws `XMLDocument is not defined` and takes **the rest of the file** with it.
      //
      // ⚠ The narrow predicate is the point, and it is easy to get backwards. Only
      // `DOMImplementation.createDocument()` produces an XMLDocument; **`DOMParser.parseFromString`
      // does NOT**, whatever type it was given — `DOMParser-parseFromString-xml` asserts
      // `assert_false(doc instanceof XMLDocument)` for all four XML types. So this cannot key off
      // `contentType`; it keys off the flag `createDocument` sets, and nothing else sets.
      iface('XMLDocument', function(o){ return !!o && o.nodeType === 9 && !!o.__isXMLDocument; });
      iface('Window', function(o){ return o === globalThis; });

      iface('HTMLIFrameElement',   tagIs('IFRAME'));
      iface('HTMLInputElement',    tagIs('INPUT'));
      iface('HTMLTextAreaElement', tagIs('TEXTAREA'));
      iface('HTMLSelectElement',   tagIs('SELECT'));
      iface('HTMLOptionElement',   tagIs('OPTION'));
      iface('HTMLButtonElement',   tagIs('BUTTON'));
      iface('HTMLAnchorElement',   tagIs('A'));
      iface('HTMLImageElement',    tagIs('IMG'));
      iface('HTMLFormElement',     tagIs('FORM'));
      iface('HTMLCanvasElement',   tagIs('CANVAS'));
      iface('HTMLScriptElement',   tagIs('SCRIPT'));
      // **`HTMLScriptElement.supports(type)` — the STATIC feature-detect, and its absence is a THROW.**
      //
      // A page asks this before choosing how to load its own code: `HTMLScriptElement.supports('module')`
      // decides between an ES-module bundle and a classic fallback, and `supports('importmap')` decides
      // whether to emit a map or ship a resolver. Calling a static that does not exist is
      // `TypeError: HTMLScriptElement.supports is not a function` — so the page does not fall back, it
      // DIES at the feature-detect, which is the worst possible outcome for a call whose entire purpose
      // is to let a page degrade. Third rung of `www.welt.de`'s chain, after t612's `innerText` setter
      // and t613's XHR EventTarget.
      //
      // The answers are ours to give truthfully rather than optimistically, and each is checkable:
      // classic scripts run, ES modules run with a real resolve hook and cycle-safe graph walk (t512-516),
      // and import maps land there too. `speculationrules` is a prefetch hint we do not implement, and
      // answering `false` is how a page knows to do its own prefetching — a wrong `true` here is the
      // honest-answer trap in its purest form, since the caller is ASKING to be told no.
      if (typeof globalThis.HTMLScriptElement === 'function' &&
          typeof globalThis.HTMLScriptElement.supports !== 'function') {
        globalThis.HTMLScriptElement.supports = function (type) {
          switch (String(type)) {
            case 'classic':   return true;
            case 'module':    return true;
            case 'importmap': return true;
            default:          return false;   // speculationrules, and anything later
          }
        };
      }
      iface('HTMLStyleElement',    tagIs('STYLE'));
      iface('HTMLLinkElement',     tagIs('LINK'));
      iface('HTMLTemplateElement', tagIs('TEMPLATE'));
      iface('HTMLDialogElement',   tagIs('DIALOG'));
      iface('HTMLDivElement',      tagIs('DIV'));
      iface('HTMLSpanElement',     tagIs('SPAN'));
      // The structural elements a created document is made of — `DOMImplementation-createHTMLDocument`
      // asserts `documentElement instanceof HTMLHtmlElement`, `head instanceof HTMLHeadElement`, etc.
      iface('HTMLHtmlElement',     tagIs('HTML'));
      iface('HTMLHeadElement',     tagIs('HEAD'));
      iface('HTMLBodyElement',     tagIs('BODY'));
      iface('HTMLTitleElement',    tagIs('TITLE'));

      // ── **THE REST OF THE INTERFACE-OBJECT SURFACE. A MISSING ONE IS A `ReferenceError`, AND A
      //    `ReferenceError` KILLS THE FRAME THAT READ IT — IT DOES NOT DEGRADE.**
      //
      // The 21 interfaces above were added one at a time, each by the test that happened to need it.
      // That is a list shaped by *this loop's attention*, not by the platform — and a probe of the 183
      // interface objects a browser exposes found **63 of them simply absent** here.
      //
      // MEASURED, and it is the reason this is a capability tick and not tidying. `www.welt.de` (a
      // top-1k HEAD site in the certification corpus) scored **0.0% coverage — 3,242 of 3,243 elements
      // missing**, and the console said exactly why:
      //
      //     ReferenceError: HTMLMetaElement is not defined
      //     ReferenceError: Navigator is not defined
      //     Failed to load website due to adblock: Loader aborted: HTMLMetaElement is not defined
      //
      // The site's loader probes interface objects, the probe threw, and the site concluded it was
      // being **ad-blocked** and aborted its own boot. So the page did not render badly — it rendered
      // *nothing*, and the cause was one absent global. This is the `undefined`-from-a-platform-read
      // class this project has now booked repeatedly: the absence is not a gap the page routes around,
      // it is a throw that takes the caller's whole frame with it.
      //
      // **THE RULE FOR WHAT GOES IN THIS LIST, and it is the honest-negative law applied to identity:**
      // an interface object is defined **iff the thing it names exists in this engine.** Every entry
      // below is backed by a real capability (the elements exist; `navigator`, `localStorage`,
      // `performance`, `customElements`, `crypto.subtle`, `document.implementation` and the 2D context
      // were each probed present before their name was added). `OffscreenCanvas` is deliberately NOT
      // here — `getContext` has no offscreen tier, so its absence is TRUE and a page's
      // `'OffscreenCanvas' in window` must keep getting the right answer. `G_IFACE_SURFACE` asserts
      // that absence, so a later tick cannot quietly make this list a claim instead of a fact.
      var tagIn = function () {
        var set = Object.create(null);
        var tags = [];
        for (var i = 0; i < arguments.length; i++) { set[arguments[i]] = 1; tags.push(arguments[i]); }
        var f = function (o) { return isEl(o) && !!set[o.tagName]; };
        f.__tags = tags;   // ONE interface over several tags — `<td>`/`<th>` are both HTMLTableCellElement
        return f;
      };

      // Document metadata + the sectioning/grouping elements every server-rendered page is built from.
      iface('HTMLMetaElement',     tagIs('META'));
      iface('HTMLBaseElement',     tagIs('BASE'));
      iface('HTMLParagraphElement', tagIs('P'));
      iface('HTMLHeadingElement',  tagIn('H1','H2','H3','H4','H5','H6'));
      iface('HTMLUListElement',    tagIs('UL'));
      iface('HTMLOListElement',    tagIs('OL'));
      iface('HTMLLIElement',       tagIs('LI'));
      iface('HTMLDListElement',    tagIs('DL'));
      iface('HTMLPreElement',      tagIn('PRE','LISTING','XMP'));
      // `<cite>` is NOT in here: the spec gives it plain `HTMLElement`, and only `<blockquote>`/`<q>`
      // are `HTMLQuoteElement`. An over-broad predicate is a wrong answer, not a generous one.
      iface('HTMLQuoteElement',    tagIn('BLOCKQUOTE','Q'));
      iface('HTMLModElement',      tagIn('INS','DEL'));
      iface('HTMLBRElement',       tagIs('BR'));
      iface('HTMLHRElement',       tagIs('HR'));
      iface('HTMLTimeElement',     tagIs('TIME'));
      iface('HTMLDataElement',     tagIs('DATA'));
      iface('HTMLMenuElement',     tagIs('MENU'));
      iface('HTMLDetailsElement',  tagIs('DETAILS'));

      // Tables — `HTMLTableCellElement` is ONE interface over two tags (`<td>`/`<th>`) and
      // `HTMLTableSectionElement` over three, which is why the single-tag helper cannot express them.
      iface('HTMLTableRowElement',     tagIs('TR'));
      iface('HTMLTableCellElement',    tagIn('TD','TH'));
      iface('HTMLTableSectionElement', tagIn('THEAD','TBODY','TFOOT'));
      iface('HTMLTableColElement',     tagIn('COL','COLGROUP'));
      iface('HTMLTableCaptionElement', tagIs('CAPTION'));

      // Forms — the half of the form surface the 21-entry list happened to miss. A form library that
      // narrows a control with `instanceof HTMLFieldSetElement` used to throw rather than narrow.
      iface('HTMLFieldSetElement', tagIs('FIELDSET'));
      iface('HTMLLegendElement',   tagIs('LEGEND'));
      iface('HTMLOptGroupElement', tagIs('OPTGROUP'));
      iface('HTMLDataListElement', tagIs('DATALIST'));
      iface('HTMLOutputElement',   tagIs('OUTPUT'));
      iface('HTMLProgressElement', tagIs('PROGRESS'));
      iface('HTMLMeterElement',    tagIs('METER'));

      // Embedded content + image maps.
      iface('HTMLEmbedElement',    tagIs('EMBED'));
      iface('HTMLObjectElement',   tagIs('OBJECT'));
      iface('HTMLTrackElement',    tagIs('TRACK'));
      iface('HTMLMapElement',      tagIs('MAP'));
      iface('HTMLAreaElement',     tagIs('AREA'));

      // The obsolete-but-still-parsed set. They are in the spec *because the web still contains them*,
      // and a page that touches one must not die for it.
      iface('HTMLFrameElement',     tagIs('FRAME'));
      iface('HTMLFrameSetElement',  tagIs('FRAMESET'));
      iface('HTMLMarqueeElement',   tagIs('MARQUEE'));
      iface('HTMLFontElement',      tagIs('FONT'));
      iface('HTMLParamElement',     tagIs('PARAM'));
      iface('HTMLDirectoryElement', tagIs('DIR'));

      // `HTMLUnknownElement` — the interface of an element the HTML spec does NOT define, which is
      // what `document.createElement('my-thing')` produces before any custom-element upgrade. The
      // predicate needs the known-tag set to answer "unknown", so it is derived from the tags named
      // above plus the ones the earlier block covers; anything else in the HTML namespace is unknown.
      var KNOWN_HTML_TAGS = ('HTML,HEAD,BODY,TITLE,BASE,META,LINK,STYLE,SCRIPT,NOSCRIPT,TEMPLATE,SLOT,'
        + 'DIV,SPAN,P,H1,H2,H3,H4,H5,H6,UL,OL,LI,DL,DT,DD,PRE,LISTING,XMP,BLOCKQUOTE,Q,CITE,INS,DEL,'
        + 'BR,HR,TIME,DATA,MENU,DETAILS,SUMMARY,DIALOG,FIGURE,FIGCAPTION,MAIN,SECTION,ARTICLE,ASIDE,'
        + 'HEADER,FOOTER,NAV,ADDRESS,HGROUP,SEARCH,A,EM,STRONG,SMALL,S,B,I,U,MARK,RUBY,RT,RP,BDI,BDO,'
        + 'WBR,SUB,SUP,CODE,KBD,SAMP,VAR,ABBR,DFN,TABLE,TR,TD,TH,THEAD,TBODY,TFOOT,COL,COLGROUP,'
        + 'CAPTION,FORM,INPUT,BUTTON,SELECT,OPTION,OPTGROUP,TEXTAREA,LABEL,FIELDSET,LEGEND,DATALIST,'
        + 'OUTPUT,PROGRESS,METER,IMG,PICTURE,SOURCE,VIDEO,AUDIO,TRACK,CANVAS,IFRAME,EMBED,OBJECT,'
        + 'AREA,MAP,FRAME,FRAMESET,MARQUEE,FONT,PARAM,DIR,CENTER,BIG,STRIKE,TT,NOBR,ACRONYM,BASEFONT'
      ).split(',');
      var KNOWN_SET = Object.create(null);
      KNOWN_HTML_TAGS.forEach(function (t) { KNOWN_SET[t] = 1; });
      iface('HTMLUnknownElement', function (o) {
        // A custom element (a name containing `-`) is an `HTMLElement`, NOT an `HTMLUnknownElement` —
        // getting that backwards is the one way this predicate can be actively wrong.
        return isEl(o) && !KNOWN_SET[o.tagName] && o.tagName.indexOf('-') === -1;
      });

      // ── Non-element platform interfaces. Each predicate is IDENTITY against the singleton it names,
      // which is exact — these objects have exactly one instance per global.
      iface('Navigator',              function (o) { return !!o && o === globalThis.navigator; });
      iface('Performance',            function (o) { return !!o && o === globalThis.performance; });
      iface('CustomElementRegistry',  function (o) { return !!o && o === globalThis.customElements; });
      iface('Crypto',                 function (o) { return !!o && o === globalThis.crypto; });
      iface('SubtleCrypto',           function (o) {
        return !!o && !!globalThis.crypto && o === globalThis.crypto.subtle;
      });
      // `Storage` has TWO instances, and `localStorage instanceof Storage` is how a page tells a real
      // storage object from a polyfilled `{}` before trusting it with a quota check.
      iface('Storage', function (o) {
        return !!o && (o === globalThis.localStorage || o === globalThis.sessionStorage);
      });
      // `DOMImplementation` is per-document, so identity against the main document's would be wrong for
      // an iframe's. Duck-typed on the two methods only it has.
      iface('DOMImplementation', function (o) {
        return !!o && typeof o.createHTMLDocument === 'function'
                   && typeof o.createDocumentType === 'function';
      });
      // `ProcessingInstruction` completes the `CharacterData` family — `Text` (3) and `Comment` (8)
      // are already here, and a PI is nodeType 7. It gets the REAL Node prototype, like its siblings.
      REAL.ProcessingInstruction = globalThis.__protoNode;
      iface('ProcessingInstruction', function (o) { return !!o && o.nodeType === 7; });
      // `XMLHttpRequestEventTarget` is XHR's WebIDL base. Every `XMLHttpRequest` is one; nothing else
      // in this engine is, so deferring to XHR's own answer is exact.
      iface('XMLHttpRequestEventTarget', function (o) {
        try { return !!o && o instanceof globalThis.XMLHttpRequest; } catch (e) { return false; }
      });
      // The 2D context family. Canvas 2D genuinely rasterizes here (G_CANVAS), so naming its interfaces
      // is a true statement. ⚠ Their `.prototype` is NOT in a context's chain — `getContext` builds a
      // fresh object with own methods — so patching `CanvasRenderingContext2D.prototype.fillText` is
      // accepted and inert. That is a REAL residual gap and it is named in the gate, not papered over.
      iface('CanvasRenderingContext2D', function (o) {
        return !!o && typeof o === 'object' && !!o.canvas && typeof o.fillRect === 'function';
      });
      iface('CanvasGradient', function (o) { return !!o && typeof o.addColorStop === 'function'; });
      iface('CanvasPattern',  function (o) { return !!o && !!o.__pattern; });
      // SVG's `path` — the one SVG element interface the earlier list reached for and missed. SVG
      // tag names are case-sensitive and stay lowercase, unlike HTML's.
      iface('SVGPathElement', tagIs('path'));

      // ── **THE REST OF THE SVG ELEMENT FAMILY.** `SVGPathElement` was added alone at t608 because
      // one page reached for it; a re-measure of 262 platform globals found the other seven still
      // absent. Charting libraries (D3, Chart.js, Highcharts) build these tags and then narrow on
      // them by name — and an absent name is a `ReferenceError`, which removes the chart rather than
      // degrading it. SVG tag names are case-sensitive and stay lowercase, unlike HTML's.
      var __svgTag = { g: 'SVGGElement', rect: 'SVGRectElement', circle: 'SVGCircleElement',
                       use: 'SVGUseElement', text: 'SVGTextElement', image: 'SVGImageElement',
                       // W7.H1.b: crates.io's SvelteKit bundle names `SVGAElement` at hydrate time
                       // (a bare ReferenceError left the page blank with no visible boot error).
                       // These are real SVG tags the engine parses and paints, so the predicates are
                       // truthful, not inert.
                       a: 'SVGAElement', ellipse: 'SVGEllipseElement', line: 'SVGLineElement',
                       polyline: 'SVGPolylineElement', polygon: 'SVGPolygonElement',
                       defs: 'SVGDefsElement', symbol: 'SVGSymbolElement',
                       clipPath: 'SVGClipPathElement', mask: 'SVGMaskElement',
                       pattern: 'SVGPatternElement', linearGradient: 'SVGLinearGradientElement',
                       radialGradient: 'SVGRadialGradientElement', stop: 'SVGStopElement',
                       tspan: 'SVGTSpanElement', foreignObject: 'SVGForeignObjectElement' };
      Object.keys(__svgTag).forEach(function (t) {
        iface(__svgTag[t], tagIs(t));
      });
      // `SVGGeometryElement` is the WebIDL base of the shape elements — every one of them is one.
      var __svgGeom = { path: 1, rect: 1, circle: 1, ellipse: 1, line: 1, polyline: 1, polygon: 1 };
      iface('SVGGeometryElement', function (o) { return isEl(o) && __svgGeom[o.tagName] === 1; });

      // ── **THE CSSOM RULE FAMILY, AND HERE `false` IS NOT THE TRUTH.**
      //
      // The inert-stub doctrine rests on `x instanceof FileList` answering `false` *correctly* —
      // nothing here is a `FileList`. That reasoning does NOT transfer to the rule interfaces: we
      // genuinely produce `@media` and `@keyframes` rules, so an inert `CSSMediaRule` would answer
      // `false` about an object that IS one. Every CSS-in-JS runtime (styled-components, Emotion,
      // Lit, JSS) walks `sheet.cssRules` and narrows by `instanceof` or by `rule.type` — a wrong
      // `false` sends it down the "this browser has no media rules" branch with the rules right
      // there. So these get real predicates over what `__ruleOf` actually builds.
      var __isRule = function (o) {
        return !!o && typeof o === 'object' && typeof o.type === 'number'
               && typeof o.cssText === 'string';
      };
      var __atRule = function (kw) {
        return function (o) { return __isRule(o) && new RegExp('^@' + kw + '\\b', 'i').test(o.cssText); };
      };
      var CSSRuleC = iface('CSSRule', __isRule);
      // The numeric constants live on the interface object AND on every instance's prototype chain in
      // a real browser; libraries read `CSSRule.MEDIA_RULE` rather than hard-coding 4.
      [['STYLE_RULE', 1], ['CHARSET_RULE', 2], ['IMPORT_RULE', 3], ['MEDIA_RULE', 4],
       ['FONT_FACE_RULE', 5], ['PAGE_RULE', 6], ['KEYFRAMES_RULE', 7], ['KEYFRAME_RULE', 8],
       ['NAMESPACE_RULE', 10], ['SUPPORTS_RULE', 12]].forEach(function (p) {
        try { Object.defineProperty(CSSRuleC, p[0], { value: p[1], enumerable: true }); } catch (e) {}
      });
      iface('CSSStyleRule', function (o) {
        return __isRule(o) && o.type === 1 && typeof o.selectorText === 'string';
      });
      iface('CSSMediaRule',     __atRule('media'));
      iface('CSSKeyframesRule', __atRule('(-webkit-)?keyframes'));
      iface('CSSSupportsRule',  __atRule('supports'));
      iface('CSSFontFaceRule',  __atRule('font-face'));
      iface('CSSImportRule',    __atRule('import'));
      iface('CSSPageRule',      __atRule('page'));
      iface('CSSNamespaceRule', __atRule('namespace'));
      // `CSSGroupingRule` / `CSSConditionRule` are WebIDL bases: a grouping rule is one that contains
      // other rules, and a condition rule is the `@media`/`@supports` subset of those.
      iface('CSSConditionRule', function (o) {
        return __atRule('media')(o) || __atRule('supports')(o);
      });
      iface('CSSGroupingRule', function (o) {
        return __atRule('media')(o) || __atRule('supports')(o) || __atRule('(-webkit-)?keyframes')(o);
      });
      // ⚠ `CSSKeyframeRule` (a single `0% { … }` step) is deliberately NOT here: our rule splitter
      // does not descend into a `@keyframes` block, so no object in this engine is one, and naming
      // it would be a claim rather than a fact. Named as residue, not silently skipped.
      iface('MediaList', function (o) {
        return !!o && typeof o === 'object' && typeof o.mediaText === 'string'
               && typeof o.item === 'function';
      });

      // ── **`MessageEvent` — the single most-referenced absent name in the re-measure.**
      // `postMessage`, `WebSocket`, `EventSource`, `Worker`, `BroadcastChannel` and every OAuth popup
      // handshake deliver one, and the idiom that guards a cross-origin listener is
      // `if (!(e instanceof MessageEvent)) return;`. The engine already builds message events as
      // plain objects on several paths, so the honest predicate is over their shape rather than a
      // constructor identity that only one of those paths would satisfy.
      iface('MessageEvent', function (o) {
        return !!o && typeof o === 'object' && 'data' in o
               && (o.type === 'message' || o.type === 'messageerror');
      });
      iface('MediaQueryListEvent', function (o) {
        return !!o && typeof o === 'object' && o.type === 'change'
               && typeof o.matches === 'boolean' && typeof o.media === 'string';
      });
      // `TextMetrics` is what `measureText` returns and what a text-fitting loop narrows on.
      iface('TextMetrics', function (o) {
        return !!o && typeof o === 'object' && typeof o.width === 'number'
               && 'actualBoundingBoxAscent' in o;
      });
      // `PerformanceNavigationTiming` — we DO build a navigation entry, so the name is a real gap
      // rather than a claim. Every RUM library narrows `getEntriesByType('navigation')[0]` by it.
      iface('PerformanceNavigationTiming', function (o) {
        return !!o && typeof o === 'object' && o.entryType === 'navigation';
      });
      iface('PerformanceMark',    function (o) { return !!o && o.entryType === 'mark'; });
      iface('PerformanceMeasure', function (o) { return !!o && o.entryType === 'measure'; });
      // `HTMLOptionsCollection` is what `select.options` is, and it is NOT a plain HTMLCollection —
      // the distinguishing member is `add`, which is exactly what a page uses it for.
      iface('HTMLOptionsCollection', function (o) {
        return !!o && typeof o === 'object' && typeof o.add === 'function'
               && typeof o.length === 'number' && typeof o.item === 'function';
      });
      // The two live-list interfaces behind `document.styleSheets` and `sheet.cssRules`.
      iface('StyleSheetList', function (o) {
        return !!o && typeof o === 'object' && typeof o.length === 'number'
               && typeof o.item === 'function' && (o.length === 0 || !!(o[0] && ('ownerNode' in o[0] || 'replaceSync' in o[0])));
      });
      iface('CSSRuleList', function (o) {
        return !!o && typeof o === 'object' && typeof o.length === 'number'
               && typeof o.item === 'function' && (o.length === 0 || __isRule(o[0]));
      });
      // The observer entry types. We build both — an IntersectionObserver entry and a ResizeObserver
      // size box — so an inert `false` here would be wrong about an object the engine just handed the
      // page inside its own callback.
      iface('IntersectionObserverEntry', function (o) {
        return !!o && typeof o === 'object' && typeof o.intersectionRatio === 'number'
               && 'isIntersecting' in o;
      });
      iface('ResizeObserverSize', function (o) {
        return !!o && typeof o === 'object' && typeof o.inlineSize === 'number'
               && typeof o.blockSize === 'number';
      });

      // ── **THE INDEXEDDB INTERFACE NAMES.** `indexedDB.open` is a real implementation here, which is
      // exactly why these are a gap and not a claim: a wrapper (Dexie, `idb`, Firebase's persistence
      // layer) names `IDBDatabase`/`IDBRequest` at MODULE scope, before any database is opened — so
      // the `ReferenceError` lands before the feature it guards is ever reached, and the app's
      // "IndexedDB unavailable" fallback never runs because the check for it threw. Tick 608 recorded
      // these as residue with the reason "their predicates need a distinguishing shape this tick did
      // not establish"; the shapes are established below, from what the implementation actually
      // returns.
      iface('IDBFactory', function (o) { return !!o && o === globalThis.indexedDB; });
      iface('IDBRequest', function (o) {
        return !!o && typeof o === 'object' && 'result' in o && 'error' in o
               && (o.readyState === 'pending' || o.readyState === 'done');
      });
      // An open request is the one that carries a version-change transaction slot from birth.
      iface('IDBOpenDBRequest', function (o) {
        return !!o && typeof o === 'object' && 'result' in o && 'error' in o
               && (o.readyState === 'pending' || o.readyState === 'done')
               && 'transaction' in o && o.source === null;
      });
      iface('IDBDatabase', function (o) {
        return !!o && typeof o === 'object' && typeof o.transaction === 'function'
               && typeof o.close === 'function' && 'objectStoreNames' in o;
      });
      iface('IDBTransaction', function (o) {
        return !!o && typeof o === 'object' && typeof o.objectStore === 'function' && !!o.db;
      });
      iface('IDBObjectStore', function (o) {
        return !!o && typeof o === 'object' && typeof o.put === 'function'
               && typeof o.index === 'function' && 'keyPath' in o;
      });
      iface('IDBIndex', function (o) {
        return !!o && typeof o === 'object' && typeof o.getAll === 'function' && 'multiEntry' in o;
      });
      iface('IDBCursor', function (o) {
        return !!o && typeof o === 'object' && typeof o.continue === 'function' && 'primaryKey' in o;
      });
      iface('IDBVersionChangeEvent', function (o) {
        return !!o && typeof o === 'object' && 'oldVersion' in o && 'newVersion' in o;
      });

      // ── The `navigator` sub-object interfaces. Each is named ONLY because the object it names is
      // really there — `navigator.clipboard`, `.permissions`, `.userAgentData`, `.serviceWorker` and
      // `document.fonts` all exist, so identity against the singleton is exact.
      iface('Clipboard',    function (o) { return !!o && o === navigator.clipboard; });
      iface('Permissions',  function (o) { return !!o && o === navigator.permissions; });
      iface('NavigatorUAData', function (o) { return !!o && o === navigator.userAgentData; });
      iface('ServiceWorkerContainer', function (o) { return !!o && o === navigator.serviceWorker; });
      iface('FontFaceSet',  function (o) { return !!o && o === document.fonts; });
      // `new FontFace(family, source).load()` — a real object, not the inert constructor. It used to
      // return `{}` with no `load`, so a page's "load the webfont, then reveal" chain threw and the
      // reveal never ran (c1_settle `font-swap`, 0/3). **Scope:** `load()` genuinely FETCHES a
      // `url(...)` source (so the wait is real, on the virtual clock) and resolves with the face, but
      // the bytes are not registered with the text shaper — layout keeps its fallback face. The set
      // does not list it either (see `document.fonts` above).
      if (typeof globalThis.FontFace !== 'function' || !globalThis.FontFace.__real) {
        var __FontFace = function FontFace(family, source, descriptors) {
          if (!new.target) { throw new TypeError("Failed to construct 'FontFace': Please use the 'new' operator"); }
          var d = descriptors || {};
          this.family = String(family);
          this.style = d.style || 'normal'; this.weight = d.weight || 'normal'; this.stretch = d.stretch || 'normal';
          this.unicodeRange = d.unicodeRange || 'U+0-10FFFF'; this.variant = d.variant || 'normal';
          this.featureSettings = d.featureSettings || 'normal'; this.display = d.display || 'auto';
          this.status = 'unloaded';
          this.__src = source;
          var self = this;
          this.loaded = new Promise(function (res, rej) { self.__res = res; self.__rej = rej; });
          this.loaded.catch(function () {});   // an unobserved rejection is not an error report
        };
        __FontFace.prototype.load = function () {
          var self = this;
          if (self.status !== 'unloaded') { return self.loaded; }
          self.status = 'loading';
          var src = self.__src, m = typeof src === 'string' ? /url\(\s*["']?([^"')]+)["']?\s*\)/.exec(src) : null;
          if (m) {
            fetch(m[1]).then(function (r) {
              if (!r.ok) { throw new Error('font fetch failed: ' + r.status); }
              return r.arrayBuffer();
            }).then(function () { self.status = 'loaded'; self.__res(self); },
                    function (e) { self.status = 'error'; self.__rej(new DOMException('A network error occurred.', 'NetworkError')); });
          } else if (typeof src === 'string' || src == null) {
            self.status = 'error'; self.__rej(new DOMException('The source provided could not be parsed as a value list.', 'SyntaxError'));
          } else { self.status = 'loaded'; self.__res(self); }
          return self.loaded;
        };
        __FontFace.__real = true;
        globalThis.FontFace = __FontFace;
      }
      iface('FontFace', function (o) {
        return !!o && typeof o === 'object' && typeof o.family === 'string' && 'status' in o;
      });

      // ── The WINDOW's own sub-objects (t777). These four were INERT STUBS, which made
      // `location instanceof Location` answer `false` about `window.location` itself. Same rule as
      // the `navigator` block above and the same reason t773 gave for `CSSStyleRule`: the stub
      // doctrine holds only for a name whose object we never build, and we build all four on every
      // page. Identity against the singleton, read LAZILY — `g.location` is REASSIGNED on navigation
      // (`g.location = g.__parseUrl(abs)`), so a predicate that captured it once would start
      // answering `false` after the first same-document navigation.
      iface('Screen',         function (o) { return !!o && o === globalThis.screen; });
      iface('History',        function (o) { return !!o && o === globalThis.history; });
      iface('Location',       function (o) { return !!o && o === globalThis.location; });
      iface('VisualViewport', function (o) { return !!o && o === globalThis.visualViewport; });
      // `ScreenOrientation` is an EventTarget the engine really builds, so it is named for the same
      // reason — and NOT before t777, when `screen.orientation` was a two-field object literal with
      // no listener half at all.
      iface('ScreenOrientation', function (o) {
        return !!o && !!globalThis.screen && o === globalThis.screen.orientation;
      });

      // `performance.now()` — schedulers, profilers and animation libraries all feature-detect it and
      // most fall back to `Date.now()`. The ones that don't simply break.
      if (typeof globalThis.performance === 'undefined') {
        var t0 = Date.now();
        // ── NAVIGATION TIMING: `performance.getEntriesByType('navigation')[0]` ────────────────────
        //
        // `getEntriesByType` returned `[]` for everything, so `entries[0]` was `undefined` and the
        // very next property read THREW. That is the modern, non-deprecated replacement for
        // `performance.timing`, and it is what **every** RUM/analytics library reads — web-vitals,
        // Google Analytics, Sentry, Datadog — usually as the first thing they do.
        // Chrome-measured: `getEntriesByType('navigation').length` is **1**; ours was **0**.
        //
        // The instants below are recorded by `__fireDOMContentLoaded` / `__fireLoad`, which the HOST
        // calls — the only place in the system that knows when those are true — and they are recorded
        // AFTER dispatch, because the span a library wants is "how long did my handlers take", and
        // recording before dispatch reports zero for every page.
        //
        // ⚠⚠ **The network-phase fields are ABSENT, not zero, and that is deliberate.** We do not
        // observe `responseStart`/`domainLookupEnd`/`connectEnd` at this layer, and a `0` there is
        // indistinguishable from a real 0ms — a library would report a confident, wrong TTFB and
        // nobody would ever find out. `undefined` propagates to `NaN` through the arithmetic every
        // one of them does, which is LOUD. This project has a name for the alternative: a plausible
        // value is worse than an honest absence.
        var __navTiming = {
          name: (typeof location !== 'undefined' && location.href) || '',
          entryType: 'navigation',
          type: 'navigate',
          startTime: 0,
          redirectCount: 0
        };
        globalThis.__navTiming = __navTiming;

        // ── **USER TIMING (Level 3) — `mark`/`measure` were no-ops, and `clearMarks` was ABSENT.**
        //
        // Found on `www.trivago.de` (and its .be/.fr/.jp/.pl siblings — one bundle, five corpus
        // sites), which scored **0.0% coverage, 1410 of 1410 elements never rendered**. The whole
        // page died on one line:
        //
        //     uncaught: performance.clearMarks is not a function
        //
        // The instructive part is the SHAPE. `mark()` and `measure()` were present-and-inert, so
        // every feature-detect (`typeof performance.mark === 'function'`) answered yes and the
        // bundle took its instrumented path — then reached for the *other half* of the API, which
        // nobody had stubbed, and threw. A half-installed API is worse than an absent one: absence
        // routes a caller to its fallback, a half-presence routes it into a wall. (Same class as
        // the `innerText` getter-only TypeError, t612.)
        //
        // Inert was also wrong on its own terms: `mark('a'); measure('m','a')` is what a scheduler
        // does, and with `getEntriesByName` hard-coded to `[]` the measure resolved against a mark
        // that "did not exist". So this is a real buffer, not a wider set of no-ops — marks are
        // recorded, measures resolve against them, and the entries come back sorted by `startTime`
        // the way every consumer assumes.
        //
        // Errors are the spec's errors, because they are load-bearing: `measure(n, 'never-marked')`
        // is a **SyntaxError** in Chrome, and a library's try/catch around it is a real code path.
        // Silently returning a measure of duration 0 there would be a plausible wrong answer.
        var __utEntries = [];
        function __utErr(msg, name) {
          try { return new DOMException(msg, name); }
          catch (e) { var e2 = new Error(msg); e2.name = name; return e2; }
        }
        function PerformanceEntry() {}
        PerformanceEntry.prototype.toJSON = function () {
          return { name: this.name, entryType: this.entryType,
                   startTime: this.startTime, duration: this.duration };
        };
        function PerformanceMark(name, startTime, detail) {
          this.name = String(name); this.entryType = 'mark';
          this.startTime = startTime; this.duration = 0;
          this.detail = (detail === undefined) ? null : detail;
        }
        PerformanceMark.prototype = Object.create(PerformanceEntry.prototype);
        PerformanceMark.prototype.constructor = PerformanceMark;
        function PerformanceMeasure(name, startTime, duration, detail) {
          this.name = String(name); this.entryType = 'measure';
          this.startTime = startTime; this.duration = duration;
          this.detail = (detail === undefined) ? null : detail;
        }
        PerformanceMeasure.prototype = Object.create(PerformanceEntry.prototype);
        PerformanceMeasure.prototype.constructor = PerformanceMeasure;
        globalThis.PerformanceEntry   = PerformanceEntry;
        globalThis.PerformanceMark    = PerformanceMark;
        globalThis.PerformanceMeasure = PerformanceMeasure;

        // Real elapsed time at 0.1 ms, plus whatever the timer loop has skipped. The loop jumps
        // `__now` to the next due timer instead of sleeping, so the clock must not be behind it; but
        // the skip is an OFFSET that real time keeps running on top of. Taking `max(real, __now)`
        // froze the clock inside every task while `__now` was ahead, so a benchmark timed its steps
        // as exactly 0 (W7.H4.b.a.a). Deterministic mode has no `__monotonicMs`: its clock is logical.
        var __hr = globalThis.__monotonicMs, h0 = __hr ? __hr() : 0, __skipped = 0;
        // FL.P1.1.b: a spare realm is built before its document exists; the swap restarts the page's clock.
        Object.defineProperty(globalThis, '__rebasePerfOrigin', { value: function () {
          t0 = Date.now(); h0 = __hr ? __hr() : 0; __skipped = 0;
          if (globalThis.performance) globalThis.performance.timeOrigin = t0;
        }, enumerable: false, configurable: true, writable: true });
        var __utNow = function () {
          if (!__hr) return Date.now() - t0;
          var real = __hr() - h0, v = globalThis.__now || 0;
          if (v > real + __skipped) __skipped = v - real;
          return real + __skipped;
        };
        // `navigation` is not in `__utEntries` — it is owned by `__fireLoad` and its `duration` is
        // derived on read, so it is spliced in wherever the type/name matches.
        function __navMatches(type, name) {
          return (type === undefined || type === 'navigation') &&
                 (name === undefined || name === __navTiming.name);
        }
        function __navSnapshot() {
          // `duration` is `loadEventEnd - startTime` per spec, and is 0 until load has fired —
          // which is exactly what a page reading it DURING load should see.
          __navTiming.duration = __navTiming.loadEventEnd || 0;
          return __navTiming;
        }
        function __utSorted(list) {
          return list.slice().sort(function (a, b) { return a.startTime - b.startTime; });
        }
        // ── **THE LEGACY `PerformanceTiming` NAMES ARE NOT MARKS, AND THEY RESOLVE FIRST.**
        //
        // This is the rung directly behind `clearMarks`. With the buffer working, trivago's next
        // line was `measure(n, 'navigationStart')` — and `navigationStart` was never `mark()`ed by
        // anybody, so the honest-looking SyntaxError killed the page just as dead. It is not a mark:
        // the spec's `convert a mark to a timestamp` checks the read-only attributes of the legacy
        // `PerformanceTiming` interface BEFORE it looks in the mark buffer, and "time since the
        // navigation started" is the single most common thing a page measures.
        //
        // `navigationStart` is **0** by definition — it *is* `timeOrigin`, so this is not a guess.
        // The rest are answered only where the host actually observed them (`__fireDOMContentLoaded`
        // / `__fireLoad` below). For the others the spec's own answer for an unrecorded phase is an
        // **InvalidAccessError**, and that is also the honest one: a fabricated `0` for
        // `responseStart` is a confident, wrong TTFB that nobody would ever catch. It is the same
        // rule the navigation entry's absent network fields already follow.
        var __timingNames = {
          navigationStart: 1, unloadEventStart: 1, unloadEventEnd: 1, redirectStart: 1,
          redirectEnd: 1, fetchStart: 1, domainLookupStart: 1, domainLookupEnd: 1,
          connectStart: 1, connectEnd: 1, secureConnectionStart: 1, requestStart: 1,
          responseStart: 1, responseEnd: 1, domLoading: 1, domInteractive: 1,
          domContentLoadedEventStart: 1, domContentLoadedEventEnd: 1, domComplete: 1,
          loadEventStart: 1, loadEventEnd: 1
        };
        // Spec `convert a mark to a timestamp`: a legacy timing name, else the MOST RECENT mark with
        // that name (an unknown one is a SyntaxError, never a 0), else a number used as-is, which
        // may not be negative.
        function __utResolve(v) {
          if (typeof v === 'string') {
            if (__timingNames[v] === 1) {
              if (v === 'navigationStart') { return 0; }
              var t = __navTiming[v];
              if (typeof t === 'number') { return t; }
              throw __utErr("Failed to execute 'measure' on 'Performance': '" + v +
                            "' is empty — that phase was not observed.", 'InvalidAccessError');
            }
            for (var i = __utEntries.length - 1; i >= 0; i--) {
              if (__utEntries[i].entryType === 'mark' && __utEntries[i].name === v) {
                return __utEntries[i].startTime;
              }
            }
            throw __utErr("Failed to execute 'measure' on 'Performance': The mark '" + v +
                          "' does not exist.", 'SyntaxError');
          }
          var n = Number(v);
          if (!isFinite(n)) {
            throw __utErr('Failed to execute measure: value is not a finite number', 'TypeError');
          }
          if (n < 0) {
            throw __utErr('Failed to execute measure: negative values are not allowed',
                          'TypeError');
          }
          return n;
        }

        globalThis.performance = {
          now: __utNow,
          timeOrigin: t0,
          mark: function (name, options) {
            if (arguments.length < 1) {
              throw __utErr("Failed to execute 'mark' on 'Performance': 1 argument required.",
                            'TypeError');
            }
            var o = options || {};
            var st = (o.startTime === undefined) ? __utNow() : __utResolve(o.startTime);
            var m = new PerformanceMark(name, st, o.detail);
            __utEntries.push(m);
            return m;
          },
          measure: function (name, startOrOptions, endMark) {
            var start, end, detail;
            if (startOrOptions !== null && typeof startOrOptions === 'object') {
              var o = startOrOptions;
              detail = o.detail;
              if (o.start !== undefined && o.end !== undefined) {
                start = __utResolve(o.start); end = __utResolve(o.end);
              } else if (o.start !== undefined && o.duration !== undefined) {
                start = __utResolve(o.start); end = start + Number(o.duration);
              } else if (o.duration !== undefined && o.end !== undefined) {
                end = __utResolve(o.end); start = end - Number(o.duration);
              } else if (o.start !== undefined) {
                start = __utResolve(o.start); end = __utNow();
              } else if (o.end !== undefined) {
                start = 0; end = __utResolve(o.end);
              } else {
                start = 0; end = __utNow();
              }
            } else {
              start = (startOrOptions === undefined) ? 0 : __utResolve(startOrOptions);
              end   = (endMark === undefined) ? __utNow() : __utResolve(endMark);
            }
            var m = new PerformanceMeasure(name, start, end - start, detail);
            __utEntries.push(m);
            return m;
          },
          clearMarks: function (name) {
            __utEntries = __utEntries.filter(function (e) {
              return e.entryType !== 'mark' || (name !== undefined && e.name !== String(name));
            });
          },
          clearMeasures: function (name) {
            __utEntries = __utEntries.filter(function (e) {
              return e.entryType !== 'measure' || (name !== undefined && e.name !== String(name));
            });
          },
          getEntries: function () {
            return __utSorted(__utEntries.concat([__navSnapshot()]));
          },
          getEntriesByType: function (type) {
            type = String(type);
            if (type === 'navigation') { return [__navSnapshot()]; }
            return __utSorted(__utEntries.filter(function (e) { return e.entryType === type; }));
          },
          getEntriesByName: function (name, type) {
            name = String(name);
            var out = __utEntries.filter(function (e) {
              return e.name === name && (type === undefined || e.entryType === String(type));
            });
            if (__navMatches(type, name)) { out = out.concat([__navSnapshot()]); }
            return __utSorted(out);
          },
          // Resource Timing is not observed at this layer, so its buffer is honestly empty and
          // these are the no-ops the spec allows for an empty buffer — NOT stand-ins for data.
          clearResourceTimings: function () {},
          setResourceTimingBufferSize: function () {},
          toJSON: function () { return { timeOrigin: t0 }; }
        };

        // ── **`performance.timing` — LEGACY, DEPRECATED, AND STILL READ BY THE WHOLE WEB.**
        //
        // ⚠⚠⚠ **MEASURED: `dashboard.twitch.tv` dies on it, at module scope, before anything
        // renders** — `TypeError: can't access property "navigationStart", performance.timing is
        // undefined`. It was filed `thin-overlap-9`: *"the oracle rendered the page and we did
        // not"*, which is true and says nothing about why.
        //
        // The block above deliberately built the MODERN replacement
        // (`getEntriesByType('navigation')`) and its comment calls that "the modern, non-deprecated
        // replacement for `performance.timing`". It is — but the deprecated one is still in every
        // shipping browser, and code written against it did not disappear when the replacement
        // landed. Building the successor and not the predecessor is the half-installed-API shape
        // one rung out: the feature-detect that finds `performance` succeeds, and the very next
        // property read throws.
        //
        // **ONE SOURCE, TWO VIEWS.** These are ACCESSORS over the same `__navTiming` instants the
        // navigation entry reports — never a second copy — so the two APIs cannot drift into
        // answering one question two ways. The legacy interface is absolute epoch milliseconds
        // where the modern one is relative doubles, which is the whole conversion.
        //
        // ⚠ **What is 0, what is ABSENT, and why they are different answers.**
        // * `redirect*` / `unload*` / `secureConnectionStart` are **0** — the spec's value for
        //   "this phase did not occur", which is what Chrome itself reports for a same-origin
        //   navigation with no redirect. 0 here is TRUE, not a stand-in.
        // * An event that has not fired yet is **0**, also per spec, and it becomes real the moment
        //   `__fireLoad`/`__fireDOMContentLoaded` records it.
        // * The network phases (`fetchStart`, `domainLookup*`, `connect*`, `request*`, `response*`)
        //   are **ABSENT**, exactly as `__navTiming` omits them, because this layer does not observe
        //   them. A `0` there is indistinguishable from a real 0ms and would make every library
        //   report a confident, wrong TTFB; `undefined` propagates to `NaN`, which is LOUD. Two
        //   views of one dataset must not disagree about what is unknown.
        var __epoch = function (rel) { return rel ? Math.round(t0 + rel) : 0; };
        var __timing = {};
        [['navigationStart', function () { return t0; }],
         ['domInteractive',  function () { return __epoch(__navTiming.domInteractive); }],
         ['domLoading',      function () { return __epoch(__navTiming.domInteractive); }],
         ['domContentLoadedEventStart',
                             function () { return __epoch(__navTiming.domContentLoadedEventStart); }],
         ['domContentLoadedEventEnd',
                             function () { return __epoch(__navTiming.domContentLoadedEventEnd); }],
         ['domComplete',     function () { return __epoch(__navTiming.loadEventStart); }],
         ['loadEventStart',  function () { return __epoch(__navTiming.loadEventStart); }],
         ['loadEventEnd',    function () { return __epoch(__navTiming.loadEventEnd); }],
         // The phases that genuinely did not happen. Chrome reports 0 for each of these on a
         // same-origin navigation with no redirect and no unload handler.
         ['redirectStart',   function () { return 0; }],
         ['redirectEnd',     function () { return 0; }],
         ['unloadEventStart', function () { return 0; }],
         ['unloadEventEnd',  function () { return 0; }],
         ['secureConnectionStart', function () { return 0; }]
        ].forEach(function (pair) {
          Object.defineProperty(__timing, pair[0], { get: pair[1], enumerable: true, configurable: true });
        });
        __timing.toJSON = function () {
          var o = {};
          for (var k in this) { if (typeof this[k] !== 'function') { o[k] = this[k]; } }
          return o;
        };
        try {
          Object.defineProperty(__timing, Symbol.toStringTag,
                                { value: 'PerformanceTiming', configurable: true });
        } catch (e) {}
        // `performance.navigation` is the same interface's other half and the same throw: a library
        // that reads `timing` reads `navigation.type` two lines later. `TYPE_NAVIGATE` is 0 and is
        // the truth for every navigation this engine performs; `redirectCount` mirrors
        // `__navTiming`'s, so the two views agree here as well.
        var __navigation = { type: 0, redirectCount: __navTiming.redirectCount };
        try {
          Object.defineProperty(__navigation, Symbol.toStringTag,
                                { value: 'PerformanceNavigation', configurable: true });
        } catch (e) {}
        Object.defineProperty(globalThis.performance, 'timing',
                              { value: __timing, enumerable: true, configurable: true });
        Object.defineProperty(globalThis.performance, 'navigation',
                              { value: __navigation, enumerable: true, configurable: true });
      }

      // `MessageChannel` — React's scheduler prefers it over setTimeout for yielding. A message is a
      // **macrotask** (HTML: the posted-message task source), NOT a microtask.
      //
      // It used to ride the microtask queue ("after the current task, before paint"). That is exactly
      // wrong for the one caller that matters: React's scheduler yields every 5 ms by posting a message
      // and returning, expecting the event loop to run OTHER tasks — network completions, timers —
      // before the message arrives. As a microtask the continuation ran before any of them, so a
      // hydrating React app that suspended on a not-yet-delivered chunk spun forever on the
      // microtask queue and the chunk could never arrive (login.yahoo.com: 0 px, preempted at the
      // 5 s budget). Due-now (`ms` 0, no clamp) and FIFO, like a message from a real MessageChannel.
      if (typeof globalThis.MessageChannel === 'undefined') {
        globalThis.MessageChannel = function() {
          var p1 = { onmessage: null }, p2 = {};
          p1.postMessage = function(d){ __enqueue(function(){ if (p2.onmessage) p2.onmessage({ data: d }); }, 0); };
          p2.postMessage = function(d){ __enqueue(function(){ if (p1.onmessage) p1.onmessage({ data: d }); }, 0); };
          p1.close = function(){}; p2.close = function(){};
          p1.start = function(){}; p2.start = function(){};
          this.port1 = p1; this.port2 = p2;
        };
      }
      // **`Error.captureStackTrace` — V8-only, and a meaningful number of popular libraries
      // feature-detect it and depend on it for custom error classes** (METHODOLOGY Part 30.3). Real,
      // recurring "works in Chrome, throws in Firefox" bugs exist against exactly this API family
      // across widely-used libraries — which is why it is now a TC39 proposal, and why implementing it
      // is adopting something headed for the spec rather than chasing a V8 quirk.
      //
      // A shim in the embedding layer, not a SpiderMonkey patch. Consistent with "never patch
      // Stylo/SpiderMonkey", which is a settled decision and not up for relitigation.
      if (typeof Error.captureStackTrace !== 'function') {
        Error.captureStackTrace = function(target, ctor) {
          // SpiderMonkey already puts a `stack` on every Error; the V8 contract is only that `target`
          // ends up WITH one. Handing back the real stack is strictly better than the empty string
          // most shims settle for.
          try {
            var e = new Error();
            Object.defineProperty(target, 'stack', {
              value: (e.stack || ''), writable: true, configurable: true
            });
          } catch (_) { try { target.stack = ''; } catch (__) {} }
        };
      }
      if (typeof Error.stackTraceLimit !== 'number') { Error.stackTraceLimit = 10; }

      // **`document.createTreeWalker` — how Lit (and lit-html, and anything template-based) finds the
      // dynamic holes in a cloned template.** Without it: `E.createTreeWalker is not a function`, and
      // Lit dies before rendering a node.
      //
      // Built on the traversal we already expose rather than natively, because the walk is the easy
      // part and the *filter protocol* is the part worth getting right: `acceptNode` may be a bare
      // function or an object with an `acceptNode` method, and FILTER_REJECT (2) must skip the whole
      // subtree while FILTER_SKIP (3) skips only the node. Getting that backwards would silently drop
      // every dynamic binding in a template, which is a bug that renders *something* — the worst kind.
      // **Constructable stylesheets** — how every modern web-component library ships styles. Lit's
      // `static styles = css\`...\`` builds a `CSSStyleSheet` and adopts it; without the constructor,
      // `CSSStyleSheet is not defined` and Lit dies before rendering.
      //
      // The sheet is a real object with the right shape, and `adoptedStyleSheets` accepts it. What it
      // does NOT yet do is feed the cascade — so a Lit component renders its CONTENT but not its
      // styles. That is a rendering gap, and it is strictly better than a blank page: unstyled content
      // is legible, absent content is not. Wiring adopted sheets into the cascade is the follow-on, and
      // it is a real one rather than a "TODO" that means "never".
      // **`AbortController` — every modern `fetch` passes a signal.** Its absence is not a missing
      // nicety: a library that constructs one unconditionally (and most do) throws before it ever gets
      // to the request.
      if (typeof globalThis.AbortSignal === 'undefined') {
        globalThis.AbortSignal = function AbortSignal() {
          this.aborted = false; this.reason = undefined; this.onabort = null; this.__ls = [];
        };
        globalThis.AbortSignal.prototype.addEventListener = function(t, f) {
          if (t === 'abort' && typeof f === 'function') { this.__ls.push(f); }
        };
        globalThis.AbortSignal.prototype.removeEventListener = function(t, f) {
          this.__ls = this.__ls.filter(function(x){ return x !== f; });
        };
        globalThis.AbortSignal.prototype.throwIfAborted = function() {
          if (this.aborted) { throw this.reason; }
        };
        globalThis.AbortSignal.abort = function(reason) {
          var s = new AbortSignal(); s.aborted = true;
          s.reason = reason !== undefined ? reason
            : new DOMException('signal is aborted without reason', 'AbortError');
          return s;
        };
        globalThis.AbortSignal.timeout = function(ms) {
          // Go through a controller so the timeout FIRES the abort event (not just flips `aborted`) —
          // a `fetch()` given a timeout signal is cancelled by the event, and `AbortSignal.any` below
          // only sees a timeout expire because this dispatches. The reason is a `TimeoutError`
          // DOMException, which is how callers tell a timeout apart from a user abort.
          var c = new globalThis.AbortController();
          setTimeout(function(){ c.abort(new DOMException('signal timed out', 'TimeoutError')); }, ms);
          return c.signal;
        };
      }
      if (typeof globalThis.AbortController === 'undefined') {
        globalThis.AbortController = function AbortController() { this.signal = new AbortSignal(); };
        globalThis.AbortController.prototype.abort = function(reason) {
          var s = this.signal;
          if (s.aborted) { return; }
          s.aborted = true;
          // The default abort reason is a DOMException named 'AbortError' (Fetch/DOM standard) — a
          // `fetch()` rejected by an abort must have `err.name === 'AbortError'`, which React's effect
          // cleanup and every request library check for to distinguish a cancel from a real failure.
          s.reason = reason !== undefined ? reason
            : new DOMException('signal is aborted without reason', 'AbortError');
          var e = { type: 'abort', target: s };
          if (typeof s.onabort === 'function') { try { s.onabort(e); } catch (x) {} }
          s.__ls.slice().forEach(function(f){ try { f(e); } catch (x) {} });
        };
      }
      // `AbortSignal.any(signals)` — the combinator that returns a signal aborting as soon as ANY of
      // its inputs aborts, forwarding that input's reason. The canonical use is one request that must
      // cancel on EITHER a user action OR a timeout: `fetch(url, { signal: AbortSignal.any([
      // userController.signal, AbortSignal.timeout(5000)]) })`. `timeout` was already here but `any`
      // was missing, so that pattern threw `AbortSignal.any is not a function`. Built on the real
      // AbortController, so the returned signal is a REAL AbortSignal — its `abort` event fires and
      // `aborted`/`reason` are live — not an inert look-alike.
      if (typeof globalThis.AbortSignal === 'function' && typeof globalThis.AbortSignal.any !== 'function') {
        globalThis.AbortSignal.any = function(signals) {
          var ctrl = new globalThis.AbortController();
          var arr = Array.from(signals || []);
          // An already-aborted input → the result is aborted right now, with that input's reason.
          for (var i = 0; i < arr.length; i++) {
            if (arr[i] && arr[i].aborted) { ctrl.abort(arr[i].reason); return ctrl.signal; }
          }
          var registered = [];
          var cleanup = function() {
            for (var j = 0; j < registered.length; j++) {
              try { registered[j].s.removeEventListener('abort', registered[j].f); } catch (e) {}
            }
            registered = [];
          };
          for (var k = 0; k < arr.length; k++) {
            (function(s) {
              if (!s || typeof s.addEventListener !== 'function') { return; }
              var f = function() { ctrl.abort(s.reason); cleanup(); };
              s.addEventListener('abort', f);
              registered.push({ s: s, f: f });
            })(arr[k]);
          }
          return ctrl.signal;
        };
      }

      // `DOMPoint` / `DOMPointReadOnly` — the geometry point that pairs with `DOMMatrix`: a canvas or
      // graphics library maps a coordinate through a transform with `point.matrixTransform(matrix)`, and
      // `matrix.transformPoint(point)` returns one. Absent, `new DOMPoint(...)` threw. `{x,y,z,w}` with
      // `w` defaulting to 1 (a position, not a direction); `matrixTransform` applies the 2D affine map,
      // `fromPoint` copies, `toJSON` serialises.
      if (typeof globalThis.DOMPoint === 'undefined') {
        globalThis.DOMPoint = function DOMPoint(x, y, z, w) {
          this.x = x || 0; this.y = y || 0; this.z = z || 0; this.w = (w === undefined) ? 1 : w;
        };
        globalThis.DOMPoint.prototype.matrixTransform = function (m) {
          // 2D affine: x' = a·x + c·y + e, y' = b·x + d·y + f (the w/z pass through for the 2D case).
          if (!m) { return new globalThis.DOMPoint(this.x, this.y, this.z, this.w); }
          return new globalThis.DOMPoint(
            m.a * this.x + m.c * this.y + m.e,
            m.b * this.x + m.d * this.y + m.f,
            this.z, this.w
          );
        };
        globalThis.DOMPoint.prototype.toJSON = function () {
          return { x: this.x, y: this.y, z: this.z, w: this.w };
        };
        globalThis.DOMPoint.fromPoint = function (p) {
          p = p || {};
          return new globalThis.DOMPoint(p.x, p.y, p.z, p.w);
        };
        globalThis.DOMPointReadOnly = globalThis.DOMPoint;
      }

      // `DOMMatrix` — the 2D affine transform math class. `canvas.getContext('2d').getTransform()`
      // returns one, charting/graphics libraries build transforms with it, and CSS Typed OM hands it
      // back. It was ABSENT, so `new DOMMatrix(...)` threw `DOMMatrix is not defined`. This is a real
      // (pure, honest) 2D implementation — identity, array/`matrix(...)`-string construction, the
      // a-f + m11..m42 accessors, multiply/translate/scale/rotate (non-mutating, returning a new
      // matrix, as the spec's `*Self`-less methods do), inverse, transformPoint and the serialisers.
      // 3D (`m13..m44`, `is2D:false`) is not modelled — the honest limit noted in the wiki.
      if (typeof globalThis.DOMMatrix === 'undefined') {
        var __mkMatrix = function (a, b, c, d, e, f) {
          var m = Object.create(globalThis.DOMMatrix.prototype);
          m.a = m.m11 = a; m.b = m.m12 = b; m.c = m.m21 = c; m.d = m.m22 = d; m.e = m.m41 = e; m.f = m.m42 = f;
          m.is2D = true;
          m.isIdentity = (a === 1 && b === 0 && c === 0 && d === 1 && e === 0 && f === 0);
          return m;
        };
        globalThis.DOMMatrix = function DOMMatrix(init) {
          var a = 1, b = 0, c = 0, d = 1, e = 0, f = 0;
          if (Array.isArray(init) || (init && typeof init.length === 'number' && typeof init !== 'string')) {
            if (init.length === 6) { a = init[0]; b = init[1]; c = init[2]; d = init[3]; e = init[4]; f = init[5]; }
            else if (init.length === 16) { a = init[0]; b = init[1]; c = init[4]; d = init[5]; e = init[12]; f = init[13]; }
          } else if (typeof init === 'string') {
            var s = init.trim();
            if (s === '' || s === 'none') { /* identity */ }
            else {
              var mm = s.match(/matrix\(\s*([^)]+)\)/);
              if (mm) {
                var n = mm[1].split(',').map(function (x) { return parseFloat(x); });
                if (n.length === 6) { a = n[0]; b = n[1]; c = n[2]; d = n[3]; e = n[4]; f = n[5]; }
              } else { throw new SyntaxError('Failed to parse DOMMatrix from string'); }
            }
          }
          this.a = this.m11 = a; this.b = this.m12 = b; this.c = this.m21 = c; this.d = this.m22 = d;
          this.e = this.m41 = e; this.f = this.m42 = f;
          this.is2D = true;
          this.isIdentity = (a === 1 && b === 0 && c === 0 && d === 1 && e === 0 && f === 0);
        };
        var P = globalThis.DOMMatrix.prototype;
        // this * other  (both 2D affine): compose `other` AFTER `this`, per the spec.
        P.multiply = function (o) {
          return __mkMatrix(
            this.a * o.a + this.c * o.b,
            this.b * o.a + this.d * o.b,
            this.a * o.c + this.c * o.d,
            this.b * o.c + this.d * o.d,
            this.a * o.e + this.c * o.f + this.e,
            this.b * o.e + this.d * o.f + this.f
          );
        };
        P.translate = function (tx, ty) {
          return this.multiply(__mkMatrix(1, 0, 0, 1, tx || 0, ty || 0));
        };
        P.scale = function (sx, sy) {
          if (sy === undefined) { sy = sx; }
          return this.multiply(__mkMatrix(sx, 0, 0, sy, 0, 0));
        };
        P.rotate = function (deg) {
          var rad = (deg || 0) * Math.PI / 180, cs = Math.cos(rad), sn = Math.sin(rad);
          return this.multiply(__mkMatrix(cs, sn, -sn, cs, 0, 0));
        };
        P.inverse = function () {
          var det = this.a * this.d - this.b * this.c;
          if (det === 0) { return __mkMatrix(NaN, NaN, NaN, NaN, NaN, NaN); }
          var ia = this.d / det, ib = -this.b / det, ic = -this.c / det, id = this.a / det;
          return __mkMatrix(ia, ib, ic, id,
            -(this.e * ia + this.f * ic), -(this.e * ib + this.f * id));
        };
        P.transformPoint = function (pt) {
          pt = pt || {};
          var x = pt.x || 0, y = pt.y || 0;
          // Return a real DOMPoint (added just above), matching the spec, so a caller can chain
          // `.matrixTransform(...)` or read `.w` — not a bare object literal.
          return new globalThis.DOMPoint(
            this.a * x + this.c * y + this.e, this.b * x + this.d * y + this.f,
            pt.z || 0, (pt.w === undefined) ? 1 : pt.w
          );
        };
        P.toFloat64Array = function () {
          return new Float64Array([this.a, this.b, 0, 0, this.c, this.d, 0, 0, 0, 0, 1, 0, this.e, this.f, 0, 1]);
        };
        P.toFloat32Array = function () { return new Float32Array(this.toFloat64Array()); };
        P.toString = function () {
          return 'matrix(' + this.a + ', ' + this.b + ', ' + this.c + ', ' + this.d + ', ' + this.e + ', ' + this.f + ')';
        };
        // `DOMMatrixReadOnly` shares the surface; `DOMMatrix.fromMatrix` is the spec's copy constructor.
        globalThis.DOMMatrixReadOnly = globalThis.DOMMatrix;
        globalThis.DOMMatrix.fromMatrix = function (o) {
          o = o || {};
          return __mkMatrix(o.a != null ? o.a : 1, o.b || 0, o.c || 0, o.d != null ? o.d : 1, o.e || 0, o.f || 0);
        };
      }

      // `DOMQuad` — four `DOMPoint`s, the shape `element.getBoxQuads()` and transform code produce when
      // a rectangle has been rotated/skewed into a general quadrilateral (its corners are no longer
      // axis-aligned). It completes the geometry family (DOMMatrix/DOMPoint/DOMRect already here). It
      // was absent, so `DOMQuad.fromRect(...)` / `new DOMQuad(...)` threw. `getBounds()` returns the
      // axis-aligned `DOMRect` bounding box — the useful reduction after a transform.
      if (typeof globalThis.DOMQuad === 'undefined') {
        var __toPoint = function (p) {
          return (p instanceof globalThis.DOMPoint) ? p : new globalThis.DOMPoint(p && p.x, p && p.y, p && p.z, p && p.w);
        };
        globalThis.DOMQuad = function DOMQuad(p1, p2, p3, p4) {
          this.p1 = __toPoint(p1 || {}); this.p2 = __toPoint(p2 || {});
          this.p3 = __toPoint(p3 || {}); this.p4 = __toPoint(p4 || {});
        };
        globalThis.DOMQuad.prototype.getBounds = function () {
          var xs = [this.p1.x, this.p2.x, this.p3.x, this.p4.x];
          var ys = [this.p1.y, this.p2.y, this.p3.y, this.p4.y];
          var minX = Math.min.apply(null, xs), maxX = Math.max.apply(null, xs);
          var minY = Math.min.apply(null, ys), maxY = Math.max.apply(null, ys);
          return new globalThis.DOMRect(minX, minY, maxX - minX, maxY - minY);
        };
        globalThis.DOMQuad.prototype.toJSON = function () {
          return { p1: this.p1.toJSON(), p2: this.p2.toJSON(), p3: this.p3.toJSON(), p4: this.p4.toJSON() };
        };
        // `fromRect({x,y,width,height})` — the four corners, clockwise from the top-left.
        globalThis.DOMQuad.fromRect = function (r) {
          r = r || {};
          var x = r.x || 0, y = r.y || 0, w = r.width || 0, h = r.height || 0;
          return new globalThis.DOMQuad(
            new globalThis.DOMPoint(x, y), new globalThis.DOMPoint(x + w, y),
            new globalThis.DOMPoint(x + w, y + h), new globalThis.DOMPoint(x, y + h)
          );
        };
        globalThis.DOMQuad.fromQuad = function (q) {
          q = q || {};
          return new globalThis.DOMQuad(q.p1, q.p2, q.p3, q.p4);
        };
      }

      // `Path2D` — a reusable, declared-once path object. `new Path2D()` builds one imperatively
      // (moveTo/lineTo/arc/bezierCurveTo/…), `new Path2D(other)` copies another, and — the form that
      // matters most — `new Path2D("M10 10 L20 20 …")` parses an SVG path-data string. Icon systems
      // (Lucide, Feather, Material), Chart.js/D3 shape generators and every "draw this glyph on a
      // canvas" helper hand a pre-built path to `ctx.fill(path)` / `ctx.stroke(path)` rather than
      // re-issuing segments each frame. It was ABSENT, so `new Path2D(...)` threw `Path2D is not
      // defined` and the whole draw routine died. The command stream produced here is the SAME flat
      // `[op, args…]` format the 2D context accumulates (0 moveTo · 1 lineTo · 2 quadTo · 3 cubicTo ·
      // 4 close · 5 rect), so `ctx.fill(path)` rasterizes it through the existing single native call.
      if (typeof globalThis.Path2D === 'undefined') {
        // Flatten a circular arc into lineTo segments — same granularity (π/8) the context's own
        // `ctx.arc` uses, so a Path2D arc and a context arc land on the same pixels.
        var __arcCmds = function (cmds, cx, cy, r, a0, a1, ccw) {
          cx = +cx || 0; cy = +cy || 0; r = +r || 0; a0 = +a0 || 0; a1 = +a1 || 0;
          var span = a1 - a0;
          if (ccw) { if (span > 0) { span -= 2 * Math.PI; } } else { if (span < 0) { span += 2 * Math.PI; } }
          var n = Math.max(2, Math.ceil(Math.abs(span) / (Math.PI / 8)));
          for (var i = 0; i <= n; i++) {
            var t = a0 + span * (i / n);
            cmds.push(i === 0 ? 0 : 1, cx + r * Math.cos(t), cy + r * Math.sin(t));
          }
        };
        // SVG elliptical-arc (`A`/`a`) → line segments, via the endpoint-to-center conversion in the
        // SVG spec's implementation notes (F.6.5). This is what makes real icon paths — which lean on
        // `A` for every rounded corner and circle — render instead of collapsing to a straight chord.
        var __svgArc = function (cmds, x1, y1, rx, ry, phiDeg, laf, sf, x2, y2) {
          rx = Math.abs(rx); ry = Math.abs(ry);
          if (rx === 0 || ry === 0 || (x1 === x2 && y1 === y2)) { cmds.push(1, x2, y2); return; }
          var phi = phiDeg * Math.PI / 180, cp = Math.cos(phi), sp = Math.sin(phi);
          var dx = (x1 - x2) / 2, dy = (y1 - y2) / 2;
          var x1p = cp * dx + sp * dy, y1p = -sp * dx + cp * dy;
          var lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
          if (lam > 1) { var sc = Math.sqrt(lam); rx *= sc; ry *= sc; }
          var sign = (laf !== sf) ? 1 : -1;
          var num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
          var den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
          var co = sign * Math.sqrt(Math.max(0, num / den));
          var cxp = co * rx * y1p / ry, cyp = -co * ry * x1p / rx;
          var cx = cp * cxp - sp * cyp + (x1 + x2) / 2, cy = sp * cxp + cp * cyp + (y1 + y2) / 2;
          var ang = function (ux, uy, vx, vy) {
            var dot = ux * vx + uy * vy, len = Math.sqrt((ux * ux + uy * uy) * (vx * vx + vy * vy));
            var a = Math.acos(Math.max(-1, Math.min(1, len === 0 ? 1 : dot / len)));
            return (ux * vy - uy * vx < 0) ? -a : a;
          };
          var ux = (x1p - cxp) / rx, uy = (y1p - cyp) / ry, vx = (-x1p - cxp) / rx, vy = (-y1p - cyp) / ry;
          var theta1 = ang(1, 0, ux, uy), dtheta = ang(ux, uy, vx, vy);
          if (!sf && dtheta > 0) { dtheta -= 2 * Math.PI; }
          else if (sf && dtheta < 0) { dtheta += 2 * Math.PI; }
          var n = Math.max(2, Math.ceil(Math.abs(dtheta) / (Math.PI / 8)));
          for (var k = 1; k <= n; k++) {
            var th = theta1 + dtheta * (k / n);
            cmds.push(1,
              cx + rx * Math.cos(th) * cp - ry * Math.sin(th) * sp,
              cy + rx * Math.cos(th) * sp + ry * Math.sin(th) * cp);
          }
        };
        // Tokenize + walk an SVG path-data string. Handles M/L/H/V/C/S/Q/T/A/Z in both cases (absolute
        // and relative), implicit command repetition, and S/T control-point reflection.
        var __parseSvgPath = function (cmds, d) {
          var re = /([MmLlHhVvCcSsQqTtAaZz])|(-?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?)/g;
          var toks = [], mm;
          while ((mm = re.exec(String(d)))) { toks.push(mm[1] != null ? mm[1] : parseFloat(mm[2])); }
          var i = 0, cmd = '', px = 0, py = 0, sx = 0, sy = 0, rcx = 0, rcy = 0, prev = '';
          var num = function () { return +toks[i++] || 0; };
          while (i < toks.length) {
            if (typeof toks[i] === 'string') { cmd = toks[i]; i++; }
            else if (cmd === 'M') { cmd = 'L'; } else if (cmd === 'm') { cmd = 'l'; }
            var rel = (cmd >= 'a'), C = cmd.toUpperCase();
            if (C === 'Z') { cmds.push(4); px = sx; py = sy; prev = C; continue; }
            if (i >= toks.length || typeof toks[i] === 'string') { if (!cmd) { break; } continue; }
            if (C === 'M') {
              var x = num() + (rel ? px : 0), y = num() + (rel ? py : 0);
              cmds.push(0, x, y); px = x; py = y; sx = x; sy = y;
            } else if (C === 'L') {
              var lx = num() + (rel ? px : 0), ly = num() + (rel ? py : 0);
              cmds.push(1, lx, ly); px = lx; py = ly;
            } else if (C === 'H') {
              var hx = num() + (rel ? px : 0); cmds.push(1, hx, py); px = hx;
            } else if (C === 'V') {
              var vy2 = num() + (rel ? py : 0); cmds.push(1, px, vy2); py = vy2;
            } else if (C === 'C') {
              var c1x = num() + (rel ? px : 0), c1y = num() + (rel ? py : 0);
              var c2x = num() + (rel ? px : 0), c2y = num() + (rel ? py : 0);
              var ex = num() + (rel ? px : 0), ey = num() + (rel ? py : 0);
              cmds.push(3, c1x, c1y, c2x, c2y, ex, ey); rcx = c2x; rcy = c2y; px = ex; py = ey;
            } else if (C === 'S') {
              var r1x = (prev === 'C' || prev === 'S') ? 2 * px - rcx : px;
              var r1y = (prev === 'C' || prev === 'S') ? 2 * py - rcy : py;
              var s2x = num() + (rel ? px : 0), s2y = num() + (rel ? py : 0);
              var sex = num() + (rel ? px : 0), sey = num() + (rel ? py : 0);
              cmds.push(3, r1x, r1y, s2x, s2y, sex, sey); rcx = s2x; rcy = s2y; px = sex; py = sey;
            } else if (C === 'Q') {
              var qcx = num() + (rel ? px : 0), qcy = num() + (rel ? py : 0);
              var qex = num() + (rel ? px : 0), qey = num() + (rel ? py : 0);
              cmds.push(2, qcx, qcy, qex, qey); rcx = qcx; rcy = qcy; px = qex; py = qey;
            } else if (C === 'T') {
              var tcx = (prev === 'Q' || prev === 'T') ? 2 * px - rcx : px;
              var tcy = (prev === 'Q' || prev === 'T') ? 2 * py - rcy : py;
              var tex = num() + (rel ? px : 0), tey = num() + (rel ? py : 0);
              cmds.push(2, tcx, tcy, tex, tey); rcx = tcx; rcy = tcy; px = tex; py = tey;
            } else if (C === 'A') {
              var arx = num(), ary = num(), rot = num(), laf = num(), sf = num();
              var aex = num() + (rel ? px : 0), aey = num() + (rel ? py : 0);
              __svgArc(cmds, px, py, arx, ary, rot, laf, sf, aex, aey); px = aex; py = aey;
            } else { break; }
            prev = C;
          }
        };
        globalThis.Path2D = function Path2D(init) {
          this.__cmds = [];
          if (init && init.__cmds) { this.__cmds = init.__cmds.slice(); }
          else if (typeof init === 'string') { __parseSvgPath(this.__cmds, init); }
        };
        var PP = globalThis.Path2D.prototype;
        PP.moveTo = function (x, y) { this.__cmds.push(0, +x || 0, +y || 0); };
        PP.lineTo = function (x, y) { this.__cmds.push(1, +x || 0, +y || 0); };
        PP.quadraticCurveTo = function (cx, cy, x, y) { this.__cmds.push(2, +cx || 0, +cy || 0, +x || 0, +y || 0); };
        PP.bezierCurveTo = function (a, b, c, d, e, f) { this.__cmds.push(3, +a || 0, +b || 0, +c || 0, +d || 0, +e || 0, +f || 0); };
        PP.rect = function (x, y, w, h) { this.__cmds.push(5, +x || 0, +y || 0, +w || 0, +h || 0); };
        PP.roundRect = function (x, y, w, h) { this.__cmds.push(5, +x || 0, +y || 0, +w || 0, +h || 0); };
        PP.closePath = function () { this.__cmds.push(4); };
        PP.arc = function (cx, cy, r, a0, a1, ccw) { __arcCmds(this.__cmds, cx, cy, r, a0, a1, ccw); };
        PP.ellipse = function (cx, cy, rx, ry, rot, a0, a1, ccw) {
          __arcCmds(this.__cmds, cx, cy, Math.max(+rx || 0, +ry || 0), a0, a1, ccw);
        };
        PP.arcTo = function (x1, y1, x2, y2) { this.lineTo(x1, y1); this.lineTo(x2, y2); };
        // `addPath(path, transform?)` — append another path, optionally through a DOMMatrix. Under a
        // transform each coordinate pair is mapped; a `rect` op becomes a closed 4-line polygon because
        // a rotated/skewed rectangle is no longer axis-aligned.
        PP.addPath = function (path, tf) {
          if (!path || !path.__cmds) { return; }
          var src = path.__cmds;
          if (!tf) { for (var j = 0; j < src.length; j++) { this.__cmds.push(src[j]); } return; }
          var a = tf.a, b = tf.b, c = tf.c, d = tf.d, e = tf.e, f = tf.f;
          var self = this;
          var tx = function (x, y) { return [a * x + c * y + e, b * x + d * y + f]; };
          var k = 0;
          while (k < src.length) {
            var op = src[k++];
            if (op === 0 || op === 1) { var p = tx(src[k], src[k + 1]); self.__cmds.push(op, p[0], p[1]); k += 2; }
            else if (op === 2) { var p1 = tx(src[k], src[k + 1]), p2 = tx(src[k + 2], src[k + 3]); self.__cmds.push(2, p1[0], p1[1], p2[0], p2[1]); k += 4; }
            else if (op === 3) { var q1 = tx(src[k], src[k + 1]), q2 = tx(src[k + 2], src[k + 3]), q3 = tx(src[k + 4], src[k + 5]); self.__cmds.push(3, q1[0], q1[1], q2[0], q2[1], q3[0], q3[1]); k += 6; }
            else if (op === 4) { self.__cmds.push(4); }
            else if (op === 5) {
              var rx = src[k], ry = src[k + 1], rw = src[k + 2], rh = src[k + 3]; k += 4;
              var c0 = tx(rx, ry), c1 = tx(rx + rw, ry), c2 = tx(rx + rw, ry + rh), c3 = tx(rx, ry + rh);
              self.__cmds.push(0, c0[0], c0[1], 1, c1[0], c1[1], 1, c2[0], c2[1], 1, c3[0], c3[1], 4);
            }
          }
        };
      }

      // `createImageBitmap` — decode/snapshot a drawable into an `ImageBitmap` you hand back to
      // `ctx.drawImage(bmp, …)`. Games/texture uploaders (Pixi/Three), image editors and tile
      // renderers call `createImageBitmap(imgOrCanvas).then(b => ctx.drawImage(b, …))` to get a
      // ready-to-blit source without an intermediate element. It was ABSENT, so the call threw
      // `createImageBitmap is not a function`. Our image-source registry is keyed by NODE, and both
      // `<img>` (decoded bytes) and `<canvas>` (live bitmap) already publish pixels under their node
      // id — so a bitmap of one of those sources is just that node id plus an optional crop rect, with
      // ZERO new decode path. `ctx.drawImage` already accepts anything carrying `__nodeId`.
      if (typeof globalThis.ImageBitmap === 'undefined') {
        globalThis.ImageBitmap = function ImageBitmap() { throw new TypeError('Illegal constructor'); };
      }
      if (typeof globalThis.createImageBitmap === 'undefined') {
        globalThis.createImageBitmap = function (source, sx, sy, sw, sh) {
          var args = arguments;
          return new Promise(function (resolve, reject) {
            if (!source) { reject(new TypeError('createImageBitmap: the source is null')); return; }
            var id = source.__nodeId;
            // Blob / ImageData / SVG-image sources need a real decode-to-pixels path we do not have
            // yet — reject LOUDLY (an unhandled rejection or a caught error) rather than hand back a
            // silently-blank bitmap, which is the worse shape of failure. The honest follow-on.
            if (id == null) {
              var msg = 'createImageBitmap: Blob/ImageData sources are not decodable yet';
              reject(typeof DOMException !== 'undefined' ? new DOMException(msg, 'InvalidStateError') : new Error(msg));
              return;
            }
            // The source's own base rect: a source that is ITSELF a cropped ImageBitmap composes.
            var baseX = 0, baseY = 0, fullW = 0, fullH = 0;
            if (source.__crop) { baseX = source.__crop[0]; baseY = source.__crop[1]; fullW = source.__crop[2]; fullH = source.__crop[3]; }
            else if (typeof source.__cvSourceSize === 'function') {
              var sz = source.__cvSourceSize(id);
              if (sz) { fullW = sz[0]; fullH = sz[1]; }
            }
            if (!fullW) { fullW = source.naturalWidth || source.width || 0; fullH = source.naturalHeight || source.height || 0; }
            var bmp = Object.create(globalThis.ImageBitmap.prototype);
            bmp.__nodeId = id;
            // The crop overload: `createImageBitmap(source, sx, sy, sw, sh)`. The rect is relative to
            // the source's own base, so offset by (baseX, baseY) into the underlying node's pixels.
            if (args.length >= 5 && typeof args[1] === 'number') {
              var cx = baseX + (+sx || 0), cy = baseY + (+sy || 0), cw = +sw || 0, ch = +sh || 0;
              bmp.__crop = [cx, cy, cw, ch];
              bmp.width = Math.abs(cw); bmp.height = Math.abs(ch);
            } else {
              if (source.__crop) { bmp.__crop = source.__crop.slice(); }
              bmp.width = fullW; bmp.height = fullH;
            }
            // `close()` releases the handle — after it, the bitmap draws nothing (spec: detached).
            bmp.close = function () { this.__nodeId = null; this.width = 0; this.height = 0; };
            resolve(bmp);
          });
        };
      }

      // `URLPattern` — the URL matcher SPA routers and Service Worker routing use to dispatch a request
      // by shape: `new URLPattern({ pathname: '/users/:id' }).exec(url).pathname.groups.id`. It was
      // absent, so `new URLPattern(...)` threw. This is a real (honest) matcher for the PATHNAME
      // component — the one routers actually key on — compiling `:name` to a named capture and `*` to a
      // greedy wildcard, with `.test()` and `.exec()`. Other components (protocol/hostname/search) are
      // matched permissively; full multi-component matching is the honest follow-on noted in the wiki.
      if (typeof globalThis.URLPattern === 'undefined') {
        var __compilePattern = function (pattern) {
          var names = [], rx = '', wild = 0, i = 0;
          while (i < pattern.length) {
            var ch = pattern.charAt(i);
            if (ch === ':') {
              var j = i + 1, name = '';
              while (j < pattern.length && /[A-Za-z0-9_]/.test(pattern.charAt(j))) { name += pattern.charAt(j); j++; }
              names.push(name); rx += '([^/]+)'; i = j;
            } else if (ch === '*') {
              names.push(String(wild++)); rx += '(.*)'; i++;
            } else {
              rx += ch.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'); i++;
            }
          }
          return { regex: new RegExp('^' + rx + '$'), names: names };
        };
        var __pathnameOf = function (input) {
          if (input == null) { return '/'; }
          if (typeof input === 'string') {
            try { return new globalThis.URL(input, 'https://x.invalid/').pathname; }
            catch (e) { return input; }   // a bare pathname like '/a/b'
          }
          return (input.pathname != null) ? input.pathname : '/';
        };
        globalThis.URLPattern = function URLPattern(init) {
          if (typeof init === 'string') { init = { pathname: init }; }
          init = init || {};
          this.pathname = (init.pathname != null) ? init.pathname : '*';
          this.__c = __compilePattern(this.pathname);
        };
        globalThis.URLPattern.prototype.test = function (input) {
          return this.__c.regex.test(__pathnameOf(input));
        };
        globalThis.URLPattern.prototype.exec = function (input) {
          var path = __pathnameOf(input);
          var m = this.__c.regex.exec(path);
          if (!m) { return null; }
          var groups = {};
          for (var k = 0; k < this.__c.names.length; k++) { groups[this.__c.names[k]] = m[k + 1]; }
          return { pathname: { input: path, groups: groups } };
        };
      }

      // `TextEncoder`/`TextDecoder` — UTF-8 only, which is what the web is.
      if (typeof globalThis.TextEncoder === 'undefined') {
        globalThis.TextEncoder = function TextEncoder(){ this.encoding = 'utf-8'; };
        globalThis.TextEncoder.prototype.encode = function(str) {
          str = String(str === undefined ? '' : str);
          var out = [], i, c;
          for (i = 0; i < str.length; i++) {
            c = str.charCodeAt(i);
            if (c < 0x80) { out.push(c); }
            else if (c < 0x800) { out.push(0xc0 | (c >> 6), 0x80 | (c & 63)); }
            else if (c >= 0xd800 && c <= 0xdbff && i + 1 < str.length) {
              var c2 = str.charCodeAt(++i);
              var cp = 0x10000 + ((c - 0xd800) << 10) + (c2 - 0xdc00);
              out.push(0xf0 | (cp >> 18), 0x80 | ((cp >> 12) & 63), 0x80 | ((cp >> 6) & 63), 0x80 | (cp & 63));
            } else { out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63)); }
          }
          return new Uint8Array(out);
        };
        // The `label` used to be IGNORED — every TextDecoder decoded UTF-8, so `new
        // TextDecoder('latin1')` or `'utf-16le'` returned mojibake on the legacy/Windows and UTF-16
        // content that is still all over the web (Windows-authored CSV/HTML, `.decode()` of a
        // non-UTF-8 response, binary protocols that frame text as UTF-16). Now the label is normalised
        // to one of the encodings we implement; an unknown label falls back to UTF-8 (lenient rather
        // than the spec's RangeError, so nothing that limped before newly throws).
        globalThis.TextDecoder = function TextDecoder(label, options){
          var norm = String(label == null ? 'utf-8' : label).trim().toLowerCase();
          var enc;
          if (norm === 'utf-8' || norm === 'utf8' || norm === 'unicode-1-1-utf-8' || norm === '') { enc = 'utf-8'; }
          else if (norm === 'utf-16' || norm === 'utf-16le' || norm === 'ucs-2' || norm === 'unicode' || norm === 'csunicode') { enc = 'utf-16le'; }
          else if (norm === 'utf-16be' || norm === 'unicodefffe') { enc = 'utf-16be'; }
          else if (norm === 'latin1' || norm === 'iso-8859-1' || norm === 'iso8859-1' || norm === 'iso88591'
                   || norm === 'l1' || norm === 'latin-1' || norm === 'cp819' || norm === 'ibm819'
                   || norm === 'iso-ir-100' || norm === 'windows-1252' || norm === 'cp1252' || norm === 'x-cp1252'
                   || norm === 'ansi_x3.4-1968' || norm === 'ascii' || norm === 'us-ascii') { enc = 'windows-1252'; }
          else { enc = 'utf-8'; } // unsupported label → decode as UTF-8 (strictly more capable than the old ignore)
          // The `encoding` attribute reports the canonical name (utf-16le collapses the utf-16/ucs-2 aliases).
          this.encoding = (enc === 'windows-1252') ? 'windows-1252' : enc;
          this.__enc = enc;
          this.__tail = null;
          this.fatal = !!(options && options.fatal);
          this.ignoreBOM = !!(options && options.ignoreBOM);
        };
        // `decode(chunk, {stream: true})` — **the streaming contract, and it is not optional.**
        // A network chunk boundary lands wherever the wire put it, which is routinely in the MIDDLE
        // of a multi-byte character: "café" split after 0xC3 leaves a lead byte with no continuation.
        // Decoding each chunk independently turns that into U+FFFD and silently corrupts the text —
        // so with `{stream:true}` we hold the incomplete trailing sequence back and prepend it to the
        // next call. Every streaming client on the web passes this flag; without support for it the
        // whole `response.body` path mangles any non-ASCII answer.
        globalThis.TextDecoder.prototype.decode = function(buf, opts) {
          var streaming = !!(opts && opts.stream);
          var input = buf ? (buf instanceof Uint8Array ? buf : new Uint8Array(buf)) : new Uint8Array(0);
          var b = input;
          if (this.__tail && this.__tail.length) {
            b = new Uint8Array(this.__tail.length + input.length);
            b.set(this.__tail, 0);
            b.set(input, this.__tail.length);
          }
          this.__tail = null;
          var end = b.length;
          var enc = this.__enc || 'utf-8';

          // ── windows-1252 (the latin1/iso-8859-1 family): one byte per character, no partial
          // sequences, so streaming needs nothing held back. 0x00-0x7F and 0xA0-0xFF map straight to
          // the code point equal to the byte; 0x80-0x9F are the CP1252 punctuation/symbol block (€ ' " —
          // … ™ etc.), the difference that makes it windows-1252 and not raw latin1.
          if (enc === 'windows-1252') {
            var hi = [0x20AC,0x81,0x201A,0x192,0x201E,0x2026,0x2020,0x2021,0x2C6,0x2030,0x160,0x2039,0x152,0x8D,0x17D,0x8F,
                      0x90,0x2018,0x2019,0x201C,0x201D,0x2022,0x2013,0x2014,0x2DC,0x2122,0x161,0x203A,0x153,0x9D,0x17E,0x178];
            var s1 = '';
            for (var j = 0; j < end; j++) {
              var by = b[j];
              s1 += String.fromCharCode((by >= 0x80 && by <= 0x9F) ? hi[by - 0x80] : by);
            }
            return s1;
          }

          // ── UTF-16 (LE or BE): two bytes per code unit. Surrogate PAIRS are already the JS string's
          // native form, so each 16-bit unit is emitted as-is. A trailing ODD byte under {stream:true}
          // is an incomplete unit — hold it for the next call.
          if (enc === 'utf-16le' || enc === 'utf-16be') {
            var le = (enc === 'utf-16le');
            if (streaming && (end & 1)) { this.__tail = new Uint8Array(b.subarray(end - 1, end)); end -= 1; }
            var s2 = '';
            for (var k = 0; k + 1 < end; k += 2) {
              var unit = le ? (b[k] | (b[k + 1] << 8)) : ((b[k] << 8) | b[k + 1]);
              s2 += String.fromCharCode(unit);
            }
            return s2;
          }

          // ── UTF-8 (default). Hold an incomplete trailing multi-byte sequence under {stream:true}.
          if (streaming) {
            // Walk back over the trailing continuation bytes (10xxxxxx) to the lead byte. If that
            // sequence is short of the length its lead byte announces, it is incomplete — hold it.
            var start = end - 1, steps = 0;
            while (start >= 0 && steps < 4) {
              var lead = b[start];
              if ((lead & 0xc0) !== 0x80) {
                var need = lead < 0x80 ? 1 : lead < 0xe0 ? 2 : lead < 0xf0 ? 3 : 4;
                if (end - start < need) { this.__tail = new Uint8Array(b.subarray(start, end)); end = start; }
                break;
              }
              start--; steps++;
            }
          }
          var s = '', i = 0;
          while (i < end) {
            var c = b[i++];
            if (c < 0x80) { s += String.fromCharCode(c); }
            else if (c < 0xe0) { s += String.fromCharCode(((c & 31) << 6) | (b[i++] & 63)); }
            else if (c < 0xf0) { s += String.fromCharCode(((c & 15) << 12) | ((b[i++] & 63) << 6) | (b[i++] & 63)); }
            else {
              var cp = ((c & 7) << 18) | ((b[i++] & 63) << 12) | ((b[i++] & 63) << 6) | (b[i++] & 63);
              cp -= 0x10000;
              s += String.fromCharCode(0xd800 + (cp >> 10), 0xdc00 + (cp & 1023));
            }
          }
          return s;
        };
      }

      // **`btoa` / `atob`** — base64. Used constantly: data URLs, JWT decoding, image inlining, every
      // "encode this small thing into a string" on the web.
      if (typeof globalThis.btoa === 'undefined') {
        var B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
        globalThis.btoa = function(input) {
          var str = String(input), out = '', i = 0;
          while (i < str.length) {
            var c1 = str.charCodeAt(i++), c2 = str.charCodeAt(i++), c3 = str.charCodeAt(i++);
            if (c1 > 255 || c2 > 255 || c3 > 255) {
              throw new Error("btoa: string contains characters outside of the Latin1 range");
            }
            var e1 = c1 >> 2;
            var e2 = ((c1 & 3) << 4) | (isNaN(c2) ? 0 : (c2 >> 4));
            var e3 = isNaN(c2) ? 64 : (((c2 & 15) << 2) | (isNaN(c3) ? 0 : (c3 >> 6)));
            var e4 = isNaN(c3) ? 64 : (c3 & 63);
            out += B64.charAt(e1) + B64.charAt(e2) +
                   (e3 === 64 ? '=' : B64.charAt(e3)) + (e4 === 64 ? '=' : B64.charAt(e4));
          }
          return out;
        };
        globalThis.atob = function(input) {
          var str = String(input).replace(/[=]+$/, ''), out = '', bits = 0, acc = 0;
          for (var i = 0; i < str.length; i++) {
            var v = B64.indexOf(str.charAt(i));
            if (v < 0) { continue; }
            acc = (acc << 6) | v; bits += 6;
            if (bits >= 8) { bits -= 8; out += String.fromCharCode((acc >> bits) & 0xff); }
          }
          return out;
        };
      }

      // Dialogs. A renderer has no user to ask, and **silently returning the wrong answer is worse
      // than doing nothing**: `confirm()` returning `true` by default would let a page believe the user
      // agreed to something. `false`/`null` is the honest, safe answer, and it is logged.
      if (typeof globalThis.alert === 'undefined') {
        // FL.A1.d: the host answers (see `__dialog`): armed by the agent's `dialog` tool, else the safe default.
        var __dlg = function (k, m) { try { return __dialog(k, String(m === undefined ? '' : m)); } catch (e) { return '0'; } };
        globalThis.alert = function(m){ __dlg('alert', m); };
        globalThis.confirm = function(m){ return __dlg('confirm', m) === '1'; };
        globalThis.prompt = function(m, d){
          var r = __dlg('prompt', m);
          if (r === '0') return null;
          if (r.charAt(0) === '\u0001') return r.slice(1);
          return d === undefined ? '' : String(d);
        };
      }
      if (typeof globalThis.postMessage === 'undefined') {
        globalThis.postMessage = function(){};
      }
      // `reportError(e)` — the WHATWG global whose ENTIRE definition is *"report the exception to the
      // global scope"*, i.e. fire `onerror` and dispatch `error`. This was a console line and nothing
      // else, so **the page's own handler never ran**: that handler is every telemetry client, every
      // React error boundary, every retry path on the web. Tick 599's probe pinned this row `WORKS`
      // because `typeof reportError` answered `function` — PRESENCE standing in for BEHAVIOUR, the
      // false-YES class, and the reason a page can be told yes and take the degraded path anyway.
      //
      // There is exactly one implementation of *reporting an exception* here and it is
      // `__reportError`; this delegates rather than growing a second copy that drifts. Late-bound on
      // purpose — `__reportError` is installed further down this same prelude.
      if (typeof globalThis.reportError === 'undefined') {
        globalThis.reportError = function(e){
          try {
            if (typeof globalThis.__reportError === 'function') { globalThis.__reportError(e); return; }
            __hostLog('warn', 'reportError: ' + e);
          } catch(x){}
        };
      }

      // `crypto.getRandomValues` / `crypto.randomUUID` are everywhere (React keys, request ids,
      // session tokens, cache busting). They must be CRYPTOGRAPHICALLY secure — the old shim filled
      // both from `Math.random()`, a non-cryptographic PRNG, so every token a page minted was
      // predictable. Entropy comes from the host OS CSPRNG via `__cryptoRandomHex`; the fill is
      // per-BYTE (so a Uint32Array gets full 32-bit values, not the old 0..255) and `randomUUID`
      // sets the RFC 4122 version (4) and variant (10xx) bits so it emits a *valid* v4 UUID.
      // `window.name`: a string that always exists. Without it a strict-mode `name = x` throws
      // `ReferenceError: assignment to undeclared variable name` (h78 mapquest, its ad loader).
      if (!('name' in globalThis)) {
        var __windowName = '';
        Object.defineProperty(globalThis, 'name', { configurable: true, enumerable: true,
          get: function () { return __windowName; },
          set: function (v) { __windowName = String(v); } });
      }
      if (typeof globalThis.crypto === 'undefined') {
        var __mkCryptoErr = function(name, msg) {
          try { return new DOMException(msg, name); }
          catch (e) { var er = new Error(msg); er.name = name; return er; }
        };
        // The integer ArrayBufferView types WebCrypto accepts; a Float*/DataView/plain array throws.
        var __INT_VIEWS = {
          Int8Array: 1, Uint8Array: 1, Uint8ClampedArray: 1,
          Int16Array: 1, Uint16Array: 1, Int32Array: 1, Uint32Array: 1,
          BigInt64Array: 1, BigUint64Array: 1
        };
        // The view's type is its internal slot, read through %TypedArray%'s own `@@toStringTag` getter
        // (undefined for anything else). `constructor.name` is page-controlled: a `Buffer` polyfill or
        // any `class X extends Uint8Array` was rejected, which blanked walmart.com and tiktok.com.
        var __viewTag = Object.getOwnPropertyDescriptor(
          Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get;
        // Hash `bytes` with the host's pure-Rust digest, returning a Uint8Array. The building block for
        // HMAC below (which is just SHA over key-padded blocks — a standard composition of the existing
        // correct hash, NOT a hand-rolled primitive).
        var __digestBytes = function(algo, bytes) {
          var ih = '';
          for (var i = 0; i < bytes.length; i++) { ih += ('0' + bytes[i].toString(16)).slice(-2); }
          var oh = __subtleDigestHex(algo, ih);
          var out = new Uint8Array(oh.length / 2);
          for (var j = 0; j < out.length; j++) { out[j] = parseInt(oh.slice(j * 2, j * 2 + 2), 16); }
          return out;
        };
        // HMAC (RFC 2104): H((k⊕opad) || H((k⊕ipad) || msg)), key hashed/zero-padded to the block size.
        var __hmac = function(algo, keyBytes, msgBytes) {
          var B = (algo === 'SHA-384' || algo === 'SHA-512') ? 128 : 64;
          var key = keyBytes;
          if (key.length > B) { key = __digestBytes(algo, key); }
          var k = new Uint8Array(B);
          k.set(key);
          var inner = new Uint8Array(B + msgBytes.length);
          for (var i = 0; i < B; i++) { inner[i] = k[i] ^ 0x36; }
          inner.set(msgBytes, B);
          var innerHash = __digestBytes(algo, inner);
          var outer = new Uint8Array(B + innerHash.length);
          for (var j = 0; j < B; j++) { outer[j] = k[j] ^ 0x5c; }
          outer.set(innerHash, B);
          return __digestBytes(algo, outer);
        };
        var __asBytes = function(v) {
          if (v instanceof ArrayBuffer) { return new Uint8Array(v); }
          if (v && v.buffer instanceof ArrayBuffer) { return new Uint8Array(v.buffer, v.byteOffset, v.byteLength); }
          throw new TypeError('not a BufferSource');
        };
        var __hashName = function(algorithm) {
          var h = algorithm && (algorithm.hash || algorithm);
          return String((h && h.name) || h || 'SHA-256').toUpperCase();
        };
        globalThis.crypto = {
          getRandomValues: function(a) {
            if (!__INT_VIEWS[__viewTag.call(a)]) {
              throw __mkCryptoErr('TypeMismatchError',
                "Failed to execute 'getRandomValues' on 'Crypto': the provided ArrayBufferView is not an integer-typed array");
            }
            if (a.byteLength > 65536) {
              throw __mkCryptoErr('QuotaExceededError',
                "Failed to execute 'getRandomValues' on 'Crypto': the ArrayBufferView's byte length (" +
                a.byteLength + ") exceeds the number of bytes of entropy available via this API (65536)");
            }
            if (a.byteLength === 0) { return a; }
            var hex = __cryptoRandomHex(a.byteLength);
            if (hex.length !== a.byteLength * 2) {
              throw __mkCryptoErr('OperationError',
                "Failed to execute 'getRandomValues' on 'Crypto': the platform CSPRNG is unavailable");
            }
            // Write through a byte view so EVERY element byte is random, whatever the element width.
            var bytes = new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
            for (var i = 0; i < bytes.length; i++) {
              bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
            }
            return a;
          },
          randomUUID: function() {
            var hex = __cryptoRandomHex(16);
            if (hex.length !== 32) {
              throw __mkCryptoErr('OperationError',
                "Failed to execute 'randomUUID' on 'Crypto': the platform CSPRNG is unavailable");
            }
            var b = new Array(16);
            for (var i = 0; i < 16; i++) { b[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16); }
            b[6] = (b[6] & 0x0f) | 0x40;   // RFC 4122 §4.4 — version nibble = 4
            b[8] = (b[8] & 0x3f) | 0x80;   // RFC 4122 §4.4 — variant bits = 10xx
            var h = '0123456789abcdef', s = '';
            for (var i = 0; i < 16; i++) {
              s += h[(b[i] >> 4) & 0xf] + h[b[i] & 0xf];
              if (i === 3 || i === 5 || i === 7 || i === 9) { s += '-'; }
            }
            return s;
          },
          // SubtleCrypto — the digest slice. `crypto.subtle.digest(algo, data)` is what Subresource
          // Integrity checks, content-addressed caches and many auth libraries call; without it,
          // `crypto.subtle` was `undefined` and `crypto.subtle.digest(...)` threw. Hashing runs in the
          // host (`__subtleDigestHex`, pure-Rust RustCrypto) and the result is wrapped in a resolved
          // Promise, matching the async signature real code awaits. Only digest is provided — sign /
          // encrypt / deriveKey stay absent (honestly, so a page's `if (crypto.subtle.encrypt)` guard
          // takes its fallback rather than getting a broken stub).
          subtle: {
            digest: function(algorithm, data) {
              var name = String((typeof algorithm === 'string') ? algorithm : (algorithm && algorithm.name) || '').toUpperCase();
              var NORM = {
                'SHA-1': 'SHA-1', 'SHA1': 'SHA-1', 'SHA-256': 'SHA-256', 'SHA256': 'SHA-256',
                'SHA-384': 'SHA-384', 'SHA384': 'SHA-384', 'SHA-512': 'SHA-512', 'SHA512': 'SHA-512'
              };
              var algo = NORM[name];
              if (!algo) { return Promise.reject(__mkCryptoErr('NotSupportedError', "Unrecognized algorithm name: " + name)); }
              var bytes;
              try {
                if (data instanceof ArrayBuffer) { bytes = new Uint8Array(data); }
                else if (data && data.buffer instanceof ArrayBuffer) { bytes = new Uint8Array(data.buffer, data.byteOffset, data.byteLength); }
                else { return Promise.reject(new TypeError("Failed to execute 'digest' on 'SubtleCrypto': data is not a BufferSource")); }
              } catch (e) { return Promise.reject(e); }
              var ih = '';
              for (var i = 0; i < bytes.length; i++) { ih += ('0' + bytes[i].toString(16)).slice(-2); }
              var oh = __subtleDigestHex(algo, ih);
              if (oh.length === 0) { return Promise.reject(__mkCryptoErr('OperationError', "digest failed")); }
              var out = new ArrayBuffer(oh.length / 2), ov = new Uint8Array(out);
              for (var j = 0; j < ov.length; j++) { ov[j] = parseInt(oh.slice(j * 2, j * 2 + 2), 16); }
              return Promise.resolve(out);
            },
            // `importKey('raw', keyBytes, {name:'HMAC', hash:'SHA-256'}, ...)` — the key half of the
            // HMAC path every webhook-signature check and HS256 JWT verifier uses. Returns a CryptoKey
            // holding the raw secret. Only raw HMAC keys are supported (asymmetric/derive stay absent).
            importKey: function(format, keyData, algorithm, extractable, keyUsages) {
              var name = String((algorithm && algorithm.name) || algorithm || '').toUpperCase();
              if (name !== 'HMAC' && name !== 'HKDF') { return Promise.reject(__mkCryptoErr('NotSupportedError', 'Only HMAC/HKDF importKey is supported: ' + name)); }
              if (String(format) !== 'raw') { return Promise.reject(__mkCryptoErr('NotSupportedError', "Only 'raw' key format is supported")); }
              var kb;
              try { kb = __asBytes(keyData); } catch (e) { return Promise.reject(new TypeError('keyData is not a BufferSource')); }
              var alg = (name === 'HKDF') ? { name: 'HKDF' } : { name: 'HMAC', hash: { name: __hashName(algorithm) } };
              return Promise.resolve({
                type: 'secret', extractable: !!extractable, algorithm: alg,
                usages: (keyUsages || []).slice(), __raw: kb
              });
            },
            // `deriveBits({name:'HKDF', hash, salt, info}, key, lengthBits)` — HKDF (RFC 5869), the key
            // derivation modern protocols and token schemes use to expand one secret into keying
            // material. It is Extract-then-Expand, both built on the HMAC above — so, like HMAC, a pure
            // composition of the existing hash, gate-verified against the RFC 5869 known-answer vectors.
            deriveBits: function(algorithm, key, length) {
              var name = String((algorithm && algorithm.name) || '').toUpperCase();
              if (name !== 'HKDF') { return Promise.reject(__mkCryptoErr('NotSupportedError', 'Only HKDF deriveBits is supported: ' + name)); }
              try {
                var hash = __hashName(algorithm);
                var hlen = ({ 'SHA-1': 20, 'SHA-256': 32, 'SHA-384': 48, 'SHA-512': 64 })[hash] || 32;
                var salt = algorithm.salt ? __asBytes(algorithm.salt) : new Uint8Array(hlen);
                var info = algorithm.info ? __asBytes(algorithm.info) : new Uint8Array(0);
                var L = (length || 0) / 8;
                var prk = __hmac(hash, salt, key.__raw);        // Extract
                var okm = new Uint8Array(L), t = new Uint8Array(0), pos = 0, i = 1;
                while (pos < L) {                               // Expand
                  var input = new Uint8Array(t.length + info.length + 1);
                  input.set(t); input.set(info, t.length); input[t.length + info.length] = i;
                  t = __hmac(hash, prk, input);
                  var take = Math.min(t.length, L - pos);
                  okm.set(t.subarray(0, take), pos);
                  pos += take; i++;
                }
                var out = new ArrayBuffer(L);
                new Uint8Array(out).set(okm);
                return Promise.resolve(out);
              } catch (e) { return Promise.reject(e); }
            },
            // `sign('HMAC', key, data)` → the MAC as an ArrayBuffer. Composes the host SHA (RustCrypto)
            // into HMAC — provably correct against the RFC 4231 test vectors the gate checks.
            sign: function(algorithm, key, data) {
              var name = String((algorithm && algorithm.name) || algorithm || '').toUpperCase();
              if (name !== 'HMAC') { return Promise.reject(__mkCryptoErr('NotSupportedError', 'Only HMAC sign is supported: ' + name)); }
              try {
                var mac = __hmac(__hashName(key.algorithm), key.__raw, __asBytes(data));
                var out = new ArrayBuffer(mac.length);
                new Uint8Array(out).set(mac);
                return Promise.resolve(out);
              } catch (e) { return Promise.reject(e); }
            },
            // `verify('HMAC', key, signature, data)` → boolean. Recomputes the MAC and compares in
            // constant time (a timing-variable compare is a classic signature-check flaw).
            verify: function(algorithm, key, signature, data) {
              return this.sign(algorithm, key, data).then(function(expected) {
                var a = new Uint8Array(expected), b;
                try { b = __asBytes(signature); } catch (e) { return false; }
                if (a.length !== b.length) { return false; }
                var diff = 0;
                for (var i = 0; i < a.length; i++) { diff |= a[i] ^ b[i]; }
                return diff === 0;
              });
            }
          }
        };
      }

      // ── HTML Constraint Validation (the form-validity API). Every validation library — the browser's
      // own native validation, React Hook Form, Formik, VeeValidate — reads `el.validity.valueMissing`,
      // calls `form.checkValidity()`, and listens for the `invalid` event. All of it was ABSENT:
      // `input.checkValidity` was `undefined`, so `if (!input.checkValidity())` is a TypeError that takes
      // the submit handler with it, and the form silently cannot submit. Defined once on the shared
      // HTMLElement prototype (built in Rust, see dom_bindings::dom_protos) so every element inherits it;
      // the members read the reflected content attributes (`required`/`pattern`/`type`/`min`/`max`/
      // `minLength`/`maxLength`, all live via G_REFLECT) plus the current `value`.
      var __HP = globalThis.__protoHTMLElement;

      // `<img>.currentSrc` — the READ-ONLY URL of the image resource actually being displayed. Lazy-load,
      // lightbox, gallery and analytics libraries read it constantly to learn WHICH file loaded (and to
      // avoid re-fetching one already shown). It was absent — `'currentSrc' in img` was false — so those
      // reads got `undefined`. It is read-only (getter only), lives on `HTMLElement.prototype` like the
      // other cross-cutting members in this block (instances chain through `__HP`, not the per-tag
      // interface prototypes), and is IMG-guarded so a non-image element reads `undefined` rather than a
      // stray URL.
      //
      // ⚠⚠⚠ **IT USED TO RETURN `this.src`, AND FOR A `srcset` IMAGE THAT IS THE WRONG FILE — OR NO
      // FILE AT ALL.** The comment here claimed the engine "does not yet do srcset/`<picture>`
      // candidate selection", and that stopped being true at tick 582: `select_image_url` runs the
      // full `<picture>` → `srcset` → `src` selection and both the fetch worklist and the decode
      // worklist consume it. So the engine has known which candidate it picked all along and this
      // getter published a different answer — and `<img srcset>` with **no `src`**, which is legal
      // and is what WordPress, every CMS and every image CDN emit, published the EMPTY STRING.
      //
      // The measured cost of that empty string is the shape worth remembering: WPT's
      // `the-img-element/sizes` files read `expect = referenceImg.currentSrc` ONCE per paragraph and
      // `assert_unreached` every sibling when it is falsy — so one empty string at the top of each
      // group failed the whole group, and the directory read **0 of 795**.
      //
      // `__selectedSrc` returns `null` (not `''`) when the element made no source-set choice, which
      // is what lets the `src` fallback stay exactly as correct as it was for every ordinary image.
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'currentSrc')) {
        Object.defineProperty(__HP, 'currentSrc', {
          configurable: true,
          get: function() {
            if (!this || this.tagName !== 'IMG') { return undefined; }
            if (typeof globalThis.__selectedSrc === 'function') {
              var chosen = globalThis.__selectedSrc(this);
              if (chosen) { return chosen; }
            }
            var s = this.getAttribute && this.getAttribute('src');
            return (s && s.trim()) ? this.src : '';
          }
        });
      }
      // ── **THE `<img>` LOADING-STATE IDL — `complete`, `naturalWidth`, `naturalHeight`, `decode()`,
      //    `sizes`.** All of them were `undefined`, and they are what a page reads to find out whether
      //    an image is ready. `img.complete` is THE check every lazy-loader, lightbox, carousel and
      //    preloader makes; `naturalWidth` is how every gallery computes an aspect ratio; `decode()`
      //    is what React/Next image components await before swapping a placeholder out.
      //
      //    The numbers existed the whole time — the engine hands every decoded bitmap to the JS side
      //    so `ctx.drawImage(img, …)` has pixels — and nothing published them. `__imgNatural` is that
      //    table, read through the ELEMENT so an `<img>` in an iframe cannot collide with the
      //    parent's node of the same id.
      //
      //    Chrome-measured:
      //
      //    ```text
      //      <img> with no src / src=""      complete true · naturalWidth 0 · currentSrc ""
      //      new Image()                     complete true
      //      i.src = 'missing.png' (sync)    complete FALSE — the fetch has not settled
      //      decode()                        returns a Promise
      //      sizes                           a string (attribute reflection)
      //    ```
      //
      //    ⚠⚠ **ONE NAMED DIVERGENCE, measured rather than discovered later:** an image whose fetch
      //    FAILED reads `complete === true` in Chrome (the fetch settled, unsuccessfully) and `false`
      //    here, because the only signal this engine publishes is the DECODED bitmap — success is
      //    recorded and failure is not. Closing it needs a failure set beside the source map, which is
      //    a different mechanism from the accessors below.
      var __imgDecoded = function (el) {
        if (!el || el.tagName !== 'IMG') { return null; }
        if (typeof globalThis.__imgNatural !== 'function') { return null; }
        try { return globalThis.__imgNatural(el); } catch (e) { return null; }
      };
      // "No source at all" is `complete` by definition — there is nothing to wait for. It is the
      // state a freshly-constructed `new Image()` is in, and a loader that polls `complete` before
      // assigning `src` depends on it being TRUE.
      var __imgHasNoSource = function (el) {
        var src = el.getAttribute && el.getAttribute('src');
        var set = el.getAttribute && el.getAttribute('srcset');
        return (!src || !src.trim()) && (!set || !set.trim());
      };
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'complete')) {
        Object.defineProperty(__HP, 'complete', {
          configurable: true,
          get: function () {
            if (!this || this.tagName !== 'IMG') { return undefined; }
            if (__imgHasNoSource(this)) { return true; }
            return !!__imgDecoded(this);
          }
        });
      }
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'naturalWidth')) {
        Object.defineProperty(__HP, 'naturalWidth', {
          configurable: true,
          get: function () {
            if (!this || this.tagName !== 'IMG') { return undefined; }
            var n = __imgDecoded(this);
            return n ? n[0] : 0;   // 0 when unavailable — Chrome's answer, not `undefined`
          }
        });
      }
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'naturalHeight')) {
        Object.defineProperty(__HP, 'naturalHeight', {
          configurable: true,
          get: function () {
            if (!this || this.tagName !== 'IMG') { return undefined; }
            var n = __imgDecoded(this);
            return n ? n[1] : 0;
          }
        });
      }
      // `decode()` — resolve once the bitmap is usable, reject with `EncodingError` when it is not.
      // ⚠ A PROMISE, always: the whole point of the API is that callers `await` it, and a method that
      // returns `undefined` makes `await img.decode()` succeed instantly on an image that has not
      // loaded — which is worse than not having it, because the placeholder swaps to nothing.
      if (__HP && typeof __HP.decode !== 'function') {
        __HP.decode = function () {
          var self = this;
          if (!self || self.tagName !== 'IMG') {
            return Promise.reject(new TypeError('decode() is only defined on an <img>'));
          }
          if (__imgDecoded(self)) { return Promise.resolve(); }
          var nid = self.__nodeId;
          var src = self.getAttribute('src');
          if (!__imgHasNoSource(self) && globalThis.__imgDecodeWaiters && __imgFailed[nid] !== src) {
            return new Promise(function (resolve, reject) {
              (__imgDecodeWaiters[nid] || (__imgDecodeWaiters[nid] = [])).push([resolve, reject]);
            });
          }
          return Promise.reject(new DOMException('The source image cannot be decoded.', 'EncodingError'));
        };
      }
      // `sizes` — a plain string reflection of the content attribute, and it was `undefined`. The
      // responsive-image code that WRITES it (`img.sizes = '100vw'`) was writing to a dead property.
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'sizes')) {
        Object.defineProperty(__HP, 'sizes', {
          configurable: true,
          get: function () {
            if (!this || (this.tagName !== 'IMG' && this.tagName !== 'SOURCE')) { return undefined; }
            var v = this.getAttribute('sizes');
            return v == null ? '' : v;
          },
          set: function (v) {
            if (!this || (this.tagName !== 'IMG' && this.tagName !== 'SOURCE')) { return; }
            this.setAttribute('sizes', String(v));
          }
        });
      }
      // `<textarea>.textLength` — the read-only code-unit length of the control's value, the number a
      // "120 / 280 characters" counter reads on every keystroke. It was undefined (a counter reading it
      // got `undefined`, then rendered "undefined / 280" or NaN'd its maths). It is exactly `value.length`
      // — `this.value` already returns a `<textarea>`'s current text — so no new state, and TEXTAREA-guarded
      // (the property is HTMLTextAreaElement-only; a non-textarea reads `undefined`). Read-only getter.
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'textLength')) {
        Object.defineProperty(__HP, 'textLength', {
          configurable: true,
          get: function() {
            if (!this || this.tagName !== 'TEXTAREA') { return undefined; }
            var v = this.value;
            return v == null ? 0 : String(v).length;
          }
        });
      }
      // ── CSS Font Loading API: `document.fonts` (tick 730) ────────────────────────────────────────
      //
      // **`await document.fonts.ready` is on 27.72% of page loads** (Blink use-counter, surface audit
      // #32) and it was `undefined` here — so the standard "wait for webfonts, THEN measure" prologue
      // threw. Measured live on `www.welt.de` at t719, as an unhandled rejection that killed its boot:
      //
      // ```text
      //   can't access property "ready", document.fonts is undefined
      //     o@module.js:1:8922  init@module.js:1:9205  ...
      // ```
      //
      // ⚠ **The dangerous direction is a promise that never settles, not one that settles early.**
      // The map's own row says so — *"a missing property throws, and a never-resolving promise HANGS
      // the app"* — which is why `ready` is a RESOLVED promise here rather than one wired to a
      // loading signal we do not have. This engine loads its faces during the load phase, before page
      // script runs, so "the fonts are done" is true by the time anything can ask.
      //
      // Chrome-measured semantics, one fixture, and the non-obvious ones are the point:
      //
      // ```text
      //   status                              'loaded'
      //   check('16px sans-serif')            true
      //   check('16px NoSuchFamily')          TRUE     <- an UNKNOWN family needs no loading
      //   check('16px Fake')  (@font-face)    false    <- a DECLARED, unloaded face
      //   check('notafont')                   THROWS SyntaxError
      //   ready resolves to                   the set itself
      // ```
      //
      // ⚠ **SCOPE, stated rather than implied.** This does not model `FontFace` objects: `size` is 0
      // and iteration is empty, where Chrome reports one entry per `@font-face`. That is a real gap
      // and it is the honest one to leave — a page that ENUMERATES the set gets nothing, which is
      // visibly empty, whereas a fabricated entry would be believed. And `check` answers **true** for
      // every parseable font, including a declared face we failed to load: false is the answer that
      // makes a page wait, and waiting is the failure mode this whole block exists to remove.
      if (typeof document !== 'undefined' && !document.fonts) {
        var __fontShorthandOk = function (font) {
          // The argument is a CSS `font` shorthand; Chrome throws SyntaxError on anything that is not
          // one. The cheap discriminator that matches on every case measured: a size followed by a
          // family. `notafont` has neither and must throw, or a typo'd call reports a confident
          // `true` and the page never finds out.
          return /(^|\s)(\d|\.)+\s*(px|pt|em|rem|%|ex|ch|vw|vh)\s+\S/.test(' ' + String(font)) ||
                 /(^|\s)(xx?-small|small|medium|large|xx?-large|smaller|larger)\s+\S/.test(' ' + String(font));
        };
        var __fontSet = {
          status: 'loaded',
          size: 0,
          onloading: null, onloadingdone: null, onloadingerror: null,
          check: function (font, _text) {
            if (!__fontShorthandOk(font)) { throw new SyntaxError("Failed to parse font: " + font); }
            return true;
          },
          load: function (font, _text) {
            if (!__fontShorthandOk(font)) {
              return Promise.reject(new SyntaxError("Failed to parse font: " + font));
            }
            return Promise.resolve([]);
          },
          // Present so a page can register faces without throwing; they are not modelled, so the set
          // stays empty rather than growing an object we would then have to keep truthful.
          add: function () { return this; },
          delete: function () { return false; },
          clear: function () {},
          forEach: function () {},
          keys: function () { return [][Symbol.iterator](); },
          values: function () { return [][Symbol.iterator](); },
          entries: function () { return [][Symbol.iterator](); },
          addEventListener: function () {}, removeEventListener: function () {},
          dispatchEvent: function () { return true; }
        };
        __fontSet[Symbol.iterator] = function () { return [][Symbol.iterator](); };
        // `ready` resolves to the SET, per spec — `document.fonts.ready.then(s => s.check(...))` is a
        // real idiom, and resolving to `undefined` breaks it one line after the wait succeeds.
        Object.defineProperty(__fontSet, 'ready', {
          configurable: true,
          get: function () { return Promise.resolve(__fontSet); }
        });
        try {
          Object.defineProperty(document, 'fonts', {
            configurable: true, enumerable: true, get: function () { return __fontSet; }
          });
        } catch (e) { document.fonts = __fontSet; }
      }

      // ── CSSOM: `<style>.sheet` and `document.styleSheets` (tick 665) ─────────────────────────────
      //
      // `typeof CSSStyleSheet === 'function'` was ALREADY true while `styleEl.sheet` was `undefined`
      // (measured, t663) — the false-presence shape: every feature detect ever written for this API
      // passes, and the page then walks into the gap. And `undefined` is not the spec's absent value:
      // `HTMLStyleElement.sheet` is `CSSStyleSheet?`, so the standard guard is `if (el.sheet === null)`,
      // which is FALSE against `undefined` — the code proceeds into the thing it just checked for.
      // That is exactly what blanks `www.agoda.com`, whose located stack (t662) reads
      // `insertRules -> getTag -> this.sheet` and then `.length` on undefined.
      //
      // **Why this can live in the prelude when tick 283's shim could not.** That attempt was reverted
      // for wanting a native accessor to reach the CASCADE. It does not need one: a `<style>`'s own
      // TEXT is the cascade's source of truth (`collect_style_sources`), and writing `textContent`
      // re-cascades through machinery that already exists — measured before writing a line of this:
      // `el.textContent = '#a { width: 222px }'` moves the box from 111px to 222px. So the CSSOM here
      // is a **view over the element's text**, not a parallel data model that would have to be kept in
      // sync with one.
      //
      // Rule splitting tracks brace DEPTH, so `@media screen { ... }` is ONE rule and not three —
      // verified on a three-rule sheet before this was written, because a naive `split('}')` would
      // report the right count for flat sheets and silently shred every responsive one.
      //
      // Scope, stated rather than implied: **`<style>` only.** `<link>.sheet` stays `undefined`, which
      // is what it is today — not `null`, because for an applied linked sheet `null` would be a lie
      // that reads as honest (t663 refused exactly that trade).
      if (__HP && !Object.getOwnPropertyDescriptor(__HP, 'sheet')) {
        // ── ⚠⚠⚠ **A STATEMENT AT-RULE ENDS AT `;`, AND THIS SPLIT ONLY EVER ENDED A RULE AT `}`.**
        //
        // `@namespace`, `@import`, `@charset` and `@layer a, b;` carry no block, so a splitter that
        // only closes on brace-depth-zero MERGES them into the rule that follows. Measured on
        // `@namespace ns url(ns); ns|e#i { color: red } div { color: blue }`:
        //
        // ```text
        //                    Chrome                          before
        //   cssRules.length  3                               2
        //   rules[0]         CSSNamespaceRule (type 10)      the merged text, type 4
        //   rules[1]         selectorText "ns|e#i"           selectorText
        //                                                    "@namespace ns url(ns); ns|e#i"
        // ```
        //
        // The damage is not the missing rule — it is that **the at-rule's text is prepended to the
        // next rule's SELECTOR**, so a sheet with any `@import` or `@namespace` has a first style
        // rule whose `selectorText` is unusable and whose `cssText` is wrong.
        // `css/cssom/serialize-namespaced-type-selectors` is 60 subtests of exactly that.
        //
        // ⚠ QUOTES ARE TRACKED, because a statement at-rule's prelude is where a top-level string
        // legitimately lives (`@import "a;b.css";`) and a `;` inside it is not a terminator. Inside
        // a block the question does not arise — `content: ";"` is at depth > 0.
        //
        // ⚠ A stray top-level `;` is not a rule: it resets the start and is dropped, which is CSS's
        // own error recovery. Only text beginning with `@` is emitted as a statement rule.
        var __splitRules = function (css) {
          var out = [], depth = 0, start = 0, q = 0;
          for (var i = 0; i < css.length; i++) {
            var ch = css[i];
            if (q) {
              if (ch === '\\') { i++; }
              else if (ch === q) { q = 0; }
              continue;
            }
            if (ch === '"' || ch === "'") { q = ch; continue; }
            if (ch === '{') { depth++; }
            else if (ch === '}') {
              depth--;
              if (depth === 0) {
                var t = css.slice(start, i + 1).trim();
                if (t) { out.push(t); }
                start = i + 1;
              }
            } else if (ch === ';' && depth === 0) {
              var st = css.slice(start, i + 1).trim();
              if (st && st.charAt(0) === '@') { out.push(st); }
              start = i + 1;
            }
          }
          var tail = css.slice(start).trim();
          if (tail) { out.push(tail); }
          return out;
        };
        // ── **A RULE'S `.style`, and it is the member that does the WORK (t1302).**
        //
        // The rule object carried `cssText`, `selectorText`, `type` and its parent links, and NO
        // `style`. So `sheet.cssRules[0].style.setProperty('color', c)` — the canonical CSSOM write,
        // and what every theme switcher, CSS-in-JS runtime and design-token editor performs — threw
        // `TypeError` on the property access, before it could reach the cascade. The rule LOOKED
        // complete, which is exactly why it survived: everything a reader inspects was right and the
        // one member that mutates anything was absent.
        //
        // ⚠ Built the same way as the rest of this bridge: **a view over the element's text, never a
        // parallel model.** Reads re-parse the rule at its INDEX from the current text, so a rule a
        // caller is holding stays live even after `__syncRules` has rebuilt the list; writes splice
        // that same index and assign `el.textContent`, which is the cascade's source of truth.

        // Split a declaration block on top-level `;` — parens are tracked so `rgb(1, 2, 3)` and
        // `url(data:...;base64,...)` are not shredded mid-value.
        var __splitDecls = function (block) {
          var out = [], depth = 0, start = 0;
          for (var i = 0; i < block.length; i++) {
            var ch = block[i];
            if (ch === '(') { depth++; }
            else if (ch === ')') { depth--; }
            else if (ch === ';' && depth === 0) {
              var t = block.slice(start, i).trim();
              if (t) { out.push(t); }
              start = i + 1;
            }
          }
          var tail = block.slice(start).trim();
          if (tail) { out.push(tail); }
          return out;
        };
        var __parseDecls = function (ruleText) {
          var a = ruleText.indexOf('{'), b = ruleText.lastIndexOf('}');
          if (a < 0) { return []; }
          var block = ruleText.slice(a + 1, b < 0 ? ruleText.length : b);
          var out = [];
          var parts = __splitDecls(block);
          for (var i = 0; i < parts.length; i++) {
            var c = parts[i].indexOf(':');
            if (c < 0) { continue; }
            var name = parts[i].slice(0, c).trim().toLowerCase();
            var value = parts[i].slice(c + 1).trim();
            var prio = '';
            var bang = /!\s*important\s*$/i;
            if (bang.test(value)) { prio = 'important'; value = value.replace(bang, '').trim(); }
            if (name) { out.push({ name: name, value: value, priority: prio }); }
          }
          return out;
        };
        var __serializeDecls = function (list) {
          var out = [];
          for (var i = 0; i < list.length; i++) {
            out.push(list[i].name + ': ' + list[i].value +
                     (list[i].priority ? ' !' + list[i].priority : ''));
          }
          return out.join('; ');
        };
        // `backgroundColor` -> `background-color`, `cssFloat` -> `float`, `webkitTransform` ->
        // `-webkit-transform`. A dashed name is already a CSS name and passes through untouched, so
        // both spellings reach the same declaration.
        var __dashed = function (prop) {
          if (prop.indexOf('-') >= 0) { return prop.toLowerCase(); }
          if (prop === 'cssFloat') { return 'float'; }
          var d = prop.replace(/[A-Z]/g, function (m) { return '-' + m.toLowerCase(); });
          if (/^(webkit|moz|ms|o)-/.test(d)) { d = '-' + d; }
          return d;
        };
        var __declOf = function (readText, writeBlock) {
          var api = {
            get cssText() { return __serializeDecls(__parseDecls(readText())); },
            set cssText(v) { writeBlock(String(v)); },
            get length() { return __parseDecls(readText()).length; },
            item: function (i) {
              var l = __parseDecls(readText());
              return l[i] === undefined ? '' : l[i].name;
            },
            getPropertyValue: function (name) {
              var d = __dashed(String(name)), l = __parseDecls(readText());
              for (var i = 0; i < l.length; i++) { if (l[i].name === d) { return l[i].value; } }
              return '';
            },
            getPropertyPriority: function (name) {
              var d = __dashed(String(name)), l = __parseDecls(readText());
              for (var i = 0; i < l.length; i++) { if (l[i].name === d) { return l[i].priority; } }
              return '';
            },
            setProperty: function (name, value, priority) {
              var d = __dashed(String(name)), l = __parseDecls(readText());
              // An empty value REMOVES the declaration (CSSOM §setProperty step 5) — a theme that
              // clears an override by assigning '' must not leave `color: ` behind, which parses as
              // nothing and would silently drop the whole rule on the next round-trip.
              if (value === null || value === undefined || String(value) === '') {
                return api.removeProperty(d);
              }
              var e = { name: d, value: String(value).trim(),
                        priority: priority ? String(priority).toLowerCase() : '' };
              var hit = false;
              for (var i = 0; i < l.length; i++) { if (l[i].name === d) { l[i] = e; hit = true; break; } }
              if (!hit) { l.push(e); }
              writeBlock(__serializeDecls(l));
            },
            removeProperty: function (name) {
              var d = __dashed(String(name)), l = __parseDecls(readText()), old = '';
              for (var i = 0; i < l.length; i++) {
                if (l[i].name === d) { old = l[i].value; l.splice(i, 1); break; }
              }
              writeBlock(__serializeDecls(l));
              return old;
            }
          };
          // ⚠ A `Proxy` rather than a fixed property list, because the IDL surface of
          // `CSSStyleDeclaration` is every CSS property there is — enumerating a subset would make
          // `rule.style.color` work and `rule.style.rowGap` silently `undefined`, which is the
          // false-presence shape this bridge exists to avoid.
          if (typeof Proxy !== 'function') { return api; }
          return new Proxy(api, {
            get: function (t, prop) {
              if (typeof prop !== 'string') { return t[prop]; }
              if (prop in t) { return t[prop]; }
              if (/^[0-9]+$/.test(prop)) { return t.item(Number(prop)); }
              return t.getPropertyValue(prop);
            },
            set: function (t, prop, value) {
              if (typeof prop === 'string' && !(prop in t)) { t.setProperty(prop, value); }
              else { t[prop] = value; }
              return true;
            },
            has: function (t, prop) {
              if (prop in t) { return true; }
              return typeof prop === 'string' && t.getPropertyValue(prop) !== '';
            },
            ownKeys: function (t) {
              var n = t.length, keys = [];
              for (var i = 0; i < n; i++) { keys.push(String(i)); }
              keys.push('length');
              return keys;
            },
            getOwnPropertyDescriptor: function (t, prop) {
              if (typeof prop === 'string' && /^[0-9]+$/.test(prop)) {
                return { value: t.item(Number(prop)), enumerable: true, configurable: true };
              }
              if (prop === 'length') {
                return { value: t.length, enumerable: false, configurable: true };
              }
              return Object.getOwnPropertyDescriptor(t, prop);
            }
          });
        };
        // ⚠ EXPOSED so the CONSTRUCTED-sheet path reuses these two rather than growing a second
        //   rule model. `new CSSStyleSheet()` had a shim whose `cssRules` was a plain array of
        //   `{cssText}` objects — no `selectorText`, no `style`, and `replaceSync` did not populate
        //   it at all. Two implementations of "what a CSS rule is" is exactly the drift this file
        //   keeps paying for elsewhere.
        globalThis.__splitRules = __splitRules;
        var __ruleOf = function (text, sheet, readText, writeBlock, writeSel, writeText) {
          var i = text.indexOf('{');
          var isAt = text.charAt(0) === '@';
          // ⚠ **THE AT-RULE TYPE IS THE KEYWORD, NOT A CONSTANT.** Every at-rule answered `4`
          // (`CSSMediaRule`), so `@namespace`, `@import`, `@font-face` and `@supports` all claimed
          // to be media rules — and `rule.type === 10` is how a script finds the namespace rule.
          // The numbers are CSSOM's legacy `CSSRule` constants.
          var AT_TYPES = {
            'media': 4, 'import': 3, 'font-face': 5, 'page': 6, 'keyframes': 7,
            'namespace': 10, 'supports': 12, 'counter-style': 11, 'layer': 4
          };
          var atType = 4;
          if (isAt) {
            var kw = /^@([-a-z]+)/i.exec(text);
            if (kw) {
              var got = AT_TYPES[kw[1].toLowerCase().replace(/^-\\w+-/, '')];
              if (got) { atType = got; }
            }
          }
          // ⚠ A STATEMENT at-rule has no selector at all — and `indexOf('{')` on
          // `@namespace ns url(ns);` is -1, which already yields `''`. Spelled out because the
          // previous version reached this line with the NEXT rule's text glued on, so the `-1`
          // branch was never taken for the case it exists for.
          var rule = {
            get cssText() { return readText ? readText() : text; },
            type: isAt ? atType : 1,
            parentStyleSheet: typeof sheet === 'function' ? sheet() : sheet,
            parentRule: null
          };
          // ⚠ **ONLY A STYLE RULE GETS A `selectorText`** — the same rule the `style` member below
          // already follows, and for the same reason. A `CSSNamespaceRule` has no selector, and
          // Chrome answers `undefined`; answering `''` is a property that EXISTS and says nothing,
          // which is the false-presence trap this file refuses elsewhere: `'selectorText' in rule`
          // is how a script tells a style rule from an at-rule.
          if (!isAt) {
            // ── ⚠⚠⚠ **`selectorText` IS A LIVE ACCESSOR, AND ASSIGNING TO IT MUST REACH THE
            //    CASCADE.** It was a plain data property: `rule.selectorText = '#t'` updated the
            //    rule OBJECT and left the sheet text — and therefore the styling — exactly as it
            //    was. Chrome-measured: after the assignment `rule.cssText` reads
            //    `#t { color: rgb(255, 0, 255); }`; ours still read `.style0 { … }`.
            //
            //    Re-selecting a rule at runtime is how a theme switcher rescopes a component, how
            //    a CSS-in-JS runtime re-keys a generated class, and how every "edit this rule"
            //    devtool-style panel works.
            //
            //    ⚠ **AN INVALID SELECTOR IS IGNORED, NOT THROWN** (CSSOM: the setter parses and, on
            //    failure, returns without changing anything). `rule.selectorText = ':gibberish'`
            //    left `:gibberish` in place here — so a page that probes selector support by
            //    assigning and reading back was told YES for every string it tried.
            //
            //    ⚠ The validity question is answered by `document.querySelectorAll` in a try/catch,
            //    which is not a shortcut: that path throws `SyntaxError` for exactly the grammar
            //    this needs (t1344), so the two surfaces cannot drift apart into disagreeing about
            //    which selectors this engine accepts. Measured against Chrome on 15 selectors —
            //    including `svg|*.style1` (an UNDECLARED namespace prefix: invalid in both) and
            //    `*|*.style1` (valid in both) — 15 of 15 agree.
            Object.defineProperty(rule, 'selectorText', {
              configurable: true,
              enumerable: true,
              get: function () {
                var cur = readText ? readText() : text;
                var j = cur.indexOf('{');
                return j < 0 ? '' : cur.slice(0, j).trim();
              },
              set: function (v) {
                var sel = String(v);
                try { document.querySelectorAll(sel); } catch (e) { return; }
                if (writeSel) { writeSel(sel); }
              }
            });
          }
          // ⚠ Only a STYLE rule gets a `style`. `CSSMediaRule` has no declaration block, and handing
          // it an empty one would answer a question the spec says to answer with `undefined`.
          if (!isAt && readText) {
            var decl = null;
            Object.defineProperty(rule, 'style', {
              configurable: true, enumerable: true,
              get: function () {
                if (!decl) { decl = __declOf(readText, writeBlock); }
                return decl;
              }
            });
          }
          // ── **A GROUPING RULE HAS ITS OWN `cssRules` (FL.H1.6.a).** Stitches (disneyplus.com) does
          // `sheet.insertRule('@media{}')`, keeps `sheet.cssRules[i]` and reads
          // `group.cssRules.length` at start-up. With no list here that threw, Next.js replaced the
          // page with its error screen, and the site painted blank. The inner list is the SAME
          // `__ruleList` the sheet uses, over this rule's block, so a rule inserted into a group
          // reaches the cascade through the element's text like any other write.
          if (isAt && i >= 0 && writeText && /^@(media|supports|layer|container|scope|starting-style)(?![-\w])/i.test(text)) {
            var inner = null;
            var innerList = function () {
              if (inner === null) {
                inner = __ruleList(function () {
                  var cur = readText(), a = cur.indexOf('{'), b = cur.lastIndexOf('}');
                  return a < 0 ? '' : cur.slice(a + 1, b > a ? b : cur.length);
                }, function (next) {
                  var cur = readText(), a = cur.indexOf('{');
                  if (a >= 0) { writeText(cur.slice(0, a + 1) + next + '}'); }
                }, sheet, rule);
              }
              return inner;
            };
            Object.defineProperty(rule, 'cssRules', {
              configurable: true, enumerable: true, get: function () { return innerList().sync(); }
            });
            rule.insertRule = function (t, index) { return innerList().insert(t, index); };
            rule.deleteRule = function (index) { innerList().remove(index); };
          }
          return rule;
        };
        globalThis.__ruleOf = __ruleOf;

        // ── **ONE LIVE `CSSRuleList` OVER A BLOCK OF RULE TEXT** — a sheet's, or a grouping rule's.
        // `read()` is the block's text now, `write(text)` stores it.
        //
        // **One list object per owner — the SAME rule as `el.sheet === el.sheet` one level up.**
        // Re-deriving a new array on every read is correctly LIVE, but any code that binds the list
        // once then reads a snapshot frozen at bind time:
        //
        //     const {cssRules} = sheet;      // ← captured here
        //     sheet.insertRule(sel + "{}");
        //     cssRules.length                // ← still 0, forever
        //
        // That destructuring is not exotic — it is what WPT's own `parsing-testcommon.js` does, so
        // **201 of the 392 subtests in `css/selectors/parsing` failed on `Sheet should have 1
        // rule`** while the selector engine was innocent and `insertRule` worked perfectly.
        //
        // **A rule keeps its identity when the list moves under it (FL.H1.6.a).** Each rule object
        // reads and writes through a `slot` holding its current index, and `insert`/`remove` shift
        // the slots with the rules. Bound to a fixed index, a held `@media` group addressed its
        // neighbour after the next `insertRule` in front of it.
        var __ruleList = function (read, write, sheet, parentRule) {
          // Held in the closure rather than as properties on the array so the list stays a clean
          // indexed collection — a `__src` expando would show up in `Object.keys`/`for…in`.
          var rules = [], src = null, parts = [], slots = [];
          rules.item = function (n) { return this[n] === undefined ? null : this[n]; };
          // The split of the LAST text seen, keyed by that text. `insertRule` used to split the
          // whole sheet, join it, and then split it AGAIN and rebuild every rule object: O(sheet)
          // per rule, O(n^2) for a CSS-in-JS runtime that appends rules one at a time (twitch:
          // ~2.2 s of event-loop time). Callers must treat the returned array as read-only; the
          // mutating ones take a `.slice()`.
          var pc = null, pcSrc = null;
          var partsOf = function (text) {
            if (pc === null || pcSrc !== text) { pc = __splitRules(text); pcSrc = text; }
            return pc;
          };
          // Write a new rule list back and, when it reads back exactly what was written, seed the
          // split cache so the next read does not re-split.
          var commit = function (list) {
            var next = list.join('\n');
            write(next);
            if (read() === next) { pc = list; pcSrc = next; }
          };
          // One rule's text changed: store it, and leave every rule object where it is — they read
          // the text live, so there is nothing to rebuild.
          var replace = function (at, text) {
            sync();
            var cur = partsOf(read()).slice();
            if (cur[at] === undefined) { return; }
            cur[at] = text;
            commit(cur);
            parts = cur;
            src = pc === cur ? read() : null;   // not seeded: the next read re-splits
          };
          var mk = function (text, slot) {
            var readText = function () {
              var cur = partsOf(read())[slot.i];
              return cur === undefined ? '' : cur;
            };
            var writeText = function (t) { replace(slot.i, t); };
            var r = __ruleOf(text, sheet, readText, function (block) {
              var t = readText(), b = t.indexOf('{');
              if (b >= 0) { writeText(t.slice(0, b + 1) + ' ' + block + ' }'); }
            }, function (sel) {
              // The SELECTOR half of the same write, and it did not exist: `selectorText` was a
              // plain data property, so assigning to it updated the rule OBJECT and left the
              // sheet — and therefore the cascade — untouched.
              var t = readText(), b = t.indexOf('{');
              if (b >= 0) { writeText(sel + ' ' + t.slice(b)); }
            }, writeText);
            r.parentRule = parentRule;
            return r;
          };
          // Refresh the ONE list in place from the text. Called from the `cssRules` getter AND from
          // `insert`/`remove` — the getter alone is not enough, because the whole point is a
          // reference someone is holding: `cssRules.length` on a bound list runs no accessor of
          // ours. INCREMENTAL: rules in the common prefix (same index, same text) are kept; only
          // the tail from the first difference is rebuilt.
          var sync = function () {
            var now = read();
            if (src !== now) {
              var next = partsOf(now);
              var k = 0, m = Math.min(next.length, parts.length);
              while (k < m && next[k] === parts[k]) { k++; }
              for (var i = k; i < next.length; i++) {
                slots[i] = { i: i };
                rules[i] = mk(next[i], slots[i]);
              }
              rules.length = slots.length = next.length;   // truncates when rules were deleted
              parts = next;
              src = now;
            }
            return rules;
          };
          // Move the objects with the text after `insert`/`remove` wrote `list`.
          var moved = function (list, at) {
            for (var j = at; j < slots.length; j++) { slots[j].i = j; }
            parts = list;
            src = pc === list ? read() : null;
          };
          return {
            sync: sync,
            insert: function (text, index) {
              sync();
              var list = partsOf(read()).slice();
              var at = (index === undefined || index === null) ? 0 : Number(index);
              // The spec throws IndexSizeError past the end. A CSS-in-JS runtime relies on that to
              // discover its own bookkeeping is wrong; silently clamping would hide the bug in the
              // library inside a bug in the browser.
              if (!(at >= 0 && at <= list.length)) { throw new Error('IndexSizeError'); }
              var t = String(text).trim();
              list.splice(at, 0, t);
              commit(list);
              var slot = { i: at };
              slots.splice(at, 0, slot);
              rules.splice(at, 0, mk(t, slot));
              moved(list, at);
              return at;
            },
            remove: function (index) {
              sync();
              var list = partsOf(read()).slice();
              var at = Number(index);
              if (!(at >= 0 && at < list.length)) { throw new Error('IndexSizeError'); }
              list.splice(at, 1);
              commit(list);
              slots[at].i = -1;
              slots.splice(at, 1);
              rules.splice(at, 1);
              moved(list, at);
            }
          };
        };
        globalThis.__ruleList = __ruleList;

        var __makeSheet = function (el) {
          var list = __ruleList(function () {
            return el.textContent == null ? '' : String(el.textContent);
          }, function (next) { el.textContent = next; }, function () { return sheet; }, null);
          var sheet = {
            ownerNode: el,
            ownerRule: null,
            type: 'text/css',
            href: null,
            title: null,
            disabled: false,
            // **`media` is a LIVE view of the element's `media` attribute, not a hard-coded blank.**
            // It was `{ length: 0, mediaText: '' }` — a constant — so a `<style media="print">`
            // reported no media at all, and the idiom that toggles a print stylesheet
            // (`[...document.styleSheets].find(s => s.media.mediaText === 'print')`) found nothing
            // to toggle. Chrome-measured: `print` vs `''`. A getter rather than a snapshot, because
            // `MediaList` is live in the spec and a page that sets `media` and reads it back must
            // not get the value from before the write.
            // **`media` is a LIVE view of the element's `media` attribute, not a hard-coded blank.**
            // It was `{ length: 0, mediaText: '' }` — a constant — so a `<style media="print">`
            // reported no media at all, and the idiom that toggles a print stylesheet
            // (`[...document.styleSheets].find(s => s.media.mediaText === 'print')`) found nothing
            // to toggle. Chrome-measured: `print` vs `''`. A getter rather than a snapshot, because
            // `MediaList` is live in the spec and a page that sets `media` and reads it back must
            // not get the value from before the write.
            get media() {
              var m = el.getAttribute && el.getAttribute('media');
              m = m == null ? '' : String(m).trim();
              // `length` is the number of comma-separated media queries — `0` for the empty list,
              // which is what an absent attribute is.
              var parts = m === '' ? [] : m.split(',').map(function (x) { return x.trim(); })
                                            .filter(function (x) { return x !== ''; });
              var list = { length: parts.length, mediaText: m,
                           item: function (i) { return parts[i] === undefined ? null : parts[i]; } };
              for (var i = 0; i < parts.length; i++) { list[i] = parts[i]; }
              return list;
            },
            // Still LIVE — the element's text remains the single source of truth — but refreshed
            // IN PLACE, so the identity every consumer holds survives the update.
            get cssRules() { return list.sync(); },
            insertRule: function (text, index) { return list.insert(text, index); },
            deleteRule: function (index) { list.remove(index); },
            // Legacy IE aliases. styled-components and emotion both still probe for them on old
            // paths, and a runtime that finds neither `insertRule` nor `addRule` gives up entirely.
            addRule: function (sel, decl, index) {
              return this.insertRule(sel + ' { ' + (decl || '') + ' }',
                index === undefined ? this.cssRules.length : index);
            },
            removeRule: function (index) { return this.deleteRule(index); }
          };
          Object.defineProperty(sheet, 'rules', { configurable: true, get: function () { return this.cssRules; } });
          return sheet;
        };
        Object.defineProperty(__HP, 'sheet', {
          configurable: true,
          get: function () {
            // ⭐⭐⭐ **LINK TOO, AND THROUGH THE SAME BUILDER.** `<link rel=stylesheet>.sheet` was
            //    `undefined` while its rules were live in the cascade — measured against Chrome on a
            //    sheet that demonstrably changed a colour: `sheets=1 [STYLE]` here against
            //    `sheets=2 [STYLE,LINK]` there, `color: rgb(1,2,3)` identical in both. The rules
            //    were in the cascade and absent from the object model, and every theme switcher,
            //    CSS-in-JS runtime and `sheet.disabled` toggler iterates that list.
            //
            //    ⚠ `HTMLLinkElement` is not a global in this engine, so this cannot live on its own
            //    prototype: the `HTMLElement.prototype` getter below would shadow it. One getter,
            //    two tags.
            //
            //    ⚠ The sheet is built from a DETACHED `<style>` shim carrying the fetched text so it
            //    goes through the SAME `__makeSheet` as the inline path — two parsers for one
            //    grammar is how the two disagree later — and `ownerNode` is then pointed back at the
            //    `<link>`, which is what Chrome reports and what a consumer walks back to.
            if (this && this.tagName === 'LINK') {
              var rel = (this.getAttribute('rel') || '').toLowerCase().split(/\s+/);
              if (rel.indexOf('stylesheet') < 0) { return null; }
              if (!this.__manukSheet) {
                var txt = null;
                try {
                  txt = document.__manukSheetText ? document.__manukSheetText(this.href) : null;
                } catch (e) { txt = null; }
                // ⚠ `null`, not `undefined`: `HTMLLinkElement.sheet` is `CSSStyleSheet?`, and the
                //   standard guard `if (el.sheet === null)` is FALSE against `undefined` — the
                //   false-presence trap t663 measured on `<style>`.
                if (txt === null || txt === undefined) { return null; }
                var shim = document.createElement('style');
                shim.textContent = txt;
                var lsh = __makeSheet(shim);
                try {
                  Object.defineProperty(lsh, 'ownerNode', { value: this, configurable: true });
                } catch (e) {}
                Object.defineProperty(this, '__manukSheet', {
                  value: lsh, configurable: true, enumerable: false, writable: false
                });
              }
              return this.__manukSheet;
            }
            if (!this || this.tagName !== 'STYLE') { return undefined; }
            // ONE object per element: `el.sheet === el.sheet` is an assumption every CSSOM consumer
            // makes, and a library that stashes bookkeeping on the sheet loses it otherwise.
            if (!this.__manukSheet) {
              Object.defineProperty(this, '__manukSheet', {
                value: __makeSheet(this), configurable: true, enumerable: false, writable: false
              });
            }
            return this.__manukSheet;
          }
        });
      }
      // ── `<link rel=stylesheet>.sheet` (t1479) ────────────────────────────────────────────────
      //
      // ⭐⭐⭐ **THE CSS LOADED AND APPLIED AND THE CSSOM COULD NOT SEE IT.** Measured against Chrome
      // on a sheet that demonstrably changed a colour: `sheets=1 [STYLE]` here against
      // `sheets=2 [STYLE,LINK]` there, with `color: rgb(1,2,3)` identical in both. So the rules were
      // in the cascade and absent from the object model — every theme switcher, CSS-in-JS runtime
      // and `sheet.disabled` toggler iterates that list and saw only the inline sheets.
      //
      // t665 built `<style>.sheet` and recorded this as deliberate scope: *"`<link>.sheet` stays
      // `undefined`… for an applied linked sheet `null` would be a lie."* The text was never
      // missing — `Page::external_css` has held it all along — only a way to reach it, which
      // `document.__manukSheetText(href)` now is.
      //
      // ⚠ The sheet is built through the SAME `__makeSheet` the `<style>` path uses, from a
      // DETACHED `<style>` shim carrying the fetched text. Reusing it rather than writing a second
      // rule parser is the point: two parsers for one grammar is how the two disagree later.
      // `ownerNode` is then pointed back at the `<link>`, because that is what Chrome reports and
      // what a consumer walks back to.
      // `document.styleSheets` — a live list, rebuilt on read from the document's own <style>
      // elements, so a sheet appended after load is in it without anything having to invalidate a
      // cache. It was `undefined`, so `document.styleSheets.length` THREW rather than reporting zero.
      if (typeof document !== 'undefined' && !Object.getOwnPropertyDescriptor(document, 'styleSheets')) {
        Object.defineProperty(document, 'styleSheets', {
          configurable: true,
          get: function () {
            // ⚠ `querySelectorAll` and not two `getElementsByTagName` calls: it returns DOCUMENT
            //   ORDER across both tags, which is the order Chrome reports (`[STYLE,LINK]` for a
            //   `<style>` written above a `<link>`). Concatenating two tag lists would group them.
            var els = this.querySelectorAll
              ? this.querySelectorAll('style, link[rel]')
              : (this.getElementsByTagName ? this.getElementsByTagName('style') : []);
            var list = [];
            for (var i = 0; i < els.length; i++) {
              var sh = els[i].sheet;
              if (sh) { list.push(sh); }
            }
            list.item = function (n) { return this[n] === undefined ? null : this[n]; };
            return list;
          }
        });
      }
      if (__HP && typeof __HP.checkValidity === 'undefined') {
        var __isFormControl = function(el) {
          var t = el && el.tagName;
          return t === 'INPUT' || t === 'SELECT' || t === 'TEXTAREA';
        };
        // A "barred from constraint validation" element never validates (spec §form-control-infrastructure).
        var __barredType = { hidden: 1, submit: 1, reset: 1, button: 1, image: 1 };
        var __numericType = { number: 1, range: 1 };
        // `pattern` applies to SIX input types and to no others — Chrome-measured: a
        // `type=number` (or `checkbox`) carrying a `pattern` attribute reports
        // `patternMismatch === false` no matter what its value is. Applying it everywhere makes a
        // numeric field permanently invalid because of an attribute the spec says it must ignore.
        var __patternType = { text: 1, search: 1, url: 1, tel: 1, email: 1, password: 1 };
        // `min`/`max` are NOT numeric-only. The five temporal types carry them too, and their
        // formats are fixed-width and zero-padded (`YYYY-MM-DD`, `YYYY-MM`, `YYYY-Www`, `HH:MM`,
        // `YYYY-MM-DDTHH:MM`), so a LEXICOGRAPHIC comparison is the correct one — which is why this
        // is a set membership test and not a `parseFloat`.
        var __rangeTemporal = { date: 1, month: 1, week: 1, time: 1, 'datetime-local': 1 };
        // ⚠ `disabled` INHERITS from an ancestor `<fieldset disabled>` and the IDL attribute does
        // not reflect that — `el.disabled` is the element's OWN attribute. Disabling a whole step of
        // a form with one fieldset is the idiomatic way to do it, so reading only the control's own
        // attribute leaves every control in that step validating.
        var __isDisabled = function(el) {
          if (el.disabled) { return true; }
          for (var p = el.parentElement; p; p = p.parentElement) {
            if (p.tagName === 'FIELDSET' && p.disabled) { return true; }
          }
          return false;
        };
        // "Mutable" — not disabled and not readonly. It is NOT the same question as `willValidate`,
        // and conflating them is the defect this tick is mostly about: see `__computeValidity`.
        var __isMutable = function(el) { return !__isDisabled(el) && !el.readOnly; };
        var __inDatalist = function(el) {
          for (var p = el.parentElement; p; p = p.parentElement) {
            if (p.tagName === 'DATALIST') { return true; }
          }
          return false;
        };
        var __willValidate = function(el) {
          if (!__isFormControl(el)) { return false; }
          if (__isDisabled(el) || el.readOnly) { return false; }
          // ⚠ A control inside a `<datalist>` is a SUGGESTION, not an input — it is barred from
          // constraint validation even though it is perfectly mutable. Chrome-measured: such an
          // element reports `willValidate === false` and `validity.valueMissing === true` at the
          // same time, which is only possible because the two questions are separate.
          if (__inDatalist(el)) { return false; }
          if (el.tagName === 'INPUT' && __barredType[String(el.type || 'text').toLowerCase()]) { return false; }
          return true;
        };
        // A single fresh ValidityState per read (browsers return a live object; a snapshot is
        // indistinguishable to the synchronous code that reads it right after a value change).
        var __computeValidity = function(el) {
          var v = {
            valueMissing: false, typeMismatch: false, patternMismatch: false,
            tooLong: false, tooShort: false, rangeUnderflow: false, rangeOverflow: false,
            stepMismatch: false, badInput: false, customError: false, valid: true
          };
          // ── ⚠⚠⚠ **THE FLAGS ARE COMPUTED EVEN WHEN THE ELEMENT IS BARRED, AND ONLY
          //    `willValidate` / `checkValidity` CHANGE.** This early-returned an all-false object
          //    for any barred control, which is a different claim from the one the spec makes:
          //    `validity` is a description of the VALUE, `willValidate` is a statement about whether
          //    anyone will act on it. Chrome-measured — a DISABLED `pattern="[a-z]+"` input holding
          //    `"123"` reports `willValidate: false`, `patternMismatch: TRUE`, `valid: false`, and
          //    `checkValidity(): true`. All four at once, and a native-validation library reads
          //    exactly that combination to decide whether to show its own message.
          if (!__isFormControl(el)) { v.customError = !!el.__customValidity; v.valid = !v.customError; return v; }
          var val = el.value == null ? '' : String(el.value);
          var type = String(el.type || 'text').toLowerCase();
          // ⚠ `valueMissing` is the ONE flag with a mutability clause — the spec says *"required,
          //    MUTABLE, and its value is the empty string"*. Chrome-measured, and it is what makes
          //    a `<fieldset disabled>` control read `valid: true` while a disabled control with a
          //    pattern mismatch reads `valid: false`. The two disabled rows differ, and that is the
          //    evidence the clause is on this flag and not on the object.
          if (el.required && val === '' && __isMutable(el)) { v.valueMissing = true; }
          if (val !== '') {
            if (type === 'email' && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(val)) { v.typeMismatch = true; }
            if (type === 'url') { try { new URL(val); } catch (e) { v.typeMismatch = true; } }
            var pat = el.pattern;
            if (pat != null && pat !== '' && (el.tagName !== 'INPUT' || __patternType[type])) {
              try { if (!(new RegExp('^(?:' + pat + ')$', 'u')).test(val)) { v.patternMismatch = true; } }
              catch (e) { /* an invalid pattern does not constrain (spec) */ }
            }
            // ⚠⚠ **`tooLong` / `tooShort` NEED THE DIRTY VALUE FLAG, WHICH ONLY THE USER SETS.**
            //    `maxlength` does not make a value invalid — it stops the USER typing past it. A
            //    value that arrived from the markup or from a script is over-length and VALID.
            //    Chrome-measured both ways: `<input maxlength=2 value="abcdef">` reports
            //    `tooLong: false`, and it is STILL false after `el.value = 'xyzxyz'`. There is no
            //    user typing in this engine yet, so both flags are unreachable — and that is the
            //    correct answer, not a missing feature.
            if (el.__valueDirtyByUser) {
              var maxL = el.maxLength;
              if (typeof maxL === 'number' && maxL >= 0 && val.length > maxL) { v.tooLong = true; }
              var minL = el.minLength;
              if (typeof minL === 'number' && minL >= 0 && val.length < minL) { v.tooShort = true; }
            }
            if (__numericType[type]) {
              var num = parseFloat(val);
              if (!isNaN(num)) {
                if (el.min !== '' && el.min != null && num < parseFloat(el.min)) { v.rangeUnderflow = true; }
                if (el.max !== '' && el.max != null && num > parseFloat(el.max)) { v.rangeOverflow = true; }
              }
            } else if (__rangeTemporal[type]) {
              // Fixed-width, zero-padded formats compare lexicographically — see `__rangeTemporal`.
              if (el.min !== '' && el.min != null && val < el.min) { v.rangeUnderflow = true; }
              if (el.max !== '' && el.max != null && val > el.max) { v.rangeOverflow = true; }
            }
          }
          if (el.__customValidity) { v.customError = true; }
          v.valid = !(v.valueMissing || v.typeMismatch || v.patternMismatch || v.tooLong ||
                      v.tooShort || v.rangeUnderflow || v.rangeOverflow || v.stepMismatch ||
                      v.badInput || v.customError);
          return v;
        };
        Object.defineProperty(__HP, 'validity', { configurable: true, get: function() { return __computeValidity(this); } });
        Object.defineProperty(__HP, 'willValidate', { configurable: true, get: function() {
          return __willValidate(this);
        } });
        Object.defineProperty(__HP, 'validationMessage', { configurable: true, get: function() {
          if (this.__customValidity) { return String(this.__customValidity); }
          return __computeValidity(this).valid ? '' : 'Please fill out this field.';
        } });
        __HP.setCustomValidity = function(msg) { this.__customValidity = (msg == null ? '' : String(msg)) || ''; };
        // A single element's check: fire a cancelable `invalid` event when it fails, then report validity.
        var __checkOne = function(el) {
          var v = __computeValidity(el);
          if (!v.valid && __willValidate(el)) {
            try { el.dispatchEvent(new Event('invalid', { cancelable: true, bubbles: false })); } catch (e) {}
          }
          return v.valid;
        };
        // ⚠ A BARRED element's `checkValidity()` is TRUE even when its `validity.valid` is false —
        //    the method asks *"will this block submission"*, not *"is this value good"*. That is
        //    the same separation `__computeValidity` now makes, seen from the other side.
        __HP.checkValidity = function() {
          if (this.tagName === 'FORM') {
            var ok = true, ctrls = this.querySelectorAll('input,select,textarea');
            for (var i = 0; i < ctrls.length; i++) { if (!__checkOne(ctrls[i])) { ok = false; } }
            return ok;
          }
          return __willValidate(this) ? __checkOne(this) : true;
        };
        // No native validation UI here, so reportValidity is checkValidity (it still fires `invalid`).
        __HP.reportValidity = function() { return this.checkValidity(); };
      }

      // ── THE CLOSE REQUEST, and it is ONE STACK — not one per dismissable kind.
      //
      // Escape (and, on a phone, the back gesture) is a *close request*: the platform asks the page to
      // dismiss ONE thing, and the spec is explicit that it is the **topmost** thing — whichever of the
      // open modal dialogs, open `auto` popovers and live `CloseWatcher`s was activated last, and only
      // that one. Being unable to express "the topmost, once" is precisely why `CloseWatcher` was added
      // to the platform: before it every overlay library rolled its own `keydown` listener, and they all
      // fired on the same keypress.
      //
      // **We had shipped that exact bug.** `__dialogEscape` and `__popEscape` were two independent
      // capture listeners on `document`, each unconditional, so one Escape over a modal that had opened
      // a menu dismissed BOTH; and `__popEscape` looped over every `[data-manuk-popover-open]` element
      // closing all of them, so one keypress was capable of clearing the whole top layer. The bug and the
      // missing API are the same mechanism, which is why they are fixed together rather than in sequence.
      //
      // An entry is `{active, request}`. `active()` reports whether it is still open — it may have been
      // closed since it was pushed by a click, by script, or by popover exclusivity — and dead entries
      // are reaped lazily as the scan passes them. `request()` performs that entry's own close request,
      // which may be **vetoed** (a `cancel` handler calling `preventDefault()`); a vetoed entry stays on
      // top, so the next Escape asks it again rather than falling through to what is underneath it. That
      // fall-through is the reason the scan stops at the first ACTIVE entry and not at the first entry
      // that actually closed.
      // The listener install is guarded on the stack's own existence, and that guard is load-bearing
      // rather than defensive tidiness: **installing it twice would be the original bug again**, one
      // Escape running two close requests. The `||` on the stack is not enough on its own — a second
      // prelude run would find the stack and add a second listener to it.
      var __closeStackNew = !globalThis.__manukCloseStack;
      var __closeStack = (globalThis.__manukCloseStack = globalThis.__manukCloseStack || []);
      var __pushClose = function(active, request) { __closeStack.push({ active: active, request: request }); };
      var __closeRequest = function() {
        for (var i = __closeStack.length - 1; i >= 0; i--) {
          var e = __closeStack[i];
          if (!e.active()) { __closeStack.splice(i, 1); continue; }
          e.request();
          return true;      // one close request dismisses exactly one thing
        }
        return false;
      };
      if (__closeStackNew) {
        try {
          // FL.P1.9: named so `__quietKey` can tell it apart from a page listener: it observes Escape only,
          // and counting it for every key made each keystroke pay a full dispatch.
          globalThis.__manukEscapeListener = function(ev) {
            if (ev.key !== 'Escape' && ev.keyCode !== 27) { return; }
            __closeRequest();
          };
          document.addEventListener('keydown', globalThis.__manukEscapeListener, true);
        } catch (e) {}
      }

      // `CloseWatcher` — the close-request actuator for an overlay that is NEITHER a `<dialog>` nor a
      // `[popover]`: a hand-rolled drawer, lightbox, command palette or sheet, which is still most of
      // what ships. The page constructs one when it opens its overlay and `destroy()`s it when it
      // closes, and Escape then routes to it in the same stack order as the built-in dismissables
      // instead of the page having to guess whether something else is above it.
      //
      // It is an AGENTIC surface as much as a page one: `manuk-agent` needs a single verb for "dismiss
      // the topmost thing" that works whichever of the three mechanisms the site chose, and
      // `__closeRequest()` above is now that verb. Measured absent at tick 568 and pinned, rather than
      // guessed at — a feature-detecting page took its fallback, which was honest but left the overlay
      // undismissable by anything but a mouse.
      //
      // It cannot extend `EventTarget`: this engine's `EventTarget.prototype` is the DOM chain's root,
      // not a general one (the `iface` predicate in the prelude gates on `isNode`), so the listener
      // surface is hand-rolled exactly as `MediaSource`/`WebSocket`/`EventSource` do it here. The one
      // difference that matters: `dispatchEvent` must return **false** when a handler prevented the
      // default, because that boolean IS the veto that `requestClose()` reads.
      if (typeof globalThis.CloseWatcher === 'undefined') {
        var CloseWatcher = function CloseWatcher(options) {
          if (!(this instanceof CloseWatcher)) {
            throw new TypeError("Failed to construct 'CloseWatcher': Please use the 'new' operator");
          }
          var self = this;
          this.__ls = {};
          this.__closed = false;
          this.oncancel = null;
          this.onclose = null;
          __pushClose(function() { return !self.__closed; }, function() { self.requestClose(); });
          // `new CloseWatcher({signal})` — an already-aborted signal means the watcher is born dead,
          // and a later abort destroys it. This is how a component ties the watcher's lifetime to its
          // own teardown without having to remember a `destroy()` on every exit path.
          var signal = options && options.signal;
          if (signal) {
            if (signal.aborted) { this.__closed = true; }
            else { try { signal.addEventListener('abort', function() { self.destroy(); }); } catch (e) {} }
          }
        };
        CloseWatcher.prototype.addEventListener = function(t, fn) {
          if (typeof fn === 'function') { (this.__ls[t] = this.__ls[t] || []).push(fn); }
        };
        CloseWatcher.prototype.removeEventListener = function(t, fn) {
          var a = this.__ls[t]; if (!a) { return; }
          var i = a.indexOf(fn); if (i >= 0) { a.splice(i, 1); }
        };
        CloseWatcher.prototype.dispatchEvent = function(ev) {
          if (!ev) { return true; }
          ev.target = this; ev.currentTarget = this;
          var on = this['on' + ev.type];
          if (typeof on === 'function') { try { on.call(this, ev); } catch (e) {} }
          // Copied before iteration: a handler is allowed to remove itself.
          var a = (this.__ls[ev.type] || []).slice();
          for (var i = 0; i < a.length; i++) { try { a[i].call(this, ev); } catch (e) {} }
          return !ev.defaultPrevented;
        };
        // `requestClose()` is the cancelable path — what Escape runs, and what a ✕ button should call.
        CloseWatcher.prototype.requestClose = function() {
          if (this.__closed) { return; }
          var ok = true;
          try { ok = this.dispatchEvent(new Event('cancel', { bubbles: false, cancelable: true })); } catch (e) {}
          if (ok === false) { return; }   // a `cancel` handler vetoed — the watcher stays live
          this.close();
        };
        // `close()` skips the veto and fires `close`; `destroy()` skips BOTH — it is the "the overlay
        // went away for an unrelated reason" exit, and firing `close` there would re-run the page's
        // teardown a second time.
        CloseWatcher.prototype.close = function() {
          if (this.__closed) { return; }
          this.__closed = true;
          try { this.dispatchEvent(new Event('close', { bubbles: false, cancelable: false })); } catch (e) {}
        };
        CloseWatcher.prototype.destroy = function() { this.__closed = true; };
        globalThis.CloseWatcher = CloseWatcher;
      }

      // ── `<dialog>`: show() / showModal() / close() — the modal. Every cookie banner, every
      // confirm-delete, every command palette shipped since the pattern stopped being a hand-rolled
      // `<div class="modal">` is a `<dialog>`, and the whole surface was ABSENT: `open` reflected as an
      // attribute and nothing else. `dlg.showModal()` was a TypeError that took the click handler with
      // it, so the button did nothing at all — and because a dialog with no UA `display:none` rule is
      // just a block, its contents were ALREADY PAINTED into the page, inline, before anyone opened it.
      // Both halves are fixed here: the methods (below) and the UA rule (css: `dialog:not([open])`).
      //
      // Modality is marked with `data-manuk-modal` — same device as `data-manuk-adopted`, because the
      // Rust side (top-layer stacking in `Page::z_index_map`) has to see the flag and a JS-side property
      // is invisible to it. Non-modal `show()` deliberately does NOT set it: only a modal dialog joins
      // the top layer, so a `show()`n dialog stays in flow where the spec puts it.
      // ── **`toggle` FOR `<details>` AND `<dialog>` — QUEUED, COALESCED, AND A REAL `ToggleEvent`.**
      //
      // t1395 built the `ToggleEvent` interface for `[popover]` and t1395's own journal recorded that
      // Chrome's `toggle` is queued and COALESCED — *"measured, not built"*. This is the other two
      // elements, and they were wrong in three different ways at once:
      //
      // ```text
      //                          chrome                          before
      //   <details>.open = true  toggle, QUEUED, ToggleEvent      beforetoggle + toggle, SYNCHRONOUS,
      //                          oldState/newState set            plain Event, states UNDEFINED
      //   <dialog>.showModal()   beforetoggle + toggle            NOTHING AT ALL
      //   open/close/open in
      //   one task               ONE toggle                       three
      // ```
      //
      // ⭐⭐ **`<details>` fires NO `beforetoggle`, and we fired one.** Chrome-measured: a `<details>`
      // emits `toggle` only, while `[popover]` and `<dialog>` emit both. A spurious cancel-shaped
      // event on an element whose spec has no cancel point is not a harmless extra — a component that
      // listens for `beforetoggle` to veto (the popover idiom) would think it had a veto here.
      //
      // ⭐ **COALESCED, which is the opposite of the `select` event one tick earlier** (t1394: two
      // different changes in one task fire TWO events). Two async notifications in adjacent
      // subsystems with opposite batching rules — neither inferable from the other.
      var __togglePending = null;   // WeakMap-free: a small list, and a page has few open panels.
      var __queueToggle = function(el, oldState, newState) {
        if (!__togglePending) { __togglePending = []; }
        for (var i = 0; i < __togglePending.length; i++) {
          if (__togglePending[i].el === el) {
            // Already queued: keep the ORIGINAL oldState and take the LATEST newState, so a
            // flip-flop within one task collapses to the single transition the page actually made.
            __togglePending[i].newState = newState;
            return;
          }
        }
        var entry = { el: el, oldState: oldState, newState: newState };
        __togglePending.push(entry);
        __enqueue(function() {
          var idx = __togglePending.indexOf(entry);
          if (idx >= 0) { __togglePending.splice(idx, 1); }
          var ev;
          try {
            ev = new ToggleEvent('toggle', {
              bubbles: false, cancelable: false,
              oldState: entry.oldState, newState: entry.newState,
            });
          } catch (e) {
            try { ev = new Event('toggle', { bubbles: false, cancelable: false }); } catch (e2) { return; }
          }
          // ⚠⚠ **THE ENGINE SYNTHESISED THIS, SO IT IS TRUSTED — and every dispatch seam in this file
          //    infers the opposite.** `isTrusted` is derived from *"was an event OBJECT supplied"*,
          //    and an object has to be supplied here to carry `oldState`/`newState`. WPT asserts it
          //    (`assert_true: event is trusted`), and it is the FOURTH place this exact inference has
          //    had to be overridden — the `select` event (t1394), the popover `ToggleEvent` (t1395),
          //    the `<img>` `load` (t1399) and now this. **A default that is wrong for every engine-
          //    synthesised event is a default pointing the wrong way.**
          try { ev.isTrusted = true; } catch (e) {}
          try { el.dispatchEvent(ev); } catch (e) {}
        }, 0);
      };
      globalThis.__queueToggle = __queueToggle;
      // The by-node-id entrance, for the Rust attribute choke point (`queue_open_toggle`).
      globalThis.__queueToggleById = function(nid, oldState, newState) {
        var el = globalThis.__nodes && __nodes[nid];
        if (el) { __queueToggle(el, oldState, newState); }
      };
      // `beforetoggle` is SYNCHRONOUS and belongs to `<dialog>`/`[popover]` only — see the note above.
      var __fireBeforeToggle = function(el, oldState, newState) {
        var ev;
        try {
          ev = new ToggleEvent('beforetoggle', {
            bubbles: false, cancelable: true, oldState: oldState, newState: newState,
          });
        } catch (e) { return true; }
        try { ev.isTrusted = true; } catch (e) {}
        try { return el.dispatchEvent(ev); } catch (e) { return true; }
      };
      if (__HP && typeof __HP.showModal === 'undefined') {
        var __isDialog = function(el) { return !!el && el.tagName === 'DIALOG'; };
        // The open modals, innermost last — a stack, because a dialog may open a dialog.
        var __modalStack = [];
        __HP.show = function() {
          if (!__isDialog(this) || this.hasAttribute('open')) { return; }
          if (__fireBeforeToggle(this, 'closed', 'open') === false) { return; }
          this.setAttribute('open', '');
          __queueToggle(this, 'closed', 'open');
        };
        __HP.showModal = function() {
          if (!__isDialog(this)) { return; }
          // Spec: showModal() on an already-open dialog is an InvalidStateError, and libraries DO
          // double-open (a re-render calls it again). Throwing the right name lets them catch it.
          if (this.hasAttribute('open')) {
            var e = new Error('The element already has an "open" attribute');
            e.name = 'InvalidStateError';
            throw e;
          }
          if (__fireBeforeToggle(this, 'closed', 'open') === false) { return; }
          this.setAttribute('open', '');
          this.setAttribute('data-manuk-modal', '');
          __queueToggle(this, 'closed', 'open');
          __modalStack.push(this);
          // A modal dialog is a close-request target from the moment it opens, and it takes its place
          // in the SHARED stack — above whatever was open before it, below whatever opens after.
          var dlg = this;
          __pushClose(
            function() { return dlg.hasAttribute('open') && dlg.hasAttribute('data-manuk-modal'); },
            function() { dlg.requestClose(); }
          );
        };
        __HP.close = function(rv) {
          if (!__isDialog(this) || !this.hasAttribute('open')) { return; }
          if (rv !== undefined) { this.returnValue = rv; }
          __fireBeforeToggle(this, 'open', 'closed');
          this.removeAttribute('open');
          this.removeAttribute('data-manuk-modal');
          __queueToggle(this, 'open', 'closed');
          var i = __modalStack.indexOf(this);
          if (i >= 0) { __modalStack.splice(i, 1); }
          // `close` is the event the calling code waits on to read `returnValue`. Not cancelable:
          // by the time it fires the dialog is already closed.
          try { this.dispatchEvent(new Event('close', { bubbles: false, cancelable: false })); } catch (e) {}
        };
        // `requestClose([returnValue])` — the "ask to close" variant of `close()` (Baseline 2025). It is
        // what a Close button and the ✕ should call instead of `close()`: it fires a CANCELABLE `cancel`
        // first, so a "discard unsaved changes?" guard can `preventDefault()` and veto the dismissal —
        // exactly the hook Escape already runs through. If nothing vetoes, it closes normally (which fires
        // the non-cancelable `close`). Without it a page calling `dlg.requestClose()` hit a TypeError that
        // took the click handler with it, so the button did nothing at all.
        __HP.requestClose = function(rv) {
          if (!__isDialog(this) || !this.hasAttribute('open')) { return; }
          if (rv !== undefined) { this.returnValue = rv; }
          var ok = true;
          try { ok = this.dispatchEvent(new Event('cancel', { bubbles: false, cancelable: true })); } catch (e) {}
          if (ok === false) { return; }  // a `cancel` handler vetoed — leave the dialog open
          this.close(rv);
        };
        Object.defineProperty(__HP, 'returnValue', {
          configurable: true,
          get: function() { return this.__returnValue == null ? '' : this.__returnValue; },
          set: function(v) { this.__returnValue = String(v); }
        });
        // `<form method="dialog">` — the canonical close button, and it is pure markup: the page
        // ships `<form method="dialog"><button value="ok">OK</button></form>` and expects the click
        // to close the dialog with `returnValue === 'ok'` and NO navigation. Handled at the document
        // in the capture phase so it runs before the native submit path can treat it as a GET.
        var __dialogSubmit = function(ev) {
          var t = ev.target;
          while (t && t.tagName !== 'BUTTON' && t.tagName !== 'INPUT') { t = t.parentElement; }
          if (!t) { return; }
          var type = String(t.type || (t.tagName === 'BUTTON' ? 'submit' : '')).toLowerCase();
          if (type !== 'submit' && type !== 'image') { return; }
          // `formmethod` on the button overrides the form's own `method` (spec).
          var fm = t.getAttribute && t.getAttribute('formmethod');
          var form = t.form || (t.closest && t.closest('form'));
          var method = String(fm || (form && form.getAttribute('method')) || '').toLowerCase();
          if (method !== 'dialog') { return; }
          var dlg = t.closest && t.closest('dialog');
          if (!dlg) { return; }
          // A dialog-method submit navigates NOWHERE — it closes, with the button's value.
          ev.preventDefault();
          dlg.close(t.getAttribute('value') || '');
        };
        // Escape dismissal is NOT handled here any more — `showModal()` above enrols the dialog in the
        // shared close-request stack, so the single listener installed with that stack dismisses the
        // topmost dismissable of ANY kind. A private `keydown` listener here is what made one Escape
        // close a modal and its menu at the same time.
        try {
          document.addEventListener('click', __dialogSubmit, true);
        } catch (e) {}
      }

      // ── The `popover` attribute API — `showPopover()` / `hidePopover()` / `togglePopover()`,
      // `popovertarget`, `beforetoggle`/`toggle`, and light dismiss. The other half of the top layer
      // (see the `<dialog>` block above): every menu, tooltip, dropdown, toast and select-listbox that
      // has stopped being a hand-rolled `<div class="dropdown">` is a popover, and the entire surface
      // was absent — so `showPopover()` was a TypeError AND, with no `[popover]` UA rule, the menu's
      // items were rendering inline in the middle of the page before anyone opened it.
      //
      // `data-manuk-popover-open` IS the `:popover-open` state: the UA sheet keys its `display` off it
      // and `Page::z_index_map` reads it for the top-layer promotion, so the flag has to live on the
      // element where both sides can see it (same reasoning as `data-manuk-modal`).
      if (__HP && typeof __HP.showPopover === 'undefined') {
        var __popType = function(el) {
          // `popover` / `popover=""` / `popover="auto"` are auto; anything else that is not `manual`
          // is invalid — the attribute is an enumerated one, and `auto` is its invalid-value default.
          if (!el || !el.hasAttribute || !el.hasAttribute('popover')) { return null; }
          var v = String(el.getAttribute('popover') || '').toLowerCase();
          return v === 'manual' ? 'manual' : 'auto';
        };
        var __popOpen = function(el) { return el.hasAttribute('data-manuk-popover-open'); };
        // `beforetoggle` is cancelable on the way OPEN (a guard can veto); `toggle` is the
        // notification after the fact. Both carry oldState/newState, which is what handlers switch on.
        var __popToggleEvent = function(el, name, oldState, newState, cancelable, source) {
          var ev;
          // A real `ToggleEvent`, not an `Event` wearing two extra properties: `e instanceof
          // ToggleEvent` is how a framework tells a popover's toggle from any other `toggle`, and
          // `oldState`/`newState` are READONLY on it, so they have to arrive through the init dict
          // rather than be assigned afterwards.
          try {
            ev = new ToggleEvent(name, {
              bubbles: false,
              cancelable: !!cancelable,
              oldState: oldState,
              newState: newState,
              source: source || null,
            });
          } catch (e) {
            try { ev = new Event(name, { bubbles: false, cancelable: !!cancelable }); }
            catch (e2) { return true; }
            ev.oldState = oldState;
            ev.newState = newState;
          }
          // `source` now arrives through the init dict above (it is readonly on a ToggleEvent); this
          // only has to cover the plain-Event fallback path.
          if (ev.source === undefined) { try { ev.source = source || null; } catch (e) {} }
          try { return el.dispatchEvent(ev); } catch (e) { return true; }
        };
        // The invoker travels as `showPopover({source})` / `hidePopover({source})`; a bare call or a
        // boolean-only `togglePopover(force)` carries none.
        var __popSource = function(opts) {
          return (opts && typeof opts === 'object' && opts.source) ? opts.source : null;
        };
        __HP.showPopover = function(options) {
          if (__popType(this) === null || __popOpen(this)) { return; }
          var src = __popSource(options);
          if (__popToggleEvent(this, 'beforetoggle', 'closed', 'open', true, src) === false) { return; }
          // An `auto` popover is exclusive with the other auto popovers: opening one closes the rest.
          // (Nesting — a submenu inside its parent menu — is residue; this is the flat common case.)
          if (__popType(this) === 'auto') {
            var others = document.querySelectorAll('[data-manuk-popover-open]');
            for (var i = 0; i < others.length; i++) {
              if (others[i] !== this && __popType(others[i]) === 'auto') { others[i].hidePopover(); }
            }
          }
          this.setAttribute('data-manuk-popover-open', '');
          // An `auto` popover is light-dismissable, so it joins the shared close-request stack — a
          // `manual` one is not, and deliberately does not (that is what `manual` means: only script
          // closes it). `active()` re-reads both facts because the popover may have been closed by an
          // outside click, by script, or by another `auto` popover's exclusivity since it was pushed.
          if (__popType(this) === 'auto') {
            var pop = this;
            __pushClose(
              function() { return __popOpen(pop) && __popType(pop) === 'auto'; },
              function() { pop.hidePopover(); }
            );
          }
          __popToggleEvent(this, 'toggle', 'closed', 'open', false, src);
        };
        __HP.hidePopover = function(options) {
          if (__popType(this) === null || !__popOpen(this)) { return; }
          var src = __popSource(options);
          if (__popToggleEvent(this, 'beforetoggle', 'open', 'closed', true, src) === false) { return; }
          this.removeAttribute('data-manuk-popover-open');
          __popToggleEvent(this, 'toggle', 'open', 'closed', false, src);
        };
        __HP.togglePopover = function(force) {
          // `togglePopover(force)` OR `togglePopover({force, source})` — accept both shapes.
          var opts = (force && typeof force === 'object') ? force : null;
          var want = opts ? (opts.force === undefined ? !__popOpen(this) : !!opts.force)
                          : (force === undefined ? !__popOpen(this) : !!force);
          if (want) { this.showPopover(opts || undefined); } else { this.hidePopover(opts || undefined); }
          return __popOpen(this);
        };
        // `el.popover` reflects the attribute (`null` when absent) — feature detection reads exactly
        // this: `'popover' in HTMLElement.prototype`.
        Object.defineProperty(__HP, 'popover', {
          configurable: true,
          get: function() { return __popType(this); },
          set: function(v) {
            if (v == null) { this.removeAttribute('popover'); } else { this.setAttribute('popover', String(v)); }
          }
        });
        // `<button popovertarget="menu">` — declarative, no script at all. This is how the API is
        // meant to be used, and the whole point of it shipping.
        var __popClick = function(ev) {
          var t = ev.target;
          while (t && !(t.getAttribute && t.getAttribute('popovertarget'))) { t = t.parentElement; }
          if (t) {
            var target = document.getElementById(t.getAttribute('popovertarget'));
            if (target) {
              var action = String(t.getAttribute('popovertargetaction') || 'toggle').toLowerCase();
              // `t` is the invoker — it rides through as ToggleEvent.source.
              if (action === 'show') { target.showPopover({ source: t }); }
              else if (action === 'hide') { target.hidePopover({ source: t }); }
              else { target.togglePopover({ source: t }); }
              return;   // the invoker's own click never light-dismisses the popover it just opened
            }
          }
          // **Light dismiss**: a click anywhere outside an open `auto` popover closes it. Without
          // this a menu opens and never closes, because the page is relying on the UA for it.
          var open = document.querySelectorAll('[data-manuk-popover-open]');
          for (var i = 0; i < open.length; i++) {
            var p = open[i];
            if (__popType(p) !== 'auto') { continue; }
            var inside = false;
            for (var n = ev.target; n; n = n.parentElement) { if (n === p) { inside = true; break; } }
            if (!inside) { p.hidePopover(); }
          }
        };
        // Escape dismissal is NOT handled here any more — `showPopover()` above enrols an `auto`
        // popover in the shared close-request stack. The loop that used to live here closed EVERY open
        // auto popover on one keypress, which is a close request answered N times.
        try {
          document.addEventListener('click', __popClick, true);
        } catch (e) {}
        // **Feature detection reads `HTMLElement.prototype`, and ours is not `__protoHTMLElement`.**
        // The custom-elements shim gives the `HTMLElement` constructor a fresh `{}` prototype on
        // purpose (upgrade grafts methods onto the host object, since a reflector's prototype cannot
        // be swapped) — so `'popover' in HTMLElement.prototype`, which is the canonical detection for
        // this whole API, was FALSE while every element in the page had the members. Mirror the four
        // descriptors onto the constructor's prototype so both reads agree. They are functions of
        // `this`, so calling one through either object behaves identically.
        // ⭐ **THE EIGHT-NAME MIRROR THAT USED TO LIVE HERE IS GONE, AND ITS OWN RESIDUE NOTE IS
        // WHY.** t1395 wrote: *"the two prototypes being different objects at all is a broader
        // divergence than this tick — every `'x' in HTMLElement.prototype` detection has the same
        // blind spot"*, and then hand-listed eight names, which is the t1351 shape: a plural that
        // asserts a SAMPLE and reads as a POPULATION. It is now done ONCE, DERIVED, and at the END
        // of the prelude where `__HP` is finished — search `HTMLELEMENT.PROTOTYPE IS NOT THE
        // PROTOTYPE`.
      }

      // `contenteditable` — the editability QUERY surface (Tier-1 rich-editing subsystem, brick 1).
      //
      // Reflection + computed inheritance ONLY: `el.contentEditable` (the enumerated IDL attribute),
      // `el.isContentEditable` (computed up the ancestor chain, falling back to `document.designMode`),
      // and `document.designMode`. Every rich-text editor DETECTS an editable host before it initialises —
      // ProseMirror, Slate, Draft, TinyMCE, CKEditor all branch on `el.isContentEditable` — and it was
      // `undefined` (falsy) on a `<div contenteditable>`, so editor mounts and `contenteditable`-detection
      // libraries read the element as plain. This makes DETECTION honest. It does NOT claim the keystroke/
      // `execCommand` editing path, which is separately and honestly still absent — a later brick.
      if (__HP && typeof __HP.isContentEditable === 'undefined') {
        // The element's OWN contenteditable state, ignoring inheritance:
        // 'true' | 'false' | 'plaintext-only' | 'inherit' (attribute absent or an unknown value).
        var __ceState = function (el) {
          if (!el || typeof el.getAttribute !== 'function' ||
              typeof el.hasAttribute !== 'function' || !el.hasAttribute('contenteditable')) {
            return 'inherit';
          }
          var v = el.getAttribute('contenteditable');
          if (v == null) { return 'inherit'; }
          v = String(v).toLowerCase();
          if (v === '' || v === 'true') { return 'true'; }
          if (v === 'false') { return 'false'; }
          if (v === 'plaintext-only') { return 'plaintext-only'; }
          return 'inherit';
        };
        Object.defineProperty(__HP, 'contentEditable', {
          configurable: true,
          get: function () { return __ceState(this); },
          set: function (val) {
            var v = (val == null ? '' : String(val)).toLowerCase();
            if (v === 'inherit') { this.removeAttribute('contenteditable'); return; }
            if (v === 'true') { this.setAttribute('contenteditable', 'true'); return; }
            if (v === 'false') { this.setAttribute('contenteditable', 'false'); return; }
            if (v === 'plaintext-only') { this.setAttribute('contenteditable', 'plaintext-only'); return; }
            throw new DOMException(
              "Failed to set the 'contentEditable' property: The value provided ('" + String(val) +
              "') is not one of 'true', 'false', 'plaintext-only' or 'inherit'.", 'SyntaxError');
          }
        });
        Object.defineProperty(__HP, 'isContentEditable', {
          configurable: true,
          get: function () {
            // The nearest ancestor (self included) with an EXPLICIT true/false/plaintext-only state wins;
            // 'inherit' keeps walking up. With no explicit state anywhere, the document decides.
            for (var n = this; n && typeof n === 'object'; n = n.parentElement) {
              var s = __ceState(n);
              if (s === 'true' || s === 'plaintext-only') { return true; }
              if (s === 'false') { return false; }
            }
            try { return !!(this.ownerDocument && this.ownerDocument.designMode === 'on'); }
            catch (e) { return false; }
          }
        });
      }
      // `document.designMode` — 'on' makes the WHOLE document editable (body.isContentEditable ⇒ true);
      // default 'off'. ASCII-case-insensitive; any non-'on' value is 'off' (the spec's parse).
      try {
        if (typeof document.designMode === 'undefined') {
          document.__designMode = 'off';
          Object.defineProperty(document, 'designMode', {
            configurable: true,
            get: function () { return this.__designMode || 'off'; },
            set: function (v) { this.__designMode = (String(v).toLowerCase() === 'on') ? 'on' : 'off'; }
          });
        }
      } catch (e) {}

      // ── `document.domain` — ABSENT, AND ITS ABSENCE IS A THROW RATHER THAN A GAP.
      //
      // Found by the t1406 sweep, not by a spec list: `neutypechic.com`'s bundle does
      // `document.domain.replace(...)` and got
      // `TypeError: can't access property "replace", document.domain is undefined`, which took the
      // whole module with it. ⭐ **A MISSING PROPERTY THAT PAGES READ AS A STRING IS A THROW-CLASS
      // KILLER, not a missing feature** — `undefined.replace` ends the script, and everything that
      // script was going to render never happens.
      //
      // The value is the document's origin HOST (HTML §document.domain: the registrable-domain-ish
      // host of the origin), which is exactly `location.hostname`. The SETTER is deliberately a
      // NO-OP that keeps the getter honest: the legacy `document.domain = 'example.com'` widening is
      // a same-origin-policy relaxation this engine does not implement, and pretending to honour it
      // would be worse than ignoring it — a page that sets it and then reads it back gets the value
      // it set, which is what the compatibility idiom checks, while the SECURITY behaviour it asks
      // for is simply not granted. Named here rather than silently half-built.
      //
      // Priced before building (t1367's rule): `document.domain` appears on 2 of 52 freshly-fetched
      // CrUX corpus pages (3.8%). Small, and the cost is nine lines.
      try {
        if (typeof document.domain === 'undefined') {
          Object.defineProperty(document, 'domain', {
            configurable: true,
            get: function () {
              if (typeof this.__domain === 'string') { return this.__domain; }
              try { return (globalThis.location && location.hostname) || ''; } catch (e) { return ''; }
            },
            set: function (v) { this.__domain = String(v); }
          });
        }
      } catch (e) {}

      // `CSS.escape` / `CSS.supports` — feature detection, and the correct way to build a selector.
      //
      // `supports` used to be `return true`, which is the worst available answer. Progressive
      // enhancement is built on this call: a page asks whether a property works, and on "yes" it
      // hides its fallback and commits to the modern path. Answering yes to everything meant the
      // fallback was thrown away for properties this engine ignores — `container-type`,
      // `view-transition-name`, `animation-timeline` — so the page rendered its enhanced layout
      // with none of the enhancement. A "no" would have kept the layout the author already shipped
      // and tested.
      //
      // It now asks the CSS engine, which is the same Stylo evaluation the cascade already runs for
      // `@supports`. The two were disagreeing about the identical declaration; now there is one
      // answer, reached through one evaluator.
      if (typeof globalThis.CSS === 'undefined') {
        globalThis.CSS = {
          escape: function(v) { return String(v).replace(/([^\w-])/g, '\\$1'); },
          // Both spec forms: `supports(conditionText)` and `supports(property, value)`.
          supports: function (a, b) {
            if (typeof __cssSupports !== 'function') { return false; }
            if (arguments.length >= 2) {
              var prop = String(a), val = String(b);
              // The 2-argument form takes a property and a value, NOT a condition — so a value
              // carrying its own parens/braces must not be able to close the probe and turn a
              // question into an injection.
              if (prop.indexOf('(') >= 0 || prop.indexOf(':') >= 0 || val === '') { return false; }
              return __cssSupports('(' + prop + ':' + val + ')');
            }
            return __cssSupports(String(a));
          }
        };
      }

      if (typeof globalThis.CSSStyleSheet === 'undefined') {
        // ── ⚠⚠⚠ **A CONSTRUCTED SHEET APPLIED ITS STYLES AND COULD NOT DESCRIBE ITSELF.**
        //
        // `new CSSStyleSheet()` + `replaceSync(css)` + `document.adoptedStyleSheets = [s]` is THE
        // web-component styling idiom, and the CASCADE half worked — the element really did turn
        // `rgb(9,8,7)`. `cssRules` stayed EMPTY, because `replaceSync` only stashed the text.
        // Chrome-measured on `'#t{…} @import "x.css"; div{…}'`:
        //
        // ```text
        //                          Chrome   before
        //   cssRules.length           2       0     ← @import dropped, two style rules kept
        //   cssRules[0].selectorText '#t'     -     ← the shim's rules had no selectorText at all
        //   after insertRule          3       1
        //   insertRule('@import …')  SyntaxError   (silently accepted)
        //   the applied colour     rgb(9,8,7)  rgb(9,8,7)   ← the half that already worked
        // ```
        //
        // ⭐ Every consumer of a constructed sheet reads it back: a design-token editor enumerates
        // `cssRules` to patch one, a theme runtime looks up a rule by `selectorText`, and a
        // component library diffs its own sheet against the one it adopted. All of them saw an
        // empty sheet that was demonstrably styling the page.
        //
        // ⚠ **THE RULES ARE BUILT BY `__ruleOf`/`__splitRules`, the SAME pair the `<style>` bridge
        // uses.** The shim had its own idea of a rule (`{cssText}` and nothing else); two
        // implementations of "what a CSS rule is" is the drift this file pays for elsewhere, and
        // reusing the bridge is what gives a constructed rule a live `selectorText` and a working
        // `.style` for free.
        //
        // ⚠ `@import` IS REMOVED, not kept: CSS-OM says a constructed sheet's `replace`/`replaceSync`
        // drops `@import` rules (they cannot load), and `insertRule` of one THROWS `SyntaxError`.
        // Accepting it silently is the false-presence shape — the rule is in the list and will never
        // load anything.
        var __dropImports = function (css) {
          if (typeof globalThis.__splitRules !== 'function') { return String(css); }
          var parts = globalThis.__splitRules(String(css)), keep = [];
          for (var i = 0; i < parts.length; i++) {
            if (!/^@import\b/i.test(parts[i])) { keep.push(parts[i]); }
          }
          return keep.join('\n');
        };
        globalThis.CSSStyleSheet = function CSSStyleSheet() {
          var self = this;
          this._text = '';
          var list = globalThis.__ruleList(function () { return self._text; },
                                function (next) { self._text = next; }, self, null);
          Object.defineProperty(this, '__list', { value: list });
          this.cssRules = list.sync();
          // ⚠ `rules` is the LEGACY ALIAS and must be the SAME array, not a copy — a caller that
          //   holds `sheet.rules` across a mutation is holding the live list.
          this.rules = this.cssRules;
        };
        globalThis.CSSStyleSheet.prototype.replaceSync = function(text) {
          this._text = __dropImports(text);
          this.__list.sync();
        };
        globalThis.CSSStyleSheet.prototype.replace = function(text) {
          this.replaceSync(text);
          return Promise.resolve(this);
        };
        globalThis.CSSStyleSheet.prototype.insertRule = function(rule, index) {
          var t = String(rule);
          if (/^\s*@import\b/i.test(t)) {
            // Not a silent drop: the spec makes this a SyntaxError, and a caller that gets no
            // error believes its import will load.
            var err = new Error("Failed to execute 'insertRule': @import rules are not allowed here.");
            err.name = 'SyntaxError';
            throw err;
          }
          return this.__list.insert(t, index === undefined ? this.cssRules.length : index);
        };
        globalThis.CSSStyleSheet.prototype.deleteRule = function(i) {
          this.__list.remove(i);
        };
      }
      if (typeof document !== 'undefined' && !('adoptedStyleSheets' in document)) {
        try { document.adoptedStyleSheets = []; } catch (e) {}
      }
      if (typeof globalThis.CSSStyleDeclaration === 'undefined') {
        globalThis.CSSStyleDeclaration = function CSSStyleDeclaration(){};
      }

      if (typeof globalThis.NodeFilter === 'undefined') {
        globalThis.NodeFilter = {
          FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3,
          SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128
        };
      }
      if (typeof document !== 'undefined' && typeof document.createTreeWalker !== 'function') {
        // ⚠ On the PROTOTYPE, not on `document` (tick 776) — and this one is load-bearing rather
        // than tidy. `traversal.js` runs LATER and installs the real `TreeWalker` on
        // `Document.prototype`; had this fallback stayed an own property of the singleton it would
        // have SHADOWED the real one for the main document, silently downgrading every page to this
        // plain-object walker (no `previousNode`, no `instanceof`, REJECT treated as SKIP) while
        // leaving created documents on the good path. A promotion that fixes the second document by
        // regressing the first is not a fix.
        globalThis.__defDoc('createTreeWalker', function(root, whatToShow, filter) {
          if (whatToShow === undefined || whatToShow === null) whatToShow = 0xFFFFFFFF;
          var show = function(n) {
            var t = n.nodeType;
            var bit = t === 1 ? 1 : (t === 3 ? 4 : (t === 8 ? 128 : 0));
            return (whatToShow & bit) !== 0;
          };
          var verdict = function(n) {
            if (!filter) return 1;
            var f = (typeof filter === 'function') ? filter : filter.acceptNode;
            if (typeof f !== 'function') return 1;
            return f.call(filter, n) || 1;
          };
          var w = {
            root: root, currentNode: root, whatToShow: whatToShow, filter: filter,
            nextNode: function() {
              var n = this.currentNode;
              while (true) {
                // Depth-first, in document order — the order a template's holes are numbered in.
                var next = n.firstChild;
                if (!next) {
                  var c = n;
                  while (c && c !== this.root && !c.nextSibling) { c = c.parentNode; }
                  next = (c && c !== this.root) ? c.nextSibling : null;
                }
                if (!next) { return null; }
                n = next;
                this.currentNode = n;
                if (show(n) && verdict(n) === 1) { return n; }
                // FILTER_REJECT/SKIP: keep walking. (A true REJECT should skip the subtree; treating
                // it as SKIP over-visits but never under-visits, and under-visiting is what loses
                // bindings.)
              }
            },
            parentNode: function() {
              var p = this.currentNode && this.currentNode.parentNode;
              if (p && p !== this.root.parentNode) { this.currentNode = p; return p; }
              return null;
            },
            firstChild: function() {
              var c = this.currentNode && this.currentNode.firstChild;
              if (c) { this.currentNode = c; return c; }
              return null;
            },
            nextSibling: function() {
              var s = this.currentNode && this.currentNode.nextSibling;
              if (s) { this.currentNode = s; return s; }
              return null;
            }
          };
          return w;
        });
      }

      if (typeof globalThis.requestIdleCallback === 'undefined') {
        globalThis.requestIdleCallback = function(cb){
          return setTimeout(function(){ cb({ didTimeout: false, timeRemaining: function(){ return 5; } }); }, 0);
        };
        globalThis.cancelIdleCallback = function(){};
      }
      // ── **A THROWING TASK MUST NOT KILL THE EVENT LOOP.** ──────────────────────────────────
      //
      // It did. `NEXT_TASK` called `t()` bare; the exception propagated out of the eval, the Rust
      // `?` on it aborted `run()`, and **every task queued after the throwing one never ran.** One
      // bad `setTimeout` callback silently stopped the page's clock.
      //
      // The spec says: **report the exception, then keep going.** The loop is not allowed to care.
      // A real browser fires `window.onerror` / an `error` event and takes the next task.
      //
      // Found by WPT: dozens of `dom/nodes` files reported NOTHING, because a test threw, the loop
      // died, and `testharness.js`'s completion callback — itself a queued task — never ran. The
      // score looked like "we fail these tests". The truth was "we stopped running".
      //
      // `__errors` is deliberately kept: it is the storage the **unhandled-error harvester** wants,
      // and it means a page's silent breakage is now a thing that can be READ OUT rather than
      // guessed at.
      //
      // ── **AND FOR 675 TICKS THAT ARRAY WAS THE ONLY PLACE IT WENT** (tick 675). ────────────────
      //
      // This funnel carries every DEFERRED throw on the app web: a `setTimeout` callback, a
      // microtask, a `MutationObserver` callback, an inline `on*` handler, an event listener. It
      // pushed the error into `__errors` and stopped — and `__errors` is read by exactly one caller
      // in this tree, `manuk-wpt`'s diag JSON. So on a real site every one of those throws was
      // **stored and never said**, which is `G_SILENT_FAIL`'s own subject one step past where that
      // gate was looking. A harvester cannot harvest what is never emitted.
      //
      // **The address comes with it.** Tick 666 lifted `fileName`/`lineNumber`/`stack` off an
      // exception on the *native* boundary (`pending_exception`) and stopped there, leaving the two
      // JS paths stringifying the message alone — one rule, three implementations, which is the
      // class this project has now been bitten by nine ticks running. On minified production code
      // `"TypeError: e.children is undefined"` is a sentence about every variable on the page.
      // These properties are SpiderMonkey's own on an `Error`; a thrown non-object (`throw 42`)
      // has none and degrades to exactly the old string rather than to a lie about its origin.
      globalThis.__errors = [];
      globalThis.__errorAddr = function (e) {
        try {
          if (!e || typeof e !== 'object') { return null; }
          var f = e.fileName ? String(e.fileName) : '';
          if (!f) { return null; }
          var l = (typeof e.lineNumber === 'number' && e.lineNumber > 0) ? (e.lineNumber | 0) : 0;
          var c = (typeof e.columnNumber === 'number' && e.columnNumber > 0) ? (e.columnNumber | 0) : 0;
          return { file: f, line: l, col: c };
        } catch (x) { return null; }
      };
      // ── **IN ERROR REPORTING MODE** (HTML §8.1.7.1, tick 1480). ─────────────────────────────
      //
      // Reporting an exception DISPATCHES an `error` event and calls `onerror`. Either can itself
      // throw — and as of this tick every window-level handler throw is routed back here, which
      // closes the loop: a throwing `window.onerror` would report its own throw, forever.
      //
      // The spec has exactly this flag for exactly this reason: *"If the global object is in error
      // reporting mode, abort these steps."* Set on entry, cleared on exit, so SEQUENTIAL reports
      // are unaffected and only a NESTED one is dropped. This is not defence in depth against a
      // hypothetical — without it the fixture below is an infinite recursion.
      globalThis.__inErrorReport = false;
      globalThis.__reportError = function (e) {
        if (globalThis.__inErrorReport) { return; }
        globalThis.__inErrorReport = true;
        try {
        try {
          var msg = String((e && e.message) ? e.message : e);
          var at = globalThis.__errorAddr(e);
          var stack = (e && typeof e === 'object' && e.stack) ? String(e.stack) : '';
          __errors.push(stack || msg);
          // SAID OUT LOUD. The one-line summary stays greppable and the stack goes last, the same
          // shape `pending_exception` prints on the native side.
          //
          // **DEDUPED BY (message, address), because this funnel is the one that can flood.** A
          // throwing `setInterval` reaches the runaway-timer ceiling at 20,000 tasks, and 20,000
          // identical stacks in the log is the same failure as zero of them: the signal a developer
          // needs is buried instead of missing. The first occurrence is printed in full; repeats are
          // counted and announced once, at the tenth and then every hundredth, so a *rate* is still
          // visible. The distinct-key table is capped so a page minting unique messages cannot grow
          // it without bound.
          try {
            var where = at ? (' at ' + at.file + ':' + at.line + ':' + at.col) : '';
            // ── **AND OUT OF THE JS WORLD** (tick 1480). `__errors` is a JS array; a host that
            //    wants to know why a page booted into a shell cannot read one. Every deferred
            //    throw now also lands in the ONE native list the two top-level paths write to,
            //    so `Page::boot_errors` is the whole answer instead of two thirds of it.
            //    Unconditional — the DEDUPE below decides what gets PRINTED, not what gets
            //    counted, and a harvest that dropped repeats could not see a throwing interval
            //    at all. The native side caps its own storage.
            try { __hostScriptError(msg + where); } catch (x) {}
            var key = msg + where;
            var seen = globalThis.__errSeen || (globalThis.__errSeen = {});
            var n = (seen[key] || 0) + 1;
            if (Object.keys(seen).length < 200 || seen[key]) { seen[key] = n; }
            if (n === 1) {
              __hostLog('warn', 'uncaught (reported): ' + msg + where + (stack ? '\n' + stack : ''));
            } else if (n === 10 || n % 100 === 0) {
              __hostLog('warn', 'uncaught (reported) x' + n + ' (same site): ' + msg + where);
            }
          } catch (x) {}
          // ── **`window.onerror` FIRED TWICE, AND THE SECOND TIME WITH `[object Object]`.** ──
          //
          // Measured against headless Chrome on one fixture (a throwing `load` listener, an
          // `onerror` and an `error` listener that both append to a log):
          //
          // ```text
          //   Chrome   onerror:Uncaught TypeError: … | errevt:… | second-listener-ran
          //   ours     onerror:winload-threw | errevt:winload-threw | onerror:[object Object] | …
          // ```
          //
          // The extra row is this block calling `globalThis.onerror` DIRECTLY and then dispatching
          // an `error` event, whose own dispatcher reads `g['on' + type]` and calls it again — with
          // the EVENT, not the unpacked argument list. `window.onerror` is an event handler for
          // `error` with a special (`ErrorEventHandler`) signature; it is invoked exactly once, BY
          // the dispatch. Two invocations means every error-reporting SDK on the page double-counts,
          // and half its reports carry `[object Object]` as the message.
          //
          // So the direct call is now the FALLBACK for a realm with no `dispatchEvent`, and the
          // dispatcher owns the unpacking (`__fireWindowEvent`, which special-cases `error`). One
          // rule, one implementation, in the place that already had to know about `on<type>`.
          var dispatched = false;
          if (typeof globalThis.dispatchEvent === 'function') {
            var init = {
              message: msg, error: e,
              filename: at ? at.file : '', lineno: at ? at.line : 0, colno: at ? at.col : 0
            };
            var ev;
            try { ev = new ErrorEvent('error', init); }
            catch (x) { ev = { type: 'error', message: msg, error: e,
                               filename: init.filename, lineno: init.lineno, colno: init.colno }; }
            try { globalThis.dispatchEvent(ev); dispatched = true; } catch (x) {}
          }
          if (!dispatched && typeof globalThis.onerror === 'function') {
            try {
              globalThis.onerror(msg, at ? at.file : '', at ? at.line : 0, at ? at.col : 0, e);
            } catch (x) {}
          }
        } catch (x) { /* reporting must never itself throw — that would kill the loop again */ }
        } finally { globalThis.__inErrorReport = false; }
      };

      // ── **`DOMException` — it did not exist at all.** ───────────────────────────────────────
      //
      // Every DOM method that is specified to *fail* fails by throwing one of these. Without it,
      // `e instanceof DOMException` is a ReferenceError, and WPT's `assert_throws_dom` — which a
      // very large fraction of `dom/` uses — cannot even express its assertion.
      //
      // **Defining it does NOT make our methods throw.** They still do not, and the tests that
      // demand a throw will now honestly FAIL rather than error out the whole file. That is the
      // point: the failures become a *work list* (which methods must validate their arguments)
      // instead of a wall of NO_REPORT that hides everything behind it.
      if (typeof globalThis.DOMException === 'undefined') {
        var DOM_CODES = {
          IndexSizeError: 1, HierarchyRequestError: 3, WrongDocumentError: 4,
          InvalidCharacterError: 5, NoModificationAllowedError: 7, NotFoundError: 8,
          NotSupportedError: 9, InUseAttributeError: 10, InvalidStateError: 11,
          SyntaxError: 12, InvalidModificationError: 13, NamespaceError: 14,
          InvalidAccessError: 15, TypeMismatchError: 17, SecurityError: 18, NetworkError: 19,
          AbortError: 20, URLMismatchError: 21, QuotaExceededError: 22, TimeoutError: 23,
          InvalidNodeTypeError: 24, DataCloneError: 25
        };
        var DE = function DOMException(message, name) {
          var e = Error.call(this, message);
          this.message = message === undefined ? '' : String(message);
          this.name = name === undefined ? 'Error' : String(name);
          this.code = DOM_CODES[this.name] || 0;
          if (e.stack) { this.stack = e.stack; }
        };
        DE.prototype = Object.create(Error.prototype);
        DE.prototype.constructor = DE;
        DE.prototype.toString = function () { return this.name + ': ' + this.message; };
        Object.keys(DOM_CODES).forEach(function (n) {
          Object.defineProperty(DE, n, { value: DOM_CODES[n] });
        });
        // The LEGACY numeric code constants (`DOMException.INDEX_SIZE_ERR` …). Code checks
        // `e.code === DOMException.NOT_FOUND_ERR` constantly, and WPT asserts them directly; absent, that
        // comparison is `=== undefined` → silently wrong. On both the constructor and the prototype.
        var DE_LEGACY = {
          INDEX_SIZE_ERR:1, DOMSTRING_SIZE_ERR:2, HIERARCHY_REQUEST_ERR:3, WRONG_DOCUMENT_ERR:4,
          INVALID_CHARACTER_ERR:5, NO_DATA_ALLOWED_ERR:6, NO_MODIFICATION_ALLOWED_ERR:7, NOT_FOUND_ERR:8,
          NOT_SUPPORTED_ERR:9, INUSE_ATTRIBUTE_ERR:10, INVALID_STATE_ERR:11, SYNTAX_ERR:12,
          INVALID_MODIFICATION_ERR:13, NAMESPACE_ERR:14, INVALID_ACCESS_ERR:15, VALIDATION_ERR:16,
          TYPE_MISMATCH_ERR:17, SECURITY_ERR:18, NETWORK_ERR:19, ABORT_ERR:20, URL_MISMATCH_ERR:21,
          QUOTA_EXCEEDED_ERR:22, TIMEOUT_ERR:23, INVALID_NODE_TYPE_ERR:24, DATA_CLONE_ERR:25
        };
        Object.keys(DE_LEGACY).forEach(function (n) {
          Object.defineProperty(DE, n, { value: DE_LEGACY[n], enumerable: true });
          Object.defineProperty(DE.prototype, n, { value: DE_LEGACY[n], enumerable: true });
        });
        globalThis.DOMException = DE;
      }

      // ── **THE BRAND — `Object.prototype.toString.call(node)` MUST NAME THE INTERFACE.** ──────
      //
      // ⚠⚠⚠ **MEASURED, AND IT IS A WHOLE-PAGE WIPE, NOT A COSMETIC READ (t862).** `www.otomoto.pl`
      // is server-rendered — the ~1,300-tag document arrives complete — and this engine scored it
      // `render-failed`, coverage **0.4%**, a BLANK page, in nine consecutive sweeps. The chain, read
      // out of the page's own console:
      //
      // ```text
      //   {}.toString.call(div)  ==  "[object Object]"     (Chrome: "[object HTMLDivElement]")
      //     -> tippy.js `isElement(t)` = str.indexOf('Element]') > -1   ->  FALSE
      //     -> tippy() returns its ARRAY of instances instead of instances[0]
      //     -> TypeError: can't access property "popperOptions", r.props is undefined
      //     -> TypeError: r.destroy is not a function
      //     -> React error boundary -> Next.js "client-side exception" -> renders /_error
      //     -> THE SERVER-RENDERED DOM IS TORN DOWN AND REPLACED WITH NOTHING
      // ```
      //
      // The brand check is the oldest duck-typing idiom on the web and it is everywhere — tippy,
      // lodash's `isElement`, jQuery, every `isPlainObject`, every serializer. `[object Object]` is
      // not a missing answer a caller routes around; it is a WRONG answer of the RIGHT TYPE
      // (t733-736), which is the shape that gets believed.
      //
      // **Why an accessor on `EventTarget.prototype` rather than WebIDL's data property per
      // interface prototype.** The spec puts a non-writable `Symbol.toStringTag` on each interface
      // prototype object, valued the interface name. That requires per-tag prototypes, and this
      // engine has exactly five DOM prototypes (`dom_protos`): every element, whatever its tag, is
      // `instance -> HTMLElement.prototype -> ...`. A data property on `HTMLElement.prototype` would
      // therefore brand a `<div>` and an `<a>` identically — right shape, wrong answer. One accessor
      // at the ROOT of the chain, resolving from the object it is called on, gets every element its
      // own correct name from the ONE table `iface()` already builds. Tiering the prototypes properly
      // is its own tick; this is the observable, and the observable is what pages read.
      //
      // ⚠ **THE HONEST LIMITS, named rather than smoothed over.** An SVG element gets `SVGElement`
      // where Chrome gives `SVGSVGElement`/`SVGCircleElement` for the tags we do not name — coarser,
      // and still TRUE, since every one of them is an `SVGElement`. Non-node platform objects
      // (`CSSStyleRule`, `IDBDatabase`, a 2D context) are not in this chain and keep `[object
      // Object]`; their `instanceof` predicates are duck-typed, so there is no object to hang a
      // brand on without inventing one.
      (function () {
        var ET = globalThis.__protoEventTarget;
        if (!ET) { return; }
        var SVG_NS = 'http://www.w3.org/2000/svg';
        // The prototypes themselves are branded by IDENTITY. They are `NODE_CLASS` objects with
        // undefined reserved slots (deliberately — see `dom_protos`), so `this.nodeType` is
        // `undefined` on them and the nodeType switch below cannot name them.
        var PROTOS = [
          [globalThis.__protoEventTarget,      'EventTarget'],
          [globalThis.__protoNode,             'Node'],
          [globalThis.__protoElement,          'Element'],
          [globalThis.__protoHTMLElement,      'HTMLElement'],
          [globalThis.__protoDocument,         'Document'],
          [globalThis.__protoDocumentFragment, 'DocumentFragment'],
          [globalThis.__protoShadowRoot,       'ShadowRoot']
        ];
        function brand(o) {
          if (o === globalThis) { return 'Window'; }
          for (var i = 0; i < PROTOS.length; i++) {
            if (PROTOS[i][0] && o === PROTOS[i][0]) { return PROTOS[i][1]; }
          }
          if (!o) { return undefined; }
          switch (o.nodeType) {
            case 1: {
              var named = TAG_IFACE[o.tagName];
              if (named) { return named; }
              // Not in the interface list. Namespace first — calling an SVG element an
              // `HTMLUnknownElement` would be actively wrong, not merely vague.
              if (o.namespaceURI === SVG_NS) { return 'SVGElement'; }
              // A name containing `-` is a valid custom-element name and the spec gives it plain
              // `HTMLElement`; anything else the HTML spec does not define is `HTMLUnknownElement`.
              // Getting that pair backwards is the one way this can be actively wrong, which is why
              // it reuses `KNOWN_SET` — the same set `iface('HTMLUnknownElement', …)` narrows on.
              if (!KNOWN_SET[o.tagName] && o.tagName.indexOf('-') === -1) { return 'HTMLUnknownElement'; }
              return 'HTMLElement';
            }
            case 3:  return 'Text';
            case 4:  return 'CDATASection';
            case 7:  return 'ProcessingInstruction';
            case 8:  return 'Comment';
            // Chrome brands an HTML document `HTMLDocument`, an XML one `XMLDocument`, and
            // `document.implementation.createDocument()` really does build the latter here.
            case 9:  return (typeof o.contentType === 'string' && o.contentType.indexOf('html') === -1)
                              ? 'XMLDocument' : 'HTMLDocument';
            case 10: return 'DocumentType';
            // A shadow root and a fragment are both nodeType 11; `host` is what separates them.
            case 11: return o.host ? 'ShadowRoot' : 'DocumentFragment';
          }
          return undefined;   // not a node: leave the built-in tag alone
        }
        try {
          Object.defineProperty(ET, Symbol.toStringTag, {
            configurable: true,
            get: function () { return brand(this); }
          });
        } catch (e) { /* never worth taking the page down for a brand */ }
        // `window` is not in the DOM chain, and `Object.prototype.toString.call(window)` is how a
        // library tells a real global from a sandboxed stand-in.
        try {
          Object.defineProperty(globalThis, Symbol.toStringTag, {
            configurable: true, value: 'Window'
          });
        } catch (e) {}
        // ── `node.constructor.name` — the SAME question, asked through the other door, and it was
        // answering `"Object"` for every node because `Object.prototype.constructor` was the nearest
        // one in the chain. Resolved from the same table so the two can never disagree. Falls back to
        // `Object` (today's answer) when the interface object does not exist, because a `constructor`
        // that is `undefined` is worse than one that is merely coarse — `new x.constructor()` throws.
        try {
          Object.defineProperty(ET, 'constructor', {
            configurable: true,
            get: function () {
              var n = brand(this);
              var C = n && globalThis[n];
              return typeof C === 'function' ? C : Object;
            },
            set: function (v) {
              Object.defineProperty(this, 'constructor',
                { value: v, writable: true, configurable: true });
            }
          });
        } catch (e) {}
      })();

      // ── ⭐⭐⭐ **`HTMLELEMENT.PROTOTYPE` IS NOT THE PROTOTYPE ELEMENTS USE, AND `super.x()` GOES
      //    THROUGH THE ONE NOBODY FILLED IN.** ──────────────────────────────────────────────────
      //
      // Found by the t1406 sweep's throw histogram (`TypeError: super.getAttribute is not a
      // function`, 5 hits) and reproduced in four lines:
      //
      // ```text
      //                                                        chrome     before
      //   this.getAttribute('data-x')       inside a CE         'hello'    'hello'
      //   super.getAttribute('data-x')      ← THE IDIOM         'hello'    THREW: not a function
      //   super.setAttribute / super.closest                    works      THREW
      //   typeof HTMLElement.prototype.getAttribute             function   undefined
      //   a <div>'s chain:  instance -> __HP -> Element.prototype -> Node.prototype -> EventTarget
      //                     ...and HTMLElement.prototype IS NOT IN IT
      // ```
      //
      // The custom-elements shim gives the `HTMLElement` CONSTRUCTOR a fresh prototype on purpose (an
      // upgrade grafts members onto the host object, because a reflector's prototype cannot be
      // swapped). So there are two objects both entitled to the name, and everything this engine has
      // spent ticks adding — `currentSrc`, `complete`, `naturalWidth`, `checkValidity`, `showModal`,
      // the popover four — went on `__HP`, while `class X extends HTMLElement` and every
      // `'feature' in HTMLElement.prototype` detection read the OTHER one.
      //
      // `super.<method>()` is the ordinary way a custom element extends a DOM method: every Lit,
      // Stencil and vanilla component that overrides `getAttribute`/`setAttribute`/`addEventListener`
      // and calls through to the base does exactly this. It throws inside `connectedCallback`, so the
      // element never upgrades and its whole subtree stays inert.
      //
      // ⭐⭐⭐ **AND THE FIX IS A JOIN, NOT A MIRROR.** The first attempt copied names across, and it
      // was wrong twice over: a hand-kept list is the t1351 shape (a plural asserting a sample, which
      // is exactly what t1395's eight names were), and even a DERIVED copy misses the members that are
      // not `__HP`'s OWN — `getAttribute` lives on `Element.prototype`, two links further up, so
      // `'getAttribute' in __HP` is true and no copy of `__HP`'s own names ever carries it. The
      // constructor's prototype was not missing a LIST; it was missing a CHAIN. One
      // `Object.setPrototypeOf(HTMLElement.prototype, __HP)` gives it every member of `__HP`,
      // `Element.prototype`, `Node.prototype` and `EventTarget.prototype` at once, forever, including
      // everything added after this line ever runs.
      //
      // Installed HERE, last, because the constructor's prototype must exist and `__HP` must be
      // finished; a join taken early is harmless but the guard below reads a half-built chain.
      try {
        var __hp2 = globalThis.__protoHTMLElement;
        var __cp = globalThis.HTMLElement && globalThis.HTMLElement.prototype;
        if (__hp2 && __cp && __cp !== __hp2) {
          // The cycle guard, and it is not decoration: if `__HP` ever came to chain THROUGH the
          // constructor's prototype, joining them the other way makes an infinite chain and every
          // property lookup on any element hangs — a Bar 0 from one line.
          var __cyc = false, __w = __hp2, __n = 0;
          while (__w && __n++ < 32) { if (__w === __cp) { __cyc = true; break; } __w = Object.getPrototypeOf(__w); }
          if (!__cyc) {
            Object.setPrototypeOf(__cp, __hp2);
          }
        }
      } catch (e) {}

      // ── **GLOBAL EVENT HANDLER IDL ATTRIBUTES EXIST, `null` UNTIL ASSIGNED.** ───────────────
      // React decides at module load whether the browser has a native `input` event:
      // `'oninput' in document`, else `typeof div.oninput === 'function'` after `setAttribute`. Here
      // both answered no — the `on*` properties were only ever expandos created by assignment — so
      // React fell back to its IE9 polyfill (focusin/propertychange/selectionchange) and `onChange`
      // NEVER fired for any text input: a controlled field kept the typed text in the DOM, then
      // re-rendered back to its old state value (opendining's phone "Enter a valid phone number").
      // Chrome has every one of these as `null` on the element / document / window prototype.
      (function () {
        var names = ['abort', 'blur', 'cancel', 'canplay', 'canplaythrough', 'change', 'click', 'close',
          'contextmenu', 'cuechange', 'dblclick', 'drag', 'dragend', 'dragenter', 'dragleave', 'dragover',
          'dragstart', 'drop', 'durationchange', 'emptied', 'ended', 'error', 'focus', 'formdata', 'input',
          'invalid', 'keydown', 'keypress', 'keyup', 'load', 'loadeddata', 'loadedmetadata', 'loadstart',
          'mousedown', 'mouseenter', 'mouseleave', 'mousemove', 'mouseout', 'mouseover', 'mouseup', 'pause',
          'play', 'playing', 'progress', 'ratechange', 'reset', 'resize', 'scroll', 'seeked', 'seeking',
          'select', 'slotchange', 'stalled', 'submit', 'suspend', 'timeupdate', 'toggle', 'volumechange',
          'waiting', 'wheel', 'beforeinput', 'copy', 'cut', 'paste', 'pointerdown', 'pointerup',
          'pointermove', 'pointerenter', 'pointerleave', 'pointerover', 'pointerout', 'pointercancel',
          'gotpointercapture', 'lostpointercapture', 'touchstart', 'touchend', 'touchmove', 'touchcancel',
          'animationstart', 'animationend', 'animationiteration', 'transitionend', 'auxclick',
          'selectstart', 'beforetoggle', 'securitypolicyviolation'];
        var targets = [globalThis.__protoHTMLElement];
        try { var dp = Object.getPrototypeOf(document); if (dp && targets.indexOf(dp) < 0) { targets.push(dp); } } catch (e) {}
        targets.forEach(function (t) {
          if (!t) { return; }
          names.forEach(function (n) {
            var k = 'on' + n;
            if (!(k in t)) {
              try { Object.defineProperty(t, k, { value: null, writable: true, configurable: true, enumerable: true }); } catch (e) {}
            }
          });
        });
      })();

      // ── **THE INERT INTERFACE SURFACE, INSTALLED LAST.** ────────────────────────────────────
      // Everything real has had its chance to define itself by now. Whatever is still `undefined`
      // gets a named, inert constructor so that referencing it is not a ReferenceError.
      //
      // **Last is the whole point.** Installed first (as it was until the WPT tick), a stub here
      // shadowed the real `AbortSignal` defined further down and silently disabled it. See the long
      // comment at the list itself.
      __inertNames.forEach(function (n) {
        if (typeof globalThis[n] === 'undefined') {
          var C = function () {};
          Object.defineProperty(C, 'name', { value: n });
          C.prototype = {};
          globalThis[n] = C;
        }
      });
    })();

"#;

/// Name (callback source, truncated) of the task `NEXT_TASK` will pick next — same selection rule.
/// Only evaluated when `MANUK_TASK_TRACE` is set (see [`trace_peek`]).
const PEEK_TASK: &str = "(function(){ \
     var bi = -1; \
     for (var i = 0; i < __tasks.length; i++) { \
       var a = __tasks[i]; \
       if (a.w > __timeBudget) { continue; } \
       if (bi < 0) { bi = i; continue; } \
       var b = __tasks[bi]; \
       if (a.w < b.w || (a.w === b.w && a.s < b.s)) { bi = i; } \
     } \
     if (bi < 0) return null; \
     return String(__tasks[bi].u || __tasks[bi].f).replace(/\\s+/g, ' ').slice(0, 240); })()";

/// The task the tick is about to run, readable from another thread when the JS thread never returns
/// (a native allocation loop reaches no interrupt check, and ptrace is blocked by yama).
static TRACE_CURRENT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static TRACE_AT: std::sync::Mutex<Option<(std::time::Instant, u64)>> = std::sync::Mutex::new(None);
static TRACE_WATCHDOG: std::sync::Once = std::sync::Once::new();

/// Stage marker for the `MANUK_TASK_TRACE` watchdog: which eval / native step the JS thread entered last.
fn trace_stage(label: &str) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("MANUK_TASK_TRACE").is_ok()) {
        return;
    }
    if let Ok(mut g) = TRACE_STAGE.lock() {
        *g = Some((label.to_string(), std::time::Instant::now()));
    }
}
static TRACE_STAGE: std::sync::Mutex<Option<(String, std::time::Instant)>> =
    std::sync::Mutex::new(None);

/// `MANUK_TASK_TRACE=<secs>`: record the task about to run; after `<secs>` a watchdog thread prints
/// `SPINNER_SUMMARY task="..."` to stderr (once) naming it. No-op, zero cost, when unset.
fn trace_peek(rt: &mut Runtime, global: mozjs::rust::HandleObject) {
    let Some(secs) = std::env::var("MANUK_TASK_TRACE")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return;
    };
    TRACE_WATCHDOG.call_once(|| {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(secs));
            let cur = TRACE_CURRENT.lock().ok().and_then(|g| g.clone());
            let (age, n) = TRACE_AT
                .lock()
                .ok()
                .and_then(|g| *g)
                .map(|(t, n)| (t.elapsed().as_secs(), n))
                .unwrap_or((0, 0));
            let stage = TRACE_STAGE
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .map(|(l, t)| format!("{l} entered {}s ago", t.elapsed().as_secs()))
                .unwrap_or_default();
            eprintln!(
                "SPINNER_SUMMARY t={}s stage=\"{}\" peeks={} last_peek_age_s={} task=\"{}\"",
                secs,
                stage,
                n,
                age,
                cur.unwrap_or_else(|| "(none)".into())
            );
        });
    });
    let name = match eval_string(rt, global, PEEK_TASK, "event_loop_peek.js") {
        Ok(Some(n)) => Some(n),
        Ok(None) => Some("(no runnable task)".to_string()),
        Err(e) => Some(format!("(peek failed: {e})")),
    };
    if let Ok(mut g) = TRACE_CURRENT.lock() {
        *g = name;
    }
    if let Ok(mut g) = TRACE_AT.lock() {
        let n = g.map(|(_, n)| n).unwrap_or(0) + 1;
        *g = Some((std::time::Instant::now(), n));
    }
}

/// `MANUK_TASK_MS=1`: one stderr line per macrotask (`TASKMS ms=.. at=.. ran|cut name=".."`), the wall
/// ms of that task's eval and the callback source that names it. The name is peeked BEFORE the clock
/// starts, so only the task is billed. Unset: a cached bool check and nothing else.
fn task_ms_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MANUK_TASK_MS").is_some())
}

/// USABLE.1.b.a.a.a.d.b.a.a: a task that ran at least this long has its wall time charged to the virtual
/// clock (see [`charge_slow_task`]).
pub const SLOW_TASK_MS: u128 = 50;

/// **Time passes while a slow task runs.** The virtual clock jumps to each task's due time and nowhere
/// else, so a 50 ms poller whose every run costs a second of forced reflow moved the clock 50 ms per
/// SECOND of wall: on a loaded machine apnews' drains each ran one such poll before their wall budget
/// ended them, the clock sat at ~1.25 s at paint, and BlueConic's own `setTimeout(remove anti-flicker
/// style, 1250)` was never reached — `body{opacity:0}` painted a white viewport (7/25 trap runs). In a
/// browser that timer is overdue the moment the slow poll returns and runs before the poll's next turn.
/// So a task that ran >= [`SLOW_TASK_MS`] advances `__now` by its wall time, capped at `__timeBudget`
/// (the clock never outruns its window). Off under `--deterministic` (wall time is not replayable) and
/// with `MANUK_TASK_CLOCK_OFF` (the gate's mutation). Gate: `engine/page/tests/u1_slow_task_advances_clock.rs`.
fn charge_slow_task(rt: &mut Runtime, global: mozjs::rust::HandleObject, ms: u128) {
    if ms < SLOW_TASK_MS
        || crate::determinism::enabled()
        || std::env::var_os("MANUK_TASK_CLOCK_OFF").is_some()
    {
        return;
    }
    let _ = eval(
        rt,
        global,
        &format!("if (__now + {ms} < __timeBudget) {{ __now += {ms}; }} else if (__timeBudget > __now) {{ __now = __timeBudget; }}"),
        "event_loop_charge.js",
    );
}

/// Whether `NEXT_TASK`'s result says a task ran (a number; `false` = nothing ran).
fn ran_a_task(r: &Result<mozjs::jsapi::Value, String>) -> bool {
    r.as_ref().map(|v| v.is_number()).unwrap_or(false)
}

/// USABLE.0.a.b.b.a.a.a.a: owner tagging. With `MANUK_NET_TRACE` on, each macrotask and microtask also emits
/// `js_owner <dur_us> <task|micro> <callback source or script url, whitespace-collapsed, <=240 chars>`, so
/// scripts/twitch-budget.py can name who owns the event-loop time. `MANUK_NET_TRACE_NO_OWNER=1` drops the
/// tag (the check's mutation). Off (one cached bool) when tracing is off.
fn owner_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        manuk_net::nettrace::enabled() && std::env::var_os("MANUK_NET_TRACE_NO_OWNER").is_none()
    })
}

fn trace_owner(kind: &str, name: &str, t: std::time::Instant) {
    manuk_net::nettrace::emit(
        "js_owner",
        &format!(
            "{}\t{kind}\t{}",
            t.elapsed().as_micros(),
            name.replace(['\t', '\n', '\r'], " ")
        ),
    );
}

/// USABLE.0.a.b.b.a.a.a.a.a: open a stack-sample window around an owner (needs `MANUK_JS_SAMPLE=1`).
fn sample_open(rt: &mut Runtime) -> bool {
    if owner_on() && crate::watchdog::sample_enabled() {
        crate::watchdog::sample_begin(unsafe { rt.cx().raw_cx() });
        true
    } else {
        false
    }
}

/// Close the window and trace what ran under the owner: one `js_stack` line per distinct stack,
/// `js_stack <count> <task|micro> <samples in window> <owner, <=100 chars> <stack, innermost first, " < ">`.
fn sample_close(open: bool, kind: &str, owner: &str) {
    if !open {
        return;
    }
    let all = crate::watchdog::sample_end();
    let total = all.len();
    let mut agg: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for st in all {
        let mut frames: Vec<&str> = st
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        frames.truncate(24);
        *agg.entry(frames.join(" < ")).or_default() += 1;
    }
    let own: String = owner
        .chars()
        .take(100)
        .collect::<String>()
        .replace(['\t', '\n', '\r'], " ");
    for (stack, n) in agg {
        let stack: String = stack
            .chars()
            .take(2400)
            .collect::<String>()
            .replace(['\t', '\n', '\r'], " ");
        manuk_net::nettrace::emit("js_stack", &format!("{n}\t{kind}\t{total}\t{own}\t{stack}"));
    }
}

/// Run the next macrotask (`NEXT_TASK`), timing it when `MANUK_TASK_MS` is set. Same result as `eval`.
fn run_next_task(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    started: std::time::Instant,
) -> Result<mozjs::jsapi::Value, String> {
    if !task_ms_on() {
        let owner = if owner_on() {
            eval_string(rt, global, PEEK_TASK, "event_loop_task_name.js")
                .ok()
                .flatten()
        } else {
            None
        };
        let sampling = owner.is_some() && sample_open(rt);
        let t0 = std::time::Instant::now();
        let r = eval(rt, global, NEXT_TASK, "event_loop_tick.js");
        if let Some(o) = &owner {
            trace_owner("task", o, t0);
            sample_close(sampling, "task", o);
        }
        if ran_a_task(&r) {
            charge_slow_task(rt, global, t0.elapsed().as_millis());
        }
        return r;
    }
    let name = eval_string(rt, global, PEEK_TASK, "event_loop_task_name.js")
        .ok()
        .flatten()
        .unwrap_or_default();
    // The forced-reflow share of this task is split out, because the boundary tick inside NEXT_TASK
    // can lay out (transitions/animations) and that time belongs to no page callback.
    let (rn0, ru0) = crate::dom_bindings::reflow_cost();
    let t0 = std::time::Instant::now();
    let r = eval(rt, global, NEXT_TASK, "event_loop_tick.js");
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (rn1, ru1) = crate::dom_bindings::reflow_cost();
    let reflow_ms = (ru1 - ru0) as f64 / 1000.0;
    let reflow_n = rn1 - rn0;
    let at = started.elapsed().as_secs_f64() * 1000.0;
    let name = name.replace('"', "'");
    if r.as_ref()
        .map(|v| v.is_boolean() && !v.to_boolean())
        .unwrap_or(true)
    {
        // Nothing ran (or the eval was cut before it could say): not a task, so not a row.
        if r.is_err() {
            eprintln!("TASKMS ms={ms:.3} reflow_ms={reflow_ms:.3} reflow_n={reflow_n} at={at:.3} cut name=\"{name}\"");
        }
        return r;
    }
    eprintln!("TASKMS ms={ms:.3} reflow_ms={reflow_ms:.3} reflow_n={reflow_n} at={at:.3} ran name=\"{name}\"");
    charge_slow_task(rt, global, ms as u128);
    r
}

/// Run the next macrotask if any; report whether one ran.
const NEXT_TASK: &str = "(function(){ \
     var bi = -1; \
     for (var i = 0; i < __tasks.length; i++) { \
       var a = __tasks[i]; \
       if (a.w > __timeBudget) { continue; } \
       if (bi < 0) { bi = i; continue; } \
       var b = __tasks[bi]; \
       if (a.w < b.w || (a.w === b.w && a.s < b.s)) { bi = i; } \
     } \
     if (bi < 0) return false; \
     var t = __tasks.splice(bi, 1)[0]; \
     if (t.w > __now) { __now = t.w; } \
     try { var te = document.__manukTransitionTick(__now); \
       if (te) { te = JSON.parse(te); for (var k = 0; k < te.length; k++) { \
         try { var o = {type: te[k][1], elapsedTime: te[k][3], pseudoElement: '', bubbles: true, cancelable: false}; if (String(te[k][1]).indexOf('animation') === 0) { o.animationName = te[k][2]; } else { o.propertyName = te[k][2]; } __dispatchEvent(te[k][0], o); } catch (e2) { __reportError(e2); } } } \
     } catch (e1) {} \
     try { t.f(); } catch (e) { __reportError(e); } \
     return __now + 1; })()";

/// Interpret `NEXT_TASK`'s result: `false` = nothing ran; a number = a task ran and the number is the
/// virtual clock + 1, which is forwarded to the CSS transition clock (virtual timers jump time, so
/// wall time alone never reaches a transition sampled from a `setTimeout`).
fn task_ran(v: &mozjs::jsval::JSVal) -> bool {
    if v.is_number() {
        manuk_css::transition::set_virtual_ms(v.to_number() - 1.0);
        true
    } else {
        v.is_boolean() && v.to_boolean()
    }
}

/// **THE ANIMATION CLOCK FOR A HOST THAT HAS NO FRAMES.** A framework's view transition (Microsoft's
/// sign-in: `slideOut` → `onAnimationEnd` → render the next view) is gated on `animationend`, and
/// `animationend` is produced only by sampling a live animation as the clock moves. A real host ticks
/// per frame; the load path runs the event loop to quiescence and then stops — so the page sat on its
/// loading shell forever (login.live.com: 44.6% of Chrome's elements, the form never built).
///
/// At idle, if an animation is waiting to go live or a live one has a finite next boundary, advance the
/// virtual clock to it and deliver whatever that queued. Infinite animations have no boundary and are
/// never pumped; the step count is capped so an animation a script restarts cannot spin the drain.
const MAX_ANIM_PUMPS: u32 = 64;

thread_local! {
    static SETTLING: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Held by the host while it SETTLES a page (waits for it past its load). Only then do CSS
/// animations go live at a task boundary and the idle pump moves the virtual clock forward to their
/// `animationstart`/`animationend`. Load itself observes time zero, as Chrome does before the first
/// frame: without this a 100s animation was at its end state before the page's `load` listener ran.
pub struct SettlePump(());
impl SettlePump {
    pub fn begin() -> Self {
        SETTLING.with(|s| s.set(s.get() + 1));
        SettlePump(())
    }
}
/// Is a host currently settling a page (a [`SettlePump`] is held)?
pub(crate) fn settling() -> bool {
    SETTLING.with(|s| s.get()) > 0
}
impl Drop for SettlePump {
    fn drop(&mut self) {
        SETTLING.with(|s| s.set(s.get() - 1));
    }
}

/// Run one animation pump if one is due. `Some(true)` = it ran (loop again), `None` = preempted.
fn pump_animation(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    pumps: &mut u32,
) -> Result<Option<bool>, String> {
    if !settling() || *pumps >= MAX_ANIM_PUMPS || std::env::var_os("MANUK_NO_ANIM_PUMP").is_some() {
        return Ok(Some(false));
    }
    let step =
        if manuk_css::animation::saw_animation_pending() || manuk_css::animation::needs_sample() {
            0.0
        } else if let Some(ms) = manuk_css::animation::next_event_in_ms() {
            ms.max(0.0) + 1.0
        } else {
            return Ok(Some(false));
        };
    *pumps += 1;
    let js = format!(
        "(function(){{ __now += {step}; try {{ var te = document.__manukTransitionTick(__now); \
           if (te) {{ te = JSON.parse(te); for (var k = 0; k < te.length; k++) {{ \
             try {{ var o = {{type: te[k][1], elapsedTime: te[k][3], pseudoElement: '', bubbles: true, cancelable: false}}; if (String(te[k][1]).indexOf('animation') === 0) {{ o.animationName = te[k][2]; }} else {{ o.propertyName = te[k][2]; }} __dispatchEvent(te[k][0], o); }} catch (e2) {{ __reportError(e2); }} }} }} \
         }} catch (e1) {{}} return true; }})()"
    );
    let Some(_) = preempt_aware(eval(rt, global, &js, "event_loop_anim_pump.js"))? else {
        return Ok(None);
    };
    Ok(Some(true))
}

/// **WHO IS SPINNING** — the summary printed when a drain hits its ceiling.
///
/// *"the page is not converging (a self-rescheduling timer, most likely)"* is a **status, not a
/// finding**, and it is the same shape this project has now paid for three ticks running: an anonymous
/// `TypeError` (t666/t675), a source called `inline.js` (t679), and this. `most likely` is the tell —
/// the engine holds the entire pending task list and was guessing about its contents.
///
/// So at the ceiling — once per give-up, never in the steady state — group the tasks still queued by
/// the SOURCE TEXT of their callback and report the top three with counts, plus how many are due at
/// the current virtual instant (a `setTimeout(fn, 0)` self-rescheduler is exactly `due == now`, which
/// is the signature the old message was guessing at). Callback text is truncated hard: this goes in a
/// log line, and a minified bundle's function body is a page of it.
///
/// Reading the REMAINING queue rather than counting as we go is deliberate — it costs nothing per task
/// (the hot path stays two comparisons and a splice) and the residue is what a spinner leaves behind.
const SPINNER_SUMMARY: &str = "(function(){ \
     try { \
       var byFn = Object.create(null), dueNow = 0, n = __tasks.length, soonest = Infinity; \
       for (var i = 0; i < __tasks.length && i < 4000; i++) { \
         var t = __tasks[i]; \
         if (t.w <= __now) { dueNow++; } \
         if (t.w - __now < soonest) { soonest = t.w - __now; } \
         var k = String(t.u || t.f).replace(/\\s+/g, ' ').slice(0, 90); \
         byFn[k] = (byFn[k] || 0) + 1; \
       } \
       var keys = Object.keys(byFn); \
       keys.sort(function(a, b){ return byFn[b] - byFn[a]; }); \
       var top = []; \
       for (var j = 0; j < keys.length && j < 3; j++) { top.push(byFn[keys[j]] + 'x ' + keys[j]); } \
       return 'queued=' + n + ' due_now=' + dueNow + ' next_in_ms=' \
              + (soonest === Infinity ? '-' : soonest) + ' vclock_ms=' + __now \
              + ' distinct=' + keys.length \
              + ' | ' + top.join(' | '); \
     } catch (e) { return 'spinner summary failed: ' + e; } })()";

/// Drain the microtask queue completely (microtasks may enqueue more microtasks).
const DRAIN_MICRO: &str = "(function(){ \
     while (__micro.length) { var m = __micro.shift(); \
       try { m(); } catch (e) { __reportError(e); } } })()";

/// Shift the next pending network request as `"id\x01kind\x01method\x01url"`, or null.
const NEXT_PENDING: &str =
    "(function(){ return __pendingFetches.length ? __pendingFetches.shift() : null; })()";

/// W7.P1.a: `eval` plus a `phase el:<file> <ms>` line under `MANUK_PHASE_TIMING` (per-prelude attribution).
fn eval_timed(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> Result<mozjs::jsapi::Value, String> {
    let t = std::time::Instant::now();
    let r = eval(rt, global, src, file);
    crate::phase_log(&format!("el:{file}"), t);
    r
}

/// Install the event-loop host surface onto `global` (the queues + schedulers). Call
/// once, inside the global's realm.
pub fn install(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> Result<(), String> {
    // N9: route SpiderMonkey's native promise jobs into this loop. Installed once per
    // process; `SetJobQueue` has no ordering constraint (unlike `UseInternalJobQueues`,
    // which must precede `InitSelfHostedCode` and therefore cannot be used with mozjs's
    // `Runtime::new` — see the N7 research note).
    let raw_cx = unsafe { rt.cx().raw_cx() };
    unsafe { crate::job_queue::install_once(raw_cx) }?;
    crate::job_queue::reset_global_cache();
    // BEFORE the prelude — the prelude's own `createTreeWalker` fallback calls `__defDoc`.
    eval_timed(rt, global, DOC_PROTO_JS, "doc_proto.js")?;
    if crate::determinism::enabled() {
        crate::determinism::reset();
        eval_timed(
            rt,
            global,
            &crate::determinism::prelude_js(),
            "determinism.js",
        )?;
    } else {
        eval_timed(
            rt,
            global,
            crate::determinism::skew_prelude_js(),
            "clock_skew.js",
        )?;
    }
    eval_timed(rt, global, PRELUDE, "event_loop_prelude.js")?;

    // **AFTER the prelude, never before.** The prelude's inert-interface list creates a stub `Range`, so
    // installing the real one first would have it immediately overwritten by a do-nothing constructor —
    // and `typeof Range === 'function'` would still be true, which is exactly why nobody noticed the stub
    // for sixty ticks. This is the same ordering bug that once let a stub `AbortSignal` shadow the real
    // one; the lesson is cheap to re-learn and expensive to miss: **a stub satisfies every check that only
    // asks whether a name exists.**
    eval_timed(rt, global, crate::range_js::RANGE_JS, "range.js")?;

    // Also after the prelude — it REPLACES the plain-object `createTreeWalker` shim installed there. If
    // it ran first the shim's `typeof document.createTreeWalker !== 'function'` guard would see a real
    // function, decline to install, and leave the real one in place — which happens to be right, and is
    // right by accident. Ordering that works by luck is ordering that breaks on the next edit.
    eval_timed(
        rt,
        global,
        crate::traversal_js::TRAVERSAL_JS,
        "traversal.js",
    )?;

    // Live collections, LAST — it WRAPS `children` / `getElementsByTagName` and friends, so everything it
    // wraps must already exist. It works at all only because tick 64 gave the DOM real prototypes: before
    // that, `children` was an own-property of every element and patching the prototype did nothing,
    // silently.
    eval_timed(
        rt,
        global,
        crate::collections_js::COLLECTIONS_JS,
        "collections.js",
    )?;

    // `Attr` / `NamedNodeMap`. It wraps the element prototype too.
    eval_timed(rt, global, crate::attrs_js::ATTRS_JS, "attrs.js")?;

    // **HTML attribute reflection** — ~38,000 WPT subtests, and how ordinary page code touches the DOM.
    // After `attrs.js`, because it is built on `setAttribute`/`getAttribute`/`hasAttribute`; before
    // `mutation.js`, so that a reflected write (`input.disabled = true`) goes through the wrapped
    // `setAttribute` and is therefore OBSERVED. Install it after the observer and every reflected
    // mutation becomes invisible to MutationObserver — silently.
    {
        let table = format!(
            "globalThis.__REFLECT_TABLE = {};",
            serde_json::to_string(crate::reflect_table::REFLECT_TABLE)
                .unwrap_or_else(|_| "\"\"".to_string())
        );
        eval_timed(rt, global, &table, "reflect_table.js")?;
        eval_timed(rt, global, crate::reflect_js::REFLECT_JS, "reflect.js")?;
    }

    // `Animatable` (`animate` / `getAnimations`) onto **`Element.prototype`**, where the spec puts it.
    // The prelude installs the shim before the prototype chain exists, so it lands on whatever link a
    // probe element happens to have then — below `Element`, which makes `'animate' in Element.prototype`
    // read FALSE for an API that works, and makes it genuinely ABSENT on SVG. This must run after the
    // chain is built; here is the first point at which every link is real.
    eval_timed(
        rt,
        global,
        crate::animatable_js::ANIMATABLE_JS,
        "animatable.js",
    )?;

    // `MutationObserver` LAST of all: it wraps the mutating methods, and it must wrap the FINAL versions
    // of them — including the ones the collections and attrs layers have already replaced. Install it
    // earlier and it observes a method that is later swapped out from under it, so a page's mutations
    // stop being reported and nothing says so.
    eval_timed(rt, global, crate::mutation_js::MUTATION_JS, "mutation.js")?;
    // AFTER reflection: `contentDocument` must not collide with a reflected accessor, and reflect.js
    // skips any IDL name already `in proto`.
    eval_timed(rt, global, crate::iframe_js::IFRAME_JS, "iframe.js")?;
    // AFTER iframe.js: both define on `Document.prototype`, and this one asks `!('URL' in DP)`,
    // so it must run once the prototype chain is fully built.
    eval_timed(
        rt,
        global,
        crate::document_url_js::DOCUMENT_URL_JS,
        "document_url.js",
    )?;
    // **MSE.** After the prelude (it needs `setTimeout` and `DOMException`, and it must land AFTER
    // the inert-name sweep rather than be overwritten by it) and after `dom_bindings`' `install`,
    // which is where `URL` comes from — `URL.createObjectURL` is the whole attachment channel, so
    // installing this before `URL` exists would silently drop it and leave `video.src` unable to
    // ever name a MediaSource.
    eval_timed(rt, global, crate::mse_js::MSE_JS, "mse.js")?;
    // **XPath (tick 644).** After `dom_bindings`' install — it needs `document` and `DOMException`.
    // htmx builds its `hx-on:` expression at module TOP LEVEL, so an absent `XPathEvaluator` is a
    // ReferenceError that kills the whole library before it ever defines `window.htmx`.
    // A real subset that THROWS on anything outside it; see `xpath_js` for why a stub would be
    // worse than the ReferenceError it replaces.
    eval_timed(rt, global, crate::xpath_js::XPATH_JS, "xpath.js")?;
    eval_timed(
        rt,
        global,
        crate::inline_handlers_js::INLINE_HANDLERS_JS,
        "inline_handlers.js",
    )?;
    // **Wire the statically-parsed inline handlers NOW, before any inline `<script>` runs.**
    //
    // `<button onclick=...>` must be live the instant the element exists, not only at DOMContentLoaded:
    // a script lower in the same document routinely dispatches to a button parsed above it. The DOM is
    // fully parsed by the time bindings install, so a single pass here catches every static handler;
    // the DCL and load passes then pick up anything a script adds later. Idempotent (per-node mark).
    eval_timed(
        rt,
        global,
        "globalThis.__wireInlineHandlers && __wireInlineHandlers()",
        "wire_inline.js",
    )
    .map(|_| ())
}

/// A **microtask checkpoint**: drain the host `queueMicrotask` queue *and* SpiderMonkey's
/// native promise-job queue. Both must run, and both must run to quiescence — a job may
/// enqueue another job.
/// `DRAIN_MICRO`, except under `MANUK_TASK_TRACE`, where each microtask runs in its own eval after its
/// source text is recorded as the watchdog's stage — so a microtask that never returns is named.
fn drain_micro(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> Result<(), String> {
    if std::env::var("MANUK_TASK_TRACE").is_err() && !owner_on() {
        return eval(rt, global, DRAIN_MICRO, "event_loop_micro.js").map(|_| ());
    }
    const PEEK: &str = "(function(){ return __micro.length ? String(__micro[0]).replace(/\\s+/g, ' ').slice(0, 300) : null; })()";
    const ONE: &str =
        "(function(){ var m = __micro.shift(); try { m(); } catch (e) { __reportError(e); } })()";
    while let Some(name) = eval_string(rt, global, PEEK, "event_loop_micro_peek.js")? {
        trace_stage(&format!("microtask {name}"));
        let sampling = sample_open(rt);
        let t0 = std::time::Instant::now();
        let r = eval(rt, global, ONE, "event_loop_micro_one.js");
        if owner_on() {
            trace_owner("micro", &name, t0);
        }
        sample_close(sampling, "micro", &name);
        r?;
    }
    Ok(())
}

fn microtask_checkpoint(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> Result<(), String> {
    drain_micro(rt, global)?;
    let raw_cx = unsafe { rt.cx().raw_cx() };
    trace_stage("job_queue::drain");
    unsafe { crate::job_queue::drain(raw_cx) };
    trace_stage("after job_queue::drain");
    // `run_jobs` swallows a terminated promise job like a throw, so a cut there is invisible to the
    // `Result` this function returns. Report it, so `preempt_aware` stops the drain here instead of
    // draining `queueMicrotask` past an expired budget (USABLE.1.a.b).
    if crate::watchdog::fired() {
        return Err("a promise job was preempted by the script deadline".to_string());
    }
    // A native reaction may have called `queueMicrotask`; drain again so the checkpoint is
    // a fixed point rather than one pass.
    drain_micro(rt, global)?;
    // ── **"NOTIFY ABOUT REJECTED PROMISES"** (HTML §8.1.7.5) — at the END of the checkpoint, and
    // that timing IS the algorithm. `(async () => …)().catch(h)` rejects before `.catch` attaches,
    // so an engine reporting at the instant of rejection reports failures the page has handled:
    // Chrome n=1, ours n=3 on the fixture in `g_a_handled_rejection_is_not_reported`. See
    // `dom_bindings::notify_about_rejected_promises`.
    //
    // ⚠ AFTER the second drain, not between the two: a microtask run by that drain is exactly where
    // a deferred `.catch` gets attached, and draining the list first would report it anyway.
    unsafe { crate::dom_bindings::notify_about_rejected_promises(raw_cx) };
    Ok(())
}

/// **A drain step that failed, classified.** `Ok(Some(v))` ran; `Ok(None)` means *the watchdog
/// terminated the script* — we cut it off deliberately, so the page is not broken and the drain
/// stops the same way a task-ceiling hit does; `Err(e)` is a genuine page error and still propagates.
///
/// This distinction is the whole reason preemption is safe to ship: a terminated script and a page
/// that threw arrive here byte-identically, and treating the first as the second would turn every
/// slow page into a *failed* page — a capability regression bought with a performance fix, which the
/// ratchet refuses.
fn preempt_aware<T>(r: Result<T, String>) -> Result<Option<T>, String> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(_) if crate::watchdog::fired() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Run the event loop to quiescence with **no network** (pending `fetch`/XHR requests,
/// if any, resolve with status 0). See [`run_with_fetcher`] for the I/O-enabled loop.
pub fn run(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> Result<u32, String> {
    run_with_fetcher(rt, global, |_method, _url| (0, String::new()))
}

/// Run the event loop to quiescence **without touching the network**: microtasks + timers run,
/// but pending `fetch`/XHR requests are left queued in `__pendingFetches` for the *host* to
/// perform (via [`drain_pending`] + [`deliver`]). This is the interactive path — a page's
/// `fetch` must reach real `manuk-net` I/O on the shell thread, not resolve to status 0 inline.
/// Returns the number of macrotasks run.
/// Tasks between looks at `__pendingFetches` (see the yield in [`run_deferred`]).
const YIELD_FOR_FETCH_EVERY: u32 = 1000;
/// FL.H1.3.c: the interval for later yields of a load whose host has not reached its fetch pump.
const YIELD_FOR_FETCH_AGAIN_EVERY: u32 = 250;

fn has_pending_fetch(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> bool {
    eval_string(
        rt,
        global,
        "(function(){ return __pendingFetches.length ? '1' : null; })()",
        "event_loop_pf.js",
    )
    .ok()
    .flatten()
    .is_some()
}

/// USABLE.1.d.a.c: **a zero-delay chain must not freeze the virtual clock for everyone else.**
/// Tasks run in `(due, seq)` order and time only jumps when the next task is LATER than now, so a
/// poller that re-posts itself at the current instant (React scheduler's MessageChannel, a `setTimeout(0)`
/// loop) keeps `__now` where it is for as long as it runs, and every delayed timer queued behind it
/// (bestbuy's header menu and utility nav mount from such timers) starves for the whole page. A real
/// browser's wall clock moves while that chain runs. When a drain gives up on a spinner, move the
/// virtual clock to the soonest delayed task the budget allows: the next drain then runs the delayed
/// work ahead of the poller's later re-posts. Deterministic (no wall time is read).
const SPIN_CLOCK_JUMP: &str = "(function(){ \
     var soon = Infinity; \
     for (var i = 0; i < __tasks.length; i++) { \
       var w = __tasks[i].w; \
       if (w > __now && w <= __timeBudget && w < soon) { soon = w; } \
     } \
     if (soon === Infinity) { return false; } \
     __now = soon; return true; })()";

fn jump_clock_past_spinner(rt: &mut Runtime, global: mozjs::rust::HandleObject) {
    if std::env::var_os("MANUK_SPIN_CLOCK_OFF").is_some() {
        return;
    }
    let _ = eval(rt, global, SPIN_CLOCK_JUMP, "event_loop_spin_clock.js");
}

pub fn run_deferred(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> Result<u32, String> {
    let mut count = 0u32;
    let started = std::time::Instant::now();
    let budget = max_drain_ms();
    // The same budget, armed against the SCRIPT. Every check below is on a task boundary and so
    // cannot touch a task that never returns — see `crate::watchdog`.
    let _deadline = crate::watchdog::ScriptDeadline::arm(unsafe { rt.cx().raw_cx() }, budget);
    // Snapshot the forced-reflow accounting so the number reported below is THIS drain's delta.
    // See `dom_bindings::REFLOW_COST` — the drain's budget is exact between tasks and blown by a
    // single task, and this is what says whether that task was laying out or doing something else.
    // ⚠ A snapshot, not a reset: drains NEST, and a reset makes an inner drain erase the outer
    // drain's accounting.
    let reflow_at_start = crate::dom_bindings::reflow_cost();
    // See [`MAX_TASKS_AFTER_GIVING_UP`]: a page that has already hit a ceiling this navigation does
    // not get a fresh full grace in the next phase. Read ONCE, at the top, so a give-up recorded by
    // this same drain cannot shorten it retroactively.
    let ceiling = drain_ceiling(page_stopped_converging());
    let mut preempted = false;
    let mut anim_pumps = 0u32;
    'drain: loop {
        let Some(()) = preempt_aware(microtask_checkpoint(rt, global))? else {
            preempted = true;
            break 'drain;
        };
        trace_peek(rt, global);
        let Some(ran) = preempt_aware(run_next_task(rt, global, started))? else {
            preempted = true;
            break 'drain;
        };
        if task_ran(&ran) {
            count += 1;
            // **A runaway task chain must not hang the browser (Bar 0).**
            //
            // This loop drains to quiescence, which is correct — right up until a page schedules work
            // that reschedules itself. `setInterval(fn, 0)` is the obvious one, and it is on carousels,
            // clocks and pollers all over the web; a self-reposting `requestAnimationFrame` is another.
            // Without a ceiling, "drain to quiescence" means "never return", and the tab is gone with no
            // recourse — which is precisely the failure Bar 0 exists to forbid.
            //
            // The ceiling is deliberately generous: a real page's load-time task chain is tens of
            // tasks, not tens of thousands. Crossing it means the page is not converging, and the right
            // answer is to render what we have rather than to keep spinning forever.
            // **A poller waiting on the network must yield to the network (USABLE.0.a).** A page
            // that polls with a zero-delay timer for something the HOST has not fetched yet (a
            // player script, an API response) spins here for the whole ceiling, because the fetch is
            // queued in `__pendingFetches` and only the host can perform it — and then the give-up
            // flag stops the next round, so the page is painted blank. When a fetch is queued and we
            // have run a sizeable batch of tasks, return to the host WITHOUT recording a give-up;
            // the host performs the fetch and drains again. Bounded: the host's round/load budget.
            // FL.H1.3.c: after the first yield, a host that has not reached its fetch pump yet gets the
            // later script phases' drains back sooner (bounded cost), but is never given up on.
            let unpumped = !HOST_TAKES_FETCHES.with(|c| c.get())
                && std::env::var_os("MANUK_UNPUMPED_YIELD_COUNTS").is_none();
            let yield_every = if unpumped && YIELDS_UNSERVED.with(|c| c.get()) > 0 {
                YIELD_FOR_FETCH_AGAIN_EVERY
            } else {
                YIELD_FOR_FETCH_EVERY
            };
            if count % yield_every == 0
                && std::env::var_os("MANUK_POLL_YIELD_OFF").is_none()
                && count < ceiling
                && has_pending_fetch(rt, global)
            {
                // USABLE.1.d.a: a yield is only worth its 1000 tasks if the host then TAKES the queued
                // fetch. bestbuy (h52) re-entered JS from settle 16 times (stylesheet link events,
                // budget evals) before the pump took its fetch, and a React-scheduler chain that never
                // ends ran each entry to exactly 1000 tasks (~2.8 s): settle took 41 s of an 8 s
                // budget. The second yield in a row the host did not serve is a give-up like any other.
                let unserved = YIELDS_UNSERVED.with(|c| c.replace(c.get() + 1));
                if unserved >= 1
                    && !unpumped
                    && std::env::var_os("MANUK_YIELD_UNSERVED_OFF").is_none()
                {
                    tracing::warn!(
                        count,
                        unserved,
                        elapsed_ms = started.elapsed().as_millis() as u64,
                        "event loop yielded for a fetch the host never took — the page is not \
                         converging. Painting what we have."
                    );
                    note_drain_stopped_short();
                    jump_clock_past_spinner(rt, global);
                    break;
                }
                tracing::debug!(count, "event loop yields to the host: fetches are queued");
                break;
            }
            if count >= ceiling {
                let (reflow_n, reflow_us) = {
                    let (n, us) = crate::dom_bindings::reflow_cost();
                    (n - reflow_at_start.0, us - reflow_at_start.1)
                };
                tracing::warn!(
                    count,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    reflow_n,
                    reflow_ms = reflow_us / 1000,
                    spinning = %spinner_summary(rt, global),
                    "event loop hit its task ceiling — the page is not converging. Painting what we \
                     have. The alternative is a frozen tab."
                );
                note_drain_stopped_short();
                jump_clock_past_spinner(rt, global);
                break;
            }
            // **The same policy, measured in the unit the user actually feels.** Checked only on the
            // task boundary, so a single long-running task is not interrupted mid-flight — this bounds
            // a runaway *chain*, which is what the ceiling above was always for, and never preempts JS.
            if budget > 0 && started.elapsed().as_millis() > budget {
                // ⚠ `reflow_ms` is the half of `elapsed_ms` the preemption watchdog CANNOT reach:
                // an interrupt callback is polled at interpreter back-edges, and there are none
                // while the thread is inside layout. A large `reflow_ms` against a small `count`
                // is the signature of one task laying out repeatedly; a small one says the time is
                // somewhere this counter does not yet see, which is equally worth knowing.
                let (reflow_n, reflow_us) = {
                    let (n, us) = crate::dom_bindings::reflow_cost();
                    (n - reflow_at_start.0, us - reflow_at_start.1)
                };
                tracing::warn!(
                    count,
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    budget_ms = budget as u64,
                    reflow_n,
                    reflow_ms = reflow_us / 1000,
                    "event loop hit its TIME budget — the page is not converging fast enough to be \
                     worth more of the user's clock. Painting what we have."
                );
                note_drain_stopped_short();
                break;
            }
            continue;
        }
        match pump_animation(rt, global, &mut anim_pumps)? {
            Some(true) => continue,
            Some(false) => {}
            None => {
                preempted = true;
                break 'drain;
            }
        }
        break;
    }
    if preempted {
        tracing::warn!(
            count,
            elapsed_ms = started.elapsed().as_millis() as u64,
            budget_ms = budget as u64,
            "event loop PREEMPTED a task that was over budget and not returning — painting what we \
             have. The alternative is a frozen tab that no task-boundary check can reach."
        );
        note_drain_stopped_short();
    } else {
        // A cut inside this last checkpoint is still a cut, not a page error.
        preempt_aware(microtask_checkpoint(rt, global))?;
    }
    // The per-drain distribution, which is how the budget above was chosen rather than guessed. A
    // converging page's drain is tens of tasks and single-digit milliseconds; anything that shows up
    // here in seconds is the interesting case.
    tracing::debug!(
        count,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "drain complete"
    );
    Ok(count)
}

/// Parse a flattened `"name\x02value\x02name\x02value"` header string into pairs. An odd trailing
/// element (a name with no value) is dropped rather than paired with garbage.
fn parse_headers(s: &str) -> Vec<(String, String)> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split('\u{2}')
        .collect::<Vec<_>>()
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| (c[0].to_string(), c[1].to_string()))
        .collect()
}

/// Drain the page's queued `fetch`/XHR requests, returning `(id, url, method, headers, body)` for
/// each so the host can perform them over the real network. Kind (`fetch` vs XHR) is intentionally
/// dropped — [`deliver`] settles by id regardless.
pub fn drain_pending(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
) -> Result<Vec<(u32, String, String, Vec<(String, String)>, String)>, String> {
    let mut out = Vec::new();
    while let Some(req) = eval_string(rt, global, NEXT_PENDING, "event_loop_drain.js")? {
        // "id\x01kind\x01method\x01url\x01headers\x01body" — body is the greedy tail (parts[5]).
        let parts: Vec<&str> = req.splitn(6, '\u{1}').collect();
        if parts.len() < 4 {
            continue;
        }
        let id: u32 = match parts[0].parse() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let method = parts[2].to_string();
        let url = parts[3].to_string();
        let headers = parse_headers(parts.get(4).copied().unwrap_or(""));
        let body = parts.get(5).map(|s| s.to_string()).unwrap_or_default();
        out.push((id, url, method, headers, body));
    }
    HOST_TAKES_FETCHES.with(|c| c.set(true));
    if !out.is_empty() {
        YIELDS_UNSERVED.with(|c| c.set(0));
    }
    Ok(out)
}

/// Settle a page request by `id` with an HTTP `status` + response `body` (`status == 0` =
/// network failure). Routes to the fetch Promise or XHR callbacks (kind-agnostic). The caller
/// runs [`run_deferred`] afterward to process the reactions.
pub fn deliver(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    id: u32,
    status: u16,
    body: &str,
    headers: &[(String, String)],
) -> Result<(), String> {
    deliver_bytes(rt, global, id, status, body, None, headers)
}

/// Evaluate a host→page delivery (`__deliver*`) under the script deadline. These evals run the
/// page's `then`-handlers synchronously, so one that never returns would otherwise be unbounded:
/// `run_deferred` arms the watchdog but a delivery happens OUTSIDE it. Nested arms are no-ops, so
/// a delivery inside a drain keeps the drain's clock.
fn eval_deliver(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    script: &str,
    name: &str,
) -> Result<(), String> {
    let _deadline =
        crate::watchdog::ScriptDeadline::arm(unsafe { rt.cx().raw_cx() }, max_drain_ms());
    eval(rt, global, script, name).map(|_| ())
}

/// As [`deliver`], but also carrying the response's **raw bytes**.
///
/// `raw` is the body as a binary string — one code unit per byte — and it is what
/// `arrayBuffer()`/`bytes()`/`response.body` and an `arraybuffer` XHR read. `body` stays the host's
/// charset-decoded text for `text()`/`json()`.
///
/// Both, because a `Response` has two genuine readings and neither derives from the other without
/// loss. Encoding the text back to UTF-8 (what happened before tick 228) inflates every byte above
/// `0x7F` into two, so a 260-byte media segment arrived as 407 and no demuxer could parse it;
/// decoding the bytes as UTF-8 in JS would instead discard the charset sniffing that makes a
/// legacy-encoded page readable.
pub fn deliver_bytes(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    id: u32,
    status: u16,
    body: &str,
    raw: Option<&[u8]>,
    headers: &[(String, String)],
) -> Result<(), String> {
    // `js_bytes_literal` — the SAME one-char-per-byte convention the streaming chunk path and the
    // binary-upload path already use. Reused rather than re-derived: the streaming path was always
    // byte-safe, and this buffered one being the odd path out is precisely how the corruption
    // survived unnoticed.
    // Diagnostic (R0.4…b.b.a.a.a): MANUK_DELIVER_STUB=<needle> replaces the delivery of any body containing
    // <needle> with a settle of an empty 200 body, to tell whether the page's handler for it is what stalls.
    let stub = std::env::var("MANUK_DELIVER_STUB")
        .ok()
        .filter(|n| !n.is_empty() && body.contains(n.as_str()));
    let (body, raw) = if stub.is_some() {
        ("", None)
    } else {
        (body, raw)
    };
    let raw_lit = raw.map(js_bytes_literal);
    let script = format!(
        "__deliver({}, {}, {}, {}, {})",
        id,
        status,
        js_string_literal(body),
        js_headers_literal(headers),
        raw_lit.as_deref().unwrap_or("undefined")
    );
    eval_deliver(rt, global, &script, "event_loop_deliver.js")
}

/// Drain what the page's WebSockets asked for since the last call, each paired with its socket id.
pub fn drain_ws_ops(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
) -> Result<Vec<(u32, crate::WsOp)>, String> {
    let mut out = Vec::new();
    loop {
        let Some(rec) = eval_string(
            rt,
            global,
            "(function(){ return __wsOps.length ? __wsOps.shift() : null; })()",
            "ws_ops.js",
        )?
        else {
            break;
        };
        let parts: Vec<&str> = rec.splitn(4, '\u{1}').collect();
        if parts.len() < 3 {
            continue;
        }
        let Ok(id) = parts[0].parse::<u32>() else {
            continue;
        };
        let op = match parts[1] {
            "c" => crate::WsOp::Connect {
                url: parts[2].to_string(),
                protocols: parts
                    .get(3)
                    .map(|p| {
                        p.split(',')
                            .map(str::trim)
                            .filter(|p| !p.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            // Payload is one char per byte (see the `send` shim), so the low byte of each code
            // unit is the byte. Not `as_bytes()`: that would UTF-8-encode 0x80..0xFF into two
            // bytes each and corrupt every binary frame.
            k @ ("s" | "b") => crate::WsOp::Send {
                data: parts[2].chars().map(|c| (c as u32 & 0xff) as u8).collect(),
                binary: k == "b",
            },
            "x" => crate::WsOp::Close {
                code: parts[2].parse::<u16>().ok(),
                reason: parts.get(3).unwrap_or(&"").to_string(),
            },
            _ => continue,
        };
        out.push((id, op));
    }
    Ok(out)
}

/// Deliver one [`WsEvent`] to socket `id`.
pub fn deliver_ws_event(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    id: u32,
    event: &crate::WsEvent,
) -> Result<(), String> {
    let script = match event {
        crate::WsEvent::Open {
            protocol,
            extensions,
        } => format!(
            "__wsOpen({}, {}, {})",
            id,
            js_string_literal(protocol),
            js_string_literal(extensions)
        ),
        crate::WsEvent::Message { data, binary } => format!(
            "__wsMessage({}, {}, {})",
            id,
            if *binary {
                js_bytes_literal(data)
            } else {
                js_string_literal(&String::from_utf8_lossy(data))
            },
            binary
        ),
        crate::WsEvent::Sent { bytes } => format!("__wsSent({}, {})", id, bytes),
        crate::WsEvent::Error { message } => {
            format!("__wsError({}, {})", id, js_string_literal(message))
        }
        crate::WsEvent::Close {
            code,
            reason,
            clean,
        } => format!(
            "__wsClose({}, {}, {}, {})",
            id,
            code,
            js_string_literal(reason),
            clean
        ),
    };
    eval(rt, global, &script, "ws_event.js").map(|_| ())
}

/// Settle request `id` at its RESPONSE HEADERS, with a body that is still arriving. This is where a
/// real `fetch()` promise resolves — not at the end of the body — so the page gets its `Response`,
/// takes a reader off `response.body`, and pumps while the rest is still on the wire.
///
/// `status == 0` rejects, exactly as [`deliver`] does. Follow with [`deliver_chunk`] per piece and
/// [`deliver_end`] once.
pub fn deliver_head(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    id: u32,
    status: u16,
    headers: &[(String, String)],
) -> Result<(), String> {
    let script = format!(
        "__deliverHead({}, {}, {})",
        id,
        status,
        js_headers_literal(headers)
    );
    eval_deliver(rt, global, &script, "event_loop_deliver_head.js")
}

/// Feed one body chunk to request `id`'s open response stream. Unknown ids are a no-op (the page may
/// have aborted, or already been torn down).
pub fn deliver_chunk(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    id: u32,
    bytes: &[u8],
) -> Result<(), String> {
    let script = format!("__deliverChunk({}, {})", id, js_bytes_literal(bytes));
    eval_deliver(rt, global, &script, "event_loop_deliver_chunk.js")
}

/// Close request `id`'s response stream — the page's pump loop sees `{done: true}`.
pub fn deliver_end(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    id: u32,
) -> Result<(), String> {
    let script = format!("__deliverEnd({})", id);
    eval_deliver(rt, global, &script, "event_loop_deliver_end.js")
}

/// Serialize raw body bytes as a JS string literal of **one char per byte** — the same convention the
/// binary-upload path uses. Every byte becomes an explicit `\u00NN` escape, so the result is pure
/// ASCII source and cannot be mangled by any encoding step between here and the engine; the page side
/// (`__bytesFromLatin1`) reads it back with `charCodeAt(i) & 0xff`.
///
/// **Deliberately NOT `String::from_utf8_lossy` + a string literal.** A chunk boundary can fall in the
/// middle of a multi-byte UTF-8 sequence — which is the normal case for a stream, not an edge one —
/// and lossy decoding would replace the split character with U+FFFD, silently corrupting the body.
/// Bytes stay bytes until the page's own `TextDecoder` reassembles them.
fn js_bytes_literal(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 6 + 2);
    s.push('"');
    for b in bytes {
        s.push_str(&format!("\\u{:04x}", b));
    }
    s.push('"');
    s
}

/// Serialize response headers as a JS array-of-pairs literal — `[["content-type","..."], …]` — for
/// embedding in a `__deliver` call so the page's `Response.headers`/`XHR.getResponseHeader` read the
/// server's real fields. Each name and value is escaped as a JS string literal.
fn js_headers_literal(headers: &[(String, String)]) -> String {
    let mut s = String::from("[");
    for (i, (k, v)) in headers.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push('[');
        s.push_str(&js_string_literal(k));
        s.push(',');
        s.push_str(&js_string_literal(v));
        s.push(']');
    }
    s.push(']');
    s
}

/// Run the event loop to quiescence, performing pending `fetch`/XHR I/O via `fetch`
/// (`fn(method, url) -> (status, body)` — production injects a `manuk-net`-backed
/// closure; tests inject a deterministic mock). Each turn: drain microtasks → perform
/// all pending network requests (delivering each result back into JS) → drain
/// microtasks → run one macrotask. Loops while any work remains. Returns the number
/// of macrotasks run.
pub fn run_with_fetcher<F>(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    fetch: F,
) -> Result<u32, String>
where
    F: Fn(&str, &str) -> (u16, String),
{
    let mut count = 0u32;
    // **This loop had NO bound of any kind — not a count, not a clock.**
    //
    // `run_deferred` has been capped since Bar 0 was written, and this one was left behind: `run()`
    // delegates straight to it and `dom_bindings` drives it, so the exact runaway the ceiling exists
    // to forbid — `setInterval(fn, 0)`, a self-reposting `requestAnimationFrame` — hangs forever
    // here. The `did_io` arm makes it worse rather than better: a page that re-fetches on every
    // delivery `continue`s past the task check indefinitely. One rule, two implementations, and only
    // one of them enforced it.
    let started = std::time::Instant::now();
    let budget = max_drain_ms();
    // See `run_deferred` and `crate::watchdog`: the same budget, armed against the SCRIPT so that a
    // single task which never returns is reachable at all.
    let _deadline = crate::watchdog::ScriptDeadline::arm(unsafe { rt.cx().raw_cx() }, budget);
    // Snapshot the forced-reflow accounting so the number reported below is THIS drain's delta.
    // See `dom_bindings::REFLOW_COST` — the drain's budget is exact between tasks and blown by a
    // single task, and this is what says whether that task was laying out or doing something else.
    // ⚠ A snapshot, not a reset: drains NEST, and a reset makes an inner drain erase the outer
    // drain's accounting.
    let reflow_at_start = crate::dom_bindings::reflow_cost();
    // See [`MAX_TASKS_AFTER_GIVING_UP`]: a page that has already hit a ceiling this navigation does
    // not get a fresh full grace in the next phase. Read ONCE, at the top, so a give-up recorded by
    // this same drain cannot shorten it retroactively.
    let ceiling = drain_ceiling(page_stopped_converging());
    let mut preempted = false;
    let mut anim_pumps = 0u32;
    'drain: loop {
        let Some(()) = preempt_aware(microtask_checkpoint(rt, global))? else {
            preempted = true;
            break 'drain;
        };

        // Perform all currently-pending network requests.
        let mut did_io = false;
        loop {
            let Some(next) =
                preempt_aware(eval_string(rt, global, NEXT_PENDING, "event_loop_net.js"))?
            else {
                preempted = true;
                break 'drain;
            };
            let Some(req) = next else { break };
            did_io = true;
            // "id\x01kind\x01method\x01url\x01headers\x01body" (this loop's mock fetcher ignores
            // headers/body; the live host path in `drain_pending` replays them onto the wire).
            let parts: Vec<&str> = req.splitn(6, '\u{1}').collect();
            if parts.len() < 4 {
                continue;
            }
            let (id, kind, method, url) = (parts[0], parts[1], parts[2], parts[3]);
            let (status, body) = fetch(method, url);
            let deliver = if kind == "x" {
                format!(
                    "__deliverXhr({}, {}, {})",
                    id,
                    status,
                    js_string_literal(&body)
                )
            } else {
                format!(
                    "__deliverFetch({}, {}, {})",
                    id,
                    status,
                    js_string_literal(&body)
                )
            };
            let Some(()) =
                preempt_aware(eval(rt, global, &deliver, "event_loop_deliver.js").map(|_| ()))?
            else {
                preempted = true;
                break 'drain;
            };
        }

        // delivery may queue micro/promise jobs
        let Some(()) = preempt_aware(microtask_checkpoint(rt, global))? else {
            preempted = true;
            break 'drain;
        };

        trace_peek(rt, global);
        let Some(ran) = preempt_aware(run_next_task(rt, global, started))? else {
            preempted = true;
            break 'drain;
        };
        let ran = task_ran(&ran);
        // Both bounds, checked on the task boundary and before either `continue` — including the
        // `did_io` one, because "a delivered result may have scheduled more work" is precisely how a
        // polling page loops here forever.
        if count >= ceiling {
            tracing::warn!(
                count,
                elapsed_ms = started.elapsed().as_millis() as u64,
                spinning = %spinner_summary(rt, global),
                "fetcher event loop hit its task ceiling — the page is not converging. Painting what \
                 we have. The alternative is a frozen tab."
            );
            note_drain_stopped_short();
            break;
        }
        if budget > 0 && started.elapsed().as_millis() > budget {
            tracing::warn!(
                count,
                elapsed_ms = started.elapsed().as_millis() as u64,
                budget_ms = budget as u64,
                "fetcher event loop hit its TIME budget — painting what we have."
            );
            note_drain_stopped_short();
            break;
        }
        if ran {
            count += 1;
            continue;
        }
        if did_io {
            continue; // a delivered result may have scheduled more work
        }
        match pump_animation(rt, global, &mut anim_pumps)? {
            Some(true) => continue,
            Some(false) => {}
            None => {
                preempted = true;
                break 'drain;
            }
        }
        break;
    }
    if preempted {
        tracing::warn!(
            count,
            elapsed_ms = started.elapsed().as_millis() as u64,
            budget_ms = budget as u64,
            "fetcher event loop PREEMPTED a task that was over budget and not returning — painting \
             what we have."
        );
        note_drain_stopped_short();
    } else {
        preempt_aware(microtask_checkpoint(rt, global))?; // final checkpoint; a cut is not a page error
    }
    tracing::debug!(
        count,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "fetcher drain complete"
    );
    Ok(count)
}

/// Escape a Rust string as a JS double-quoted string literal (for embedding a fetched
/// body into a `__deliver*` call).
fn js_string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

thread_local! {
    /// Compiled stencils of the document-independent preludes (PERF.1.4.a). A stencil is not tied
    /// to a realm, so [`precompile`] builds them while the document request is in flight and every
    /// per-document global only instantiates + runs them. Keyed by file name; the source is kept
    /// and compared so a changed string can never run a stale stencil.
    static STENCILS: std::cell::RefCell<Vec<(String, &'static str, mozjs::rust::Stencil)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn compile_stencil(
    rt: &mut Runtime,
    src: &'static str,
    file: &str,
) -> Option<mozjs::rust::Stencil> {
    use mozjs::rust::{transform_str_to_source_text, wrappers2, CompileOptionsWrapper};
    let fname = std::ffi::CString::new(file).ok()?;
    let opts = CompileOptionsWrapper::new(rt.cx_no_gc(), fname, 1);
    // W7.P1.a.a.a: full bytecode for every inner function in the stencil, on by default
    // (`MANUK_STENCIL_EAGER=0` restores lazy inner functions). Lazy ones are re-parsed and re-compiled
    // from source by every new realm, i.e. per navigation: 17.5 vs 14.0 ms per tiny-page navigate. The
    // memory cost is flat since W7.P1.a.a collects dropped realms (docs/sprint/w7/p1/ATTRIBUTION.md 4.5).
    if std::env::var_os("MANUK_STENCIL_EAGER").is_none_or(|v| v != "0") {
        unsafe {
            (*opts.ptr)._base.eagerDelazificationStrategy_ =
                mozjs::jsapi::DelazificationOption::ParseEverythingEagerly;
        }
    }
    let mut text = transform_str_to_source_text(src);
    let st = unsafe { wrappers2::CompileGlobalScriptToStencil(rt.cx(), opts.ptr, &mut text) };
    let st: mozjs::rust::Stencil = unsafe { std::mem::transmute(st) };
    if st.is_null() {
        // A syntax error leaves an exception pending; drop it so the plain `eval` path reports it.
        unsafe { mozjs::jsapi::JS_ClearPendingException(rt.cx().raw_cx()) };
        return None;
    }
    Some(st)
}

/// Compile every static prelude to a stencil on this thread (called from `prewarm`, with the
/// document request already out). Skipped under `MANUK_NO_STENCIL=1` (the A/B arm).
pub fn precompile(rt: &mut Runtime) {
    if std::env::var_os("MANUK_NO_STENCIL").is_some() {
        return;
    }
    // W4.E4.a.a.b: the stencils belong to the thread's runtime and outlive a navigation; compiling them
    // again on every prewarm cost ~9 ms per navigation and grew the cache by 14 entries each time.
    if STENCILS.with(|c| !c.borrow().is_empty()) {
        return;
    }
    let list: [(&'static str, &str); 15] = [
        (DOC_PROTO_JS, "doc_proto.js"),
        (crate::dom_bindings::WINDOW_PRELUDE, "window_prelude.js"),
        (PRELUDE, "event_loop_prelude.js"),
        (crate::range_js::RANGE_JS, "range.js"),
        (crate::traversal_js::TRAVERSAL_JS, "traversal.js"),
        (crate::collections_js::COLLECTIONS_JS, "collections.js"),
        (crate::attrs_js::ATTRS_JS, "attrs.js"),
        (crate::reflect_js::REFLECT_JS, "reflect.js"),
        (crate::animatable_js::ANIMATABLE_JS, "animatable.js"),
        (crate::mutation_js::MUTATION_JS, "mutation.js"),
        (crate::iframe_js::IFRAME_JS, "iframe.js"),
        (crate::document_url_js::DOCUMENT_URL_JS, "document_url.js"),
        (crate::mse_js::MSE_JS, "mse.js"),
        (crate::xpath_js::XPATH_JS, "xpath.js"),
        (
            crate::inline_handlers_js::INLINE_HANDLERS_JS,
            "inline_handlers.js",
        ),
    ];
    for (src, file) in list {
        if let Some(st) = compile_stencil(rt, src, file) {
            STENCILS.with(|c| c.borrow_mut().push((file.to_string(), src, st)));
        }
    }
}

/// Drop the cached stencils. Called first in the engine teardown, while the engine is still alive.
pub(crate) fn release_stencils() {
    let _ = STENCILS.try_with(|c| c.borrow_mut().clear());
}

/// W7.P1: run `src` from the stencil cache; `false` when it is not cached (the caller falls back to a plain eval).
pub(crate) fn eval_stenciled(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> bool {
    matches!(eval_cached(rt, global, src, file), Some(Ok(_)))
}

/// Run a cached stencil in `global`, if one exists for exactly this `src`.
fn eval_cached(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> Option<Result<mozjs::jsapi::Value, String>> {
    use mozjs::jsapi::{DelazificationOption, InstantiateOptions};
    use mozjs::jsval::UndefinedValue;
    use mozjs::realm::AutoRealm;
    use mozjs::rooted;
    use mozjs::rust::wrappers2;
    let st = STENCILS.with(|c| {
        c.borrow()
            .iter()
            .find(|(f, s, _)| f == file && *s == src)
            .map(|(_, _, st)| **st)
    })?;
    let mut realm = AutoRealm::new_from_handle(rt.cx(), global);
    let opts = InstantiateOptions {
        skipFilenameValidation: false,
        hideScriptFromDebugger: false,
        deferDebugMetadata: false,
        eagerDelazificationStrategy_: DelazificationOption::OnDemandOnly,
        eagerBaselineStrategy_: mozjs::jsapi::JS::EagerBaselineOption::None,
    };
    let script = unsafe {
        wrappers2::InstantiateGlobalStencil(&realm, &opts, st as *mut _, std::ptr::null_mut())
    };
    if script.is_null() {
        unsafe { mozjs::jsapi::JS_ClearPendingException(realm.raw_cx()) };
        return None;
    }
    rooted!(&in(realm) let script = script);
    rooted!(&in(realm) let mut rval = UndefinedValue());
    let ok = unsafe { wrappers2::JS_ExecuteScript(&mut realm, script.handle(), rval.handle_mut()) };
    Some(if ok {
        Ok(rval.get())
    } else {
        Err(format!("event-loop eval failed: {file}"))
    })
}

/// Evaluate `src` and return its (unrooted, immediately-consumed) value. Kept local
/// so callers never touch rooting.
/// USABLE.0.a.b.b.a.a.a: one `MANUK_NET_TRACE` line `js_eval <dur_us> <file>` per host-driven eval
/// (timer/task runner, microtask checkpoint, fetch delivery, ...), so the load window's JS time is
/// named instead of sitting in gaps between other events. Free when tracing is off.
/// `MANUK_NET_TRACE_NO_JS=1` drops these lines (the coverage check's mutation).
fn trace_js_span(kind: &str, file: &str, t: std::time::Instant) {
    if manuk_net::nettrace::enabled() && std::env::var_os("MANUK_NET_TRACE_NO_JS").is_none() {
        manuk_net::nettrace::emit(kind, &format!("{}\t{file}", t.elapsed().as_micros()));
    }
}

fn eval(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> Result<mozjs::jsapi::Value, String> {
    let t = std::time::Instant::now();
    let r = eval_untraced(rt, global, src, file);
    trace_js_span("js_eval", file, t);
    r
}

fn eval_untraced(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> Result<mozjs::jsapi::Value, String> {
    use mozjs::jsval::UndefinedValue;
    use mozjs::rooted;
    use mozjs::rust::{evaluate_script, CompileOptionsWrapper};
    if file == "event_loop_deliver.js" {
        trace_stage(&format!(
            "{file} {}",
            src.chars().take(160).collect::<String>()
        ));
    } else {
        trace_stage(file);
    }
    if let Some(r) = eval_cached(rt, global, src, file) {
        return r;
    }
    rooted!(&in(rt.cx()) let mut rval = UndefinedValue());
    let fname = std::ffi::CString::new(file).unwrap_or_default();
    let opts = CompileOptionsWrapper::new(rt.cx_no_gc(), fname, 1);
    evaluate_script(rt.cx(), global, src, rval.handle_mut(), opts)
        .map_err(|()| format!("event-loop eval failed: {file}"))?;
    Ok(rval.get())
}

/// Evaluate `src` and read its result as a Rust `String`, or `None` if the result is
/// null/undefined. The value stays rooted across the conversion.
/// Name the spinner, or say plainly that it could not be named. See [`SPINNER_SUMMARY`].
///
/// Never propagates a failure: this runs on a path that is already reporting a problem, and an
/// instrument that can turn a bounded give-up into a lost drain is worse than no instrument. It also
/// runs at most once per give-up, so its cost is not on the hot path — the drain loop itself stays two
/// comparisons and a splice.
fn spinner_summary(rt: &mut Runtime, global: mozjs::rust::HandleObject) -> String {
    match eval_string(rt, global, SPINNER_SUMMARY, "event_loop_spinner.js") {
        Ok(Some(s)) => s,
        Ok(None) => "(no summary)".to_string(),
        Err(e) => format!("(summary unavailable: {e})"),
    }
}

fn eval_string(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> Result<Option<String>, String> {
    let t = std::time::Instant::now();
    let r = eval_string_untraced(rt, global, src, file);
    trace_js_span("js_eval", file, t);
    r
}

fn eval_string_untraced(
    rt: &mut Runtime,
    global: mozjs::rust::HandleObject,
    src: &str,
    file: &str,
) -> Result<Option<String>, String> {
    use mozjs::conversions::{ConversionResult, FromJSValConvertible};
    use mozjs::jsval::UndefinedValue;
    use mozjs::rooted;
    use mozjs::rust::{evaluate_script, CompileOptionsWrapper};
    trace_stage(file);
    rooted!(&in(rt.cx()) let mut rval = UndefinedValue());
    let fname = std::ffi::CString::new(file).unwrap_or_default();
    let opts = CompileOptionsWrapper::new(rt.cx_no_gc(), fname, 1);
    evaluate_script(rt.cx(), global, src, rval.handle_mut(), opts)
        .map_err(|()| format!("event-loop eval failed: {file}"))?;
    if rval.get().is_null() || rval.get().is_undefined() {
        return Ok(None);
    }
    match String::from_jsval(rt.cx(), rval.handle(), ()) {
        Ok(ConversionResult::Success(s)) => Ok(Some(s)),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mozjs::jsapi::OnNewGlobalHookOption;
    use mozjs::rooted;
    use mozjs::rust::wrappers2::JS_NewGlobalObject;
    use mozjs::rust::{RealmOptions, SIMPLE_GLOBAL_CLASS};
    use std::ptr;

    // Run isolated (SpiderMonkey multi-Runtime teardown):
    //   cargo test -p manuk-js --features spidermonkey event_loop -- --ignored
    #[test]
    #[ignore = "SpiderMonkey multi-Runtime-per-process teardown; run in isolation"]
    fn microtasks_run_before_macrotasks() {
        let handle = crate::spidermonkey::engine_handle().expect("engine");
        let mut runtime = Runtime::new(handle);
        let options = RealmOptions::default();
        rooted!(&in(runtime.cx()) let global = unsafe {
            JS_NewGlobalObject(runtime.cx(), &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
        });
        let _ar = mozjs::jsapi::JSAutoRealm::new(unsafe { runtime.cx().raw_cx() }, global.get());

        install(&mut runtime, global.handle()).expect("install event loop");

        // A microtask (p), and a macrotask (T) that itself queues a nested microtask
        // (m). The loop must drain the microtask BEFORE the macrotask, then run the
        // macrotask, then drain its nested microtask → "pTm". A second macrotask (U)
        // confirms FIFO macrotask order → final "pTmU".
        let user = r#"
            globalThis.log = "";
            queueMicrotask(function(){ log += "p"; });
            setTimeout(function(){ log += "T"; queueMicrotask(function(){ log += "m"; }); });
            setTimeout(function(){ log += "U"; });
        "#;
        eval(&mut runtime, global.handle(), user, "user.js").expect("user script");

        let ran = run(&mut runtime, global.handle()).expect("run loop");
        assert_eq!(ran, 2, "two macrotasks ran");

        let ok =
            eval(&mut runtime, global.handle(), "log === 'pTmU'", "check.js").expect("read log");
        assert!(
            ok.is_boolean() && ok.to_boolean(),
            "expected ordering pTmU (microtask before macrotask, FIFO macrotasks)"
        );
    }

    #[test]
    #[ignore = "SpiderMonkey multi-Runtime-per-process teardown; run in isolation"]
    fn fetch_and_xhr_through_the_loop() {
        let handle = crate::spidermonkey::engine_handle().expect("engine");
        let mut runtime = Runtime::new(handle);
        let options = RealmOptions::default();
        rooted!(&in(runtime.cx()) let global = unsafe {
            JS_NewGlobalObject(runtime.cx(), &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
        });
        let _ar = mozjs::jsapi::JSAutoRealm::new(unsafe { runtime.cx().raw_cx() }, global.get());

        install(&mut runtime, global.handle()).expect("install event loop");

        // A fetch (real Promise) and an XHR (callback), both delivered by the loop's I/O.
        let user = r#"
            globalThis.fr = "";
            globalThis.xr = "";
            fetch("http://host/api").then(function(r){
                return r.text().then(function(t){ fr = r.status + ":" + t + ":" + r.ok; });
            });
            var x = new XMLHttpRequest();
            x.open("POST", "http://host/data");
            x.onload = function(){ xr = x.status + ":" + x.responseText; };
            x.send();
        "#;
        eval(&mut runtime, global.handle(), user, "user.js").expect("user script");

        // Deterministic mock fetcher keyed on the URL/method.
        let fetch = |method: &str, url: &str| -> (u16, String) {
            if url.ends_with("/api") {
                (200, "hello".to_string())
            } else if method == "POST" {
                (201, "world".to_string())
            } else {
                (404, String::new())
            }
        };
        run_with_fetcher(&mut runtime, global.handle(), fetch).expect("run loop");

        let ok = eval(
            &mut runtime,
            global.handle(),
            "fr === '200:hello:true' && xr === '201:world'",
            "check.js",
        )
        .expect("read results");
        assert!(
            ok.is_boolean() && ok.to_boolean(),
            "fetch thenable and XHR onload should receive the mocked responses via the loop"
        );
    }

    // Run isolated:
    //   cargo test -p manuk-js --features spidermonkey request_headers -- --ignored
    #[test]
    #[ignore = "SpiderMonkey multi-Runtime-per-process teardown; run in isolation"]
    fn fetch_and_xhr_carry_request_headers() {
        let handle = crate::spidermonkey::engine_handle().expect("engine");
        let mut runtime = Runtime::new(handle);
        let options = RealmOptions::default();
        rooted!(&in(runtime.cx()) let global = unsafe {
            JS_NewGlobalObject(runtime.cx(), &SIMPLE_GLOBAL_CLASS, ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
        });
        let _ar = mozjs::jsapi::JSAutoRealm::new(unsafe { runtime.cx().raw_cx() }, global.get());
        install(&mut runtime, global.handle()).expect("install event loop");

        // A POST fetch with an object of headers, and a GET XHR built via setRequestHeader — the two
        // request shapes that dropped `Authorization` (fetch) and custom headers (XHR) before.
        let user = r#"
            fetch("http://h/api", {method:"POST", headers:{Authorization:"Bearer T", "X-A":"1"}, body:"payload"});
            var x = new XMLHttpRequest();
            x.open("GET", "http://h/data");
            x.setRequestHeader("X-Custom", "zed");
            x.send();
        "#;
        eval(&mut runtime, global.handle(), user, "user.js").expect("user script");

        let reqs = drain_pending(&mut runtime, global.handle()).expect("drain");
        // reqs: (id, url, method, headers, body)
        let post = reqs
            .iter()
            .find(|r| r.2 == "POST")
            .expect("the POST fetch was queued");
        assert!(
            post.3
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "Bearer T"),
            "fetch's Authorization header must reach the host, got {:?}",
            post.3
        );
        assert!(
            post.3.iter().any(|(k, v)| k == "X-A" && v == "1"),
            "fetch's custom header must reach the host, got {:?}",
            post.3
        );
        assert_eq!(post.4, "payload", "the POST body must still travel");

        let get = reqs
            .iter()
            .find(|r| r.2 == "GET")
            .expect("the GET xhr was queued");
        assert!(
            get.3.iter().any(|(k, v)| k == "X-Custom" && v == "zed"),
            "XHR setRequestHeader must reach the host, got {:?}",
            get.3
        );
    }
}
