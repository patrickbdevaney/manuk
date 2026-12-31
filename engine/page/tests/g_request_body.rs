//! **G_REQUEST_BODY — a `Request` has the Body mixin.**
//!
//! tiktok.com's privacy loader wraps `fetch` and, for every POST, reads `request.clone().text()` or
//! `.json()` to log it. Our `Request` had no body methods, so the wrapper threw
//! `m.text is not a function` inside the page's feature-access-control initialisation (FL.H1.5.a).

use manuk_text::FontContext;

const HTML: &str = r#"<!doctype html><html><body><div id="out">-</div><script>
  var r = [];
  var req = new Request('https://body.test/x', { method: 'POST', body: 'a=1&b=%C3%A9',
    headers: { 'content-type': 'application/x-www-form-urlencoded' } });
  var copy = req.clone();
  var copied = new Request(req, { credentials: 'include' });
  r.push('inherit:' + (copied.method === 'POST' && copied.body === 'a=1&b=%C3%A9'
    && copied.headers.get('content-type') === 'application/x-www-form-urlencoded'
    && copied.credentials === 'include'));
  Promise.all([
    copy.text(),
    new Request('https://body.test/j', { method: 'POST', body: '{"k":2}' }).json(),
    new Request('https://body.test/b', { method: 'POST', body: new Uint8Array([9, 200, 7]).subarray(1) }).arrayBuffer(),
    new Request('https://body.test/f', { method: 'POST', body: new Blob(['héllo'.slice(0, 1) + 'i']) }).text(),
    new Request('https://body.test/e').text(),
  ]).then(function (v) {
    r.push('text:' + (v[0] === 'a=1&b=%C3%A9'));
    r.push('json:' + (v[1].k === 2));
    var u = new Uint8Array(v[2]);
    r.push('view:' + (u.length === 2 && u[0] === 200 && u[1] === 7));
    r.push('blob:' + (v[3] === 'hi'));
    r.push('empty:' + (v[4] === ''));
    r.push('used:' + (copy.bodyUsed === true && req.bodyUsed === false));
    return copy.text().then(function () { return false; }, function () { return true; });
  }).then(function (rejected) {
    r.push('twice:' + rejected);
    document.getElementById('out').textContent = r.join(' ');
  }).catch(function (e) { document.getElementById('out').textContent = r.join(' ') + ' ERR ' + e; });
</script></body></html>"#;

/// One test in the binary — two SpiderMonkey contexts tear down messily (see `g_globals`).
#[test]
fn request_has_the_body_mixin() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://body.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    for claim in [
        "inherit:true",
        "text:true",
        "json:true",
        "view:true",
        "blob:true",
        "empty:true",
        "used:true",
        "twice:true",
    ] {
        assert!(
            got.contains(claim),
            "G_REQUEST_BODY: expected {claim} in {got:?}"
        );
    }
}
