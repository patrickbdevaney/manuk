#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    thread_local! { static RT: std::cell::RefCell<Box<dyn manuk_js::JsRuntime>> = std::cell::RefCell::new(manuk_js::new_runtime()); }
    RT.with(|rt| {
        let mut rt = rt.borrow_mut();
        let _ = rt.eval(s, "fuzz.js");
        rt.gc();
    });
});
