//! The thread's one SpiderMonkey `Runtime` accessor and prewarm — the mozjs-touching half of what used to
//! live in lib.rs (W7.T0.a: mozjs is confined to `sm/`).
use super::spidermonkey;
use crate::{event_loop, phase_log, JsError};

/// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a: ns of the last `prewarm` sub-stages [engine_handle, global_eval, precompile]
/// (read by the agent's phase timing; recording is a few Instant reads).
pub static PREWARM_SUB_NS: [std::sync::atomic::AtomicU64; 4] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];
fn sub_store(i: usize, t: std::time::Instant) {
    PREWARM_SUB_NS[i].store(
        t.elapsed().as_nanos() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
}
// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a.a: the throwaway global exists only to make mozjs register its lazy thread-locals;
// once per thread is enough, so pooled navigates skip it (MANUK_PREWARM_ALWAYS_GLOBAL=1 restores the old per-call global: mutant).
thread_local! { static GLOBAL_WARMED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
thread_local! { static IN_PREWARM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub(crate) fn with_runtime<R>(
    f: impl FnOnce(&mut mozjs::rust::Runtime) -> Result<R, JsError>,
) -> Result<R, JsError> {
    with_runtime_arming(true, f)
}

/// [`with_runtime`], optionally leaving the teardown guard unarmed (see [`prewarm`]).
pub(crate) fn with_runtime_arming<R>(
    arm: bool,
    f: impl FnOnce(&mut mozjs::rust::Runtime) -> Result<R, JsError>,
) -> Result<R, JsError> {
    use mozjs::rust::Runtime;

    // The runtime lives in the SAME thread-local as the engine (`spidermonkey::JS_THREAD`), and that
    // is the entire fix for the exit segfault: two separate thread-locals have an *unspecified* drop
    // order relative to one another, so the only way to guarantee "context first, then JS_ShutDown()"
    // is to put them in one struct and let its `Drop` say so. See `spidermonkey::JsThread`.
    let t_eng = std::time::Instant::now();
    let handle = spidermonkey::engine_handle()?;
    phase_log("prewarm.engine_init", t_eng);
    if IN_PREWARM.with(|c| c.get()) {
        sub_store(0, t_eng);
    }
    spidermonkey::RUNTIME.with(|cell| {
        // ⚠ **W7.I1.b: a RE-ENTRANT call is an error, never a panic.** Every caller of this function
        // can be reached from a native the page's script invoked (a getter, a host hook), and a
        // panic there unwinds into an `extern "C"` frame, which Rust turns into `abort()` — the
        // whole browser dies (bbs.ruliweb.com, neutypechic.com: `iframe.contentDocument` on a
        // `srcdoc` frame with a `<script>` built a child `Page`, whose load asked for this same
        // runtime while the parent's script still held it). An `Err` lets the caller degrade.
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return Err(JsError {
                message: "JS runtime re-entered while already in use (nested script round)".into(),
            });
        };
        if slot.is_none() {
            let t_rt = std::time::Instant::now();
            let mut rt = Runtime::new(handle);
            // The host hooks are per-JSContext, and this is a DIFFERENT context from the one
            // `SpiderMonkeyRuntime::new` builds. Without this line `new FinalizationRegistry(...)`
            // still aborts the process on the PAGE path — the only path a real tab uses.
            spidermonkey::install_host_hooks_on(&mut rt);
            *slot = Some(std::mem::ManuallyDrop::new(rt));
            phase_log("prewarm.runtime_new", t_rt);
        }
        let rt: &mut Runtime = slot.as_mut().expect("runtime just initialized");
        let out = f(rt);

        // Arm the automatic teardown HERE — after script has actually run, not merely after
        // `Runtime::new`. Thread-local destructors run in REVERSE registration order, and mozjs
        // registers thread-locals of its own *lazily*: `trace_traceables` (which `Runtime::drop`
        // walks, via `finishRoots`) does not exist until the first `rooted!`, which happens inside the
        // first eval. Arm before that and mozjs registers after us, is destroyed before us, and our
        // teardown dies reaching for a thread-local that is already gone.
        //
        // **To run first at teardown, register last.** So we register after the JS has run.
        if arm {
            spidermonkey::arm_teardown();
        }
        out
    })
}

/// The body of `prewarm`: evaluate a trivial script in a throwaway global.
pub(crate) fn prewarm_global_eval() {
    for a in &PREWARM_SUB_NS {
        a.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    IN_PREWARM.with(|c| c.set(true));
    let _ = with_runtime_arming(false, |rt| {
        use mozjs::jsapi::OnNewGlobalHookOption;
        use mozjs::rooted;
        use mozjs::rust::wrappers2::JS_NewGlobalObject;
        use mozjs::rust::{
            evaluate_script, CompileOptionsWrapper, RealmOptions, SIMPLE_GLOBAL_CLASS,
        };
        let t_g = std::time::Instant::now();
        if !GLOBAL_WARMED.with(|c| c.get())
            || std::env::var_os("MANUK_PREWARM_ALWAYS_GLOBAL").is_some()
        {
            let options = RealmOptions::default();
            rooted!(&in(rt.cx()) let global = unsafe {
                JS_NewGlobalObject(rt.cx(), &SIMPLE_GLOBAL_CLASS, std::ptr::null_mut(),
                    OnNewGlobalHookOption::FireOnNewGlobalHook, &*options)
            });
            sub_store(3, t_g); // FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a: JS_NewGlobalObject alone
            rooted!(&in(rt.cx()) let mut rval = mozjs::jsval::UndefinedValue());
            let opts = CompileOptionsWrapper::new(rt.cx_no_gc(), c"prewarm.js".to_owned(), 1);
            let _ = evaluate_script(rt.cx(), global.handle(), "0", rval.handle_mut(), opts);
            GLOBAL_WARMED.with(|c| c.set(true));
        }
        phase_log("prewarm.global_eval", t_g);
        sub_store(1, t_g);
        // PERF.1.4.a: compile the document-independent preludes now, off the critical path.
        let t_p = std::time::Instant::now();
        event_loop::precompile(rt);
        phase_log("prewarm.precompile", t_p);
        sub_store(2, t_p);
        Ok(())
    });
    IN_PREWARM.with(|c| c.set(false));
}

/// W7.P1.a.a: a full GC on this thread's runtime, if one exists (no-op otherwise, and when the runtime is
/// busy). Navigations drop the previous `Page` and its realm, but SpiderMonkey's heap trigger does not see the
/// DOM/layout memory those realms keep alive through finalizers, so without this old realms were collected
/// late or never (~2.08 MB retained per navigation). Call only when no page on this thread is live.
pub fn collect_garbage() {
    if !spidermonkey::TEARDOWN_ARMED.with(|c| c.get()) {
        return;
    }
    spidermonkey::RUNTIME.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            if let Some(rt) = slot.as_mut() {
                unsafe {
                    mozjs::jsapi::JS_GC(rt.cx().raw_cx(), mozjs::jsapi::JS::GCReason::API);
                }
            }
        }
    });
}
