#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else { return };
    let (a, b) = s.split_once('\n').unwrap_or((s, s));
    let _ = manuk_net::is_local_url(a);
    let _ = manuk_net::Preconnector::classify(a, b);
    let _ = manuk_mcp::policy::origin(a);
    let _ = manuk_net::csp::Policy::parse(a);
    if let Ok(u) = url::Url::parse(b) {
        let _ = manuk_net::cookies::parse_set_cookie(&u, a);
        let mut jar = manuk_net::cookies::CookieJar::new();
        jar.store(&u, a);
        let _ = jar.cookie_header(&u);
    }
});
