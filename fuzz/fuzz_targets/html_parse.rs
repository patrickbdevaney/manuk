#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = manuk_html::parse_bytes(data);
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = manuk_html::parse(s);
        let _ = manuk_html::parse_fragment_in(s, "div");
        let _ = manuk_html::parse_xml(s);
    }
});
