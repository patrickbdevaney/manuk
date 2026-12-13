#![cfg(feature = "spidermonkey")]
//! **W7.H5.1.b — a `fetch()`/XHR body settled by the page's own pump keeps the bytes the server sent.**
//!
//! `pump_page_fetches` (headless load, `--gui-path` settle) decoded each response to text and then
//! re-encoded that text as UTF-8 for the byte channel, so every byte above 0x7F arrived doubled. X's
//! sign-in column is a binary payload served as `text/plain`, read through `response.body`: its parser got
//! garbage and React replaced the server-rendered buttons and email field with an empty element.
//!
//! Red without the fix: every route reports 10 bytes (`c3 99 c3 84 ...`) instead of 6.
//!
//! ⚠ ONE `#[test]` in this binary: two SpiderMonkey contexts in one manuk-page binary tear each other down.

use manuk_text::FontContext;
use std::io::{Read, Write};
use std::net::TcpListener;

const HTML: &str = r##"<!doctype html><html><body><div id="a">-</div><div id="b">-</div><div id="c">-</div>
<div id="t">-</div>
<script>
  var hex = function (u) { return Array.from(u).map(function (x) { return x.toString(16); }).join(' '); };
  var set = function (id, v) { document.getElementById(id).textContent = v; };
  fetch('/bin').then(function (r) { return r.arrayBuffer(); })
    .then(function (b) { set('a', hex(new Uint8Array(b))); });
  fetch('/bin?stream', { headers: { 'x-probe': '1' } }).then(function (r) { return r.body.getReader().read(); })
    .then(function (s) { set('b', hex(s.value)); });
  var x = new XMLHttpRequest();
  x.open('GET', '/bin?xhr');
  x.responseType = 'arraybuffer';
  x.onload = function () { set('c', hex(new Uint8Array(x.response))); };
  x.send();
  fetch('/txt').then(function (r) { return r.text(); }).then(function (s) { set('t', s); });
</script>
</body></html>"##;

const BIN: &[u8] = &[0xd9, 0xc4, 0x03, 0x00, 0xff, 0x80];

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut sock) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body): (&str, &[u8]) = match path.split('?').next().unwrap() {
                    "/bin" => ("200 OK", BIN),
                    "/txt" => ("200 OK", "héllo ✓".as_bytes()),
                    _ => ("404 Not Found", b""),
                };
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                );
                let _ = sock.write_all(body);
                let _ = sock.flush();
            });
        }
    });
    format!("http://{addr}/index.html")
}

#[test]
fn page_fetch_bodies_keep_their_bytes() {
    let tmp = std::env::temp_dir().join(format!("manuk-w7h51b-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    unsafe { std::env::set_var("MANUK_STATE", &tmp) };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let fonts = FontContext::new();
    let base = serve();
    let got = rt.block_on(async {
        let mut p = manuk_page::Page::load_async(HTML, &base, &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p.settle_async(&fonts, 800.0, std::time::Duration::from_secs(5))
            .await;
        let root = p.dom().root();
        ["#a", "#b", "#c", "#t"].map(|sel| {
            let hit = manuk_css::query_selector_all(p.dom(), root, sel);
            p.dom().text_content(hit[0])
        })
    });
    let _ = std::fs::remove_dir_all(&tmp);
    println!("W7H51b bodies: {got:?}");
    let bytes = "d9 c4 3 0 ff 80";
    assert_eq!(got[0], bytes, "fetch().arrayBuffer()");
    assert_eq!(got[1], bytes, "response.body reader");
    assert_eq!(got[2], bytes, "XHR responseType=arraybuffer");
    assert_eq!(got[3], "héllo ✓", "text() still decodes UTF-8");
}
