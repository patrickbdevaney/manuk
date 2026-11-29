#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(data) {
        let _ = manuk_mcp::server::webmcp_tool(&v);
    }
    if let Ok(s) = std::str::from_utf8(data) {
        let mut args: Vec<String> = s.split_whitespace().map(String::from).collect();
        let _ = manuk_mcp::policy::parse_grants(&mut args);
        let _ = manuk_mcp::downloads::safe_name(s);
    }
    let _ = manuk_mcp::downloads::sniff(data);
});
