//! **G_CROSS_ORIGIN_FRAME_MESSAGE — a cross-origin frame can tell its embedder it is ready.** (W7.H1.b.a.b)
//!
//! `dailymotion.com` renders nothing until its embedded player, a frame on `geo.dailymotion.com`,
//! fetches its metadata and posts `apiready` to `window.parent`. Two things were missing: a child
//! document's `parent` was itself, so the post never left the frame; and nothing ran the child's event
//! loop after its load, so a post that waits on a `fetch()` was never made. The site stayed blank with
//! no error anywhere.
//!
//! The frame below is the same shape, on a second local origin: external script, `fetch()`, then
//! `parent.postMessage`.

#![cfg(feature = "spidermonkey")]

use manuk_text::FontContext;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// Serve `routes` (path, content type, body) on a fresh port; returns the origin.
fn origin(routes: &'static [(&'static str, &'static str, &'static str)]) -> String {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in l.incoming() {
            let Ok(mut s) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let path = path.split('?').next().unwrap_or("/");
                let (status, ct, body) = match routes.iter().find(|(p, ..)| *p == path) {
                    Some((_, ct, body)) => ("200 OK", *ct, *body),
                    None => ("404 Not Found", "text/plain", ""),
                };
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\
                         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    format!("http://{addr}")
}

const FRAME_ROUTES: &[(&str, &str, &str)] = &[
    (
        "/player",
        "text/html",
        r#"<!doctype html><script src="/player.js"></script>"#,
    ),
    (
        "/player.js",
        "application/javascript",
        r#"
var R = [];
R.push('name=' + window.name);
R.push('framed=' + (window.self !== window.top) + ',' + (window.parent === window.top));
var denied = [];
['document', 'location'].forEach(function (k) {
  try { k === 'location' ? parent.location.href : parent.document; denied.push('read'); }
  catch (e) { denied.push(e.name); }
});
R.push('denied=' + denied.join(','));
fetch('/meta').then(function (r) { return r.text(); }).then(function (meta) {
  parent.postMessage('WRONG-TARGET', 'http://other.test');
  parent.postMessage('WRONG-SELF-TARGET');
  parent.postMessage(R.join(' ') + ' meta=' + meta, '*');
});
"#,
    ),
    ("/meta", "text/plain", "ready"),
    ("/silent", "text/html", "<!doctype html><p>no script</p>"),
];

// One test, two claims: SpiderMonkey lives per thread, and libtest gives each `#[test]` its own.
#[tokio::test(flavor = "current_thread")]
async fn a_cross_origin_frame_reaches_its_embedder() {
    let fonts = FontContext::new();
    let frame = origin(FRAME_ROUTES);
    let html = format!(
        r#"<!doctype html><html><body><div id="out">-</div>
<iframe name="cfg-123" src="{frame}/player"></iframe>
<script>
  addEventListener('message', function (e) {{
    document.getElementById('out').textContent += '[' + e.origin + ' ' + e.data + ']';
  }});
</script></body></html>"#
    );
    let mut page =
        manuk_page::Page::load_async(&html, "http://embedder.test/", &fonts, 800.0).await;
    page.settle_async(&fonts, 800.0, Duration::from_secs(8))
        .await;

    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    let want = format!(
        "-[{frame} name=cfg-123 framed=true,true denied=SecurityError,SecurityError meta=ready]"
    );
    // Exactly one message: the two restricted to another origin must not arrive.
    assert_eq!(got, want, "G_CROSS_ORIGIN_FRAME_MESSAGE");

    // A frame that runs no script never claims the identity prepared for it; the next document built
    // on the thread must not inherit it and find its own `window.top` replaced.
    let html = format!(r#"<!doctype html><iframe src="{frame}/silent"></iframe>"#);
    let _embedder =
        manuk_page::Page::load_async(&html, "http://embedder.test/", &fonts, 800.0).await;

    let next = manuk_page::Page::load(
        r#"<!doctype html><div id="out">-</div>
<script>document.getElementById('out').textContent = String(window.top === window);</script>"#,
        "http://next.test/",
        &fonts,
        800.0,
    );
    let root = next.dom().root();
    let out = manuk_css::query_selector_all(next.dom(), root, "#out")[0];
    assert_eq!(next.dom().text_content(out), "true");
}
