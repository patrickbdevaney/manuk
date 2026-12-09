//! **W7.H5.3 — `fetch(new Request(url, init))` goes to the named URL with the Request's method/headers/body.**
//!
//! `fetch` used the first argument as a string, so a Request object (a plain object here) was
//! concatenated into the wire line as `[object Object]`: every API call of crates.io's data layer
//! (`fetch(new Request(..))`) hit `https://crates.io/[object%20Object]` and its page body stayed empty.
//! Red without the fix: the first request's URL is `[object Object]`.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body><script>
fetch(new Request('/api/a', {method:'POST', headers:{'x-t':'1'}, body:'hello'}));
fetch(new Request('/api/b'), {method:'PUT'});   // init overrides the Request's method
fetch('/api/c');                                 // control: the string form
</script></body></html>"##;

#[test]
fn fetch_of_a_request_object_uses_its_url_method_headers_and_body() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://w7h53.test/", &fonts, 400.0);
    let reqs = page.take_fetches();
    for r in &reqs {
        eprintln!("{r:?}");
    }
    let find = |p: &str| {
        reqs.iter()
            .find(|r| r.1.contains(p))
            .unwrap_or_else(|| panic!("no request for {p}: {reqs:?}"))
    };
    let a = find("/api/a");
    assert_eq!(a.2, "POST");
    assert_eq!(a.4, "hello");
    assert!(
        a.3.iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("x-t") && v == "1"),
        "{a:?}"
    );
    assert_eq!(find("/api/b").2, "PUT");
    assert_eq!(find("/api/c").2, "GET");
    assert!(
        !reqs.iter().any(|r| r.1.contains("object")),
        "[object Object] reached the wire: {reqs:?}"
    );
}
