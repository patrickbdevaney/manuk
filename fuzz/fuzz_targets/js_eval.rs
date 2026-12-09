#![no_main]
use libfuzzer_sys::fuzz_target;

// W7.S5.d: the runtime is PARKED (never dropped). The previous harness kept a `Box<dyn JsRuntime>` in a
// thread-local, so `exit()` ran its destructor via __call_tls_dtors; on a run where no script had executed
// (empty input) mozjs's lazily-created thread-locals did not exist yet, `Runtime::drop` died in mozalloc_abort.
// That is the harness violating the engine's own teardown contract (the shipped `manuk eval ''` exits 0),
// not an engine abort. The engine parks its runtime the same way (`ManuallyDrop` in spidermonkey::RUNTIME).
thread_local! {
    // No drop glue: never torn down by TLS behind the engine's back.
    static RT: std::cell::RefCell<Option<std::mem::ManuallyDrop<Box<dyn manuk_js::JsRuntime>>>> =
        const { std::cell::RefCell::new(None) };
    // Registered AFTER the first eval (mozjs registers its lazy thread-locals inside it), so it is destroyed
    // BEFORE them: context first, then JS_ShutDown() — the same registration-order trick as the engine's
    // own `TeardownGuard` (engine/js/src/spidermonkey.rs). An atexit hook is too late (mozjs TLS is gone).
    static GUARD: Guard = const { Guard };
}

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        RT.with(|rt| {
            if let Some(mut r) = rt.borrow_mut().take() {
                unsafe { std::mem::ManuallyDrop::drop(&mut r) };
            }
        });
        manuk_js::shutdown();
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    RT.with(|rt| {
        let mut slot = rt.borrow_mut();
        if slot.is_none() {
            *slot = Some(std::mem::ManuallyDrop::new(manuk_js::new_runtime()));
        }
        let r = slot.as_mut().unwrap();
        let _ = r.eval(s, "fuzz.js");
        r.gc();
    });
    GUARD.with(|_| {});
});
