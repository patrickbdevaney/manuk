//! **G_H33C_FETCH_METHOD_NORMALIZED — `fetch(url, {method:'post'})` goes on the wire as `POST`.**
//!
//! FL.H3.3.c (chrome_ver=145.0.7632.116): dailymotion's token request is `fetch(oauth2…/v2/token,
//! {method:"post"})`. The Fetch spec byte-uppercases DELETE/GET/HEAD/OPTIONS/POST/PUT (PATCH and
//! custom methods are left alone); manuk sent the literal `post`, the server answered 400 text/html,
//! `res.json()` rejected, Apollo never got a client and the page stayed a 13-px shell.
//! RED: removing the normalisation in `engine/js/src/sm/event_loop.rs` (`globalThis.fetch`) fails it.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// One test per binary — two SpiderMonkey contexts tear down messily (see `g_globals`).
#[test]
fn claims_hold() {
    let html = r#"<!doctype html><html><body><script>
fetch('/a',{method:'post'}); fetch('/b',{method:'Put'}); fetch('/c',{method:'patch'});
fetch('/d'); fetch(new Request('/e',{method:'delete'}));
var x=new XMLHttpRequest(); x.open('post','/f'); x.send('');
</script></body></html>"#;
    // The load-time fetch drain refuses loopback unless told otherwise.
    unsafe { std::env::set_var("MANUK_ALLOW_PRIVATE_NETWORK", "1") };
    let log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let l2 = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut sock) = stream else { continue };
            let l3 = l2.clone();
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                l3.lock()
                    .unwrap()
                    .push(req.lines().next().unwrap_or("").to_string());
                let _ = sock.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                );
            });
        }
    });
    let fonts = manuk_text::FontContext::new();
    let origin = format!("http://{addr}/");
    let page = manuk_page::Page::load(html, &origin, &fonts, 800.0);
    // Wire methods as the page queued them, whichever way the load drained them.
    let mut got: Vec<String> = page
        .take_fetches()
        .into_iter()
        .map(|(_, u, m, _, _)| format!("{m} {u}"))
        .collect();
    std::thread::sleep(std::time::Duration::from_millis(500));
    got.extend(log.lock().unwrap().iter().cloned());
    let has = |m: &str, path: &str| {
        got.iter()
            .any(|g| g.starts_with(&format!("{m} ")) && g.contains(path))
    };
    assert!(has("POST", "/a"), "{got:?}");
    assert!(has("PUT", "/b"), "{got:?}");
    assert!(
        has("patch", "/c") || has("PATCH", "/c"),
        "PATCH stays as written: {got:?}"
    );
    assert!(has("GET", "/d"), "{got:?}");
    assert!(has("DELETE", "/e"), "{got:?}");
    assert!(has("POST", "/f"), "{got:?}");
}
