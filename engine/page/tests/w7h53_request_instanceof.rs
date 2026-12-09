//! **W7.H5.3 — a `Request` is an instance of `Request`.** (Own file: one SpiderMonkey page per test process.)
//!
use manuk_text::FontContext;

/// SvelteKit's patched `window.fetch` decides `input instanceof Request ? input.url : String(input)`.
/// Our Request was a bare object, so the check failed and the call went to `/[object Object]`.
#[test]
fn a_request_is_an_instance_of_request() {
    let fonts = FontContext::new();
    let html = r##"<!doctype html><html><body><script>
var r = new Request('/api/sk', {method:'POST'});
var native = window.fetch;
window.fetch = function (input, init) {
  var url = input instanceof Request ? input.url : String(input);
  return native(new URL(url, document.baseURI).href, init);
};
fetch(r);
// SvelteKit copies a Request's headers by iterating them.
var seen = [];
for (const [k, v] of new Request('/h', {headers: {'X-A': '1', 'b': '2'}}).headers) seen.push(k + '=' + v);
fetch('/api/hdrs?' + seen.join('&'));
</script></body></html>"##;
    let page = manuk_page::Page::load(html, "https://w7h53.test/", &fonts, 400.0);
    let reqs = page.take_fetches();
    assert!(reqs.iter().any(|r| r.1.ends_with("/api/sk")), "{reqs:?}");
    assert!(!reqs.iter().any(|r| r.1.contains("object")), "{reqs:?}");
    assert!(
        reqs.iter().any(|r| r.1.ends_with("/api/hdrs?b=2&x-a=1")),
        "headers not iterable: {reqs:?}"
    );
}
