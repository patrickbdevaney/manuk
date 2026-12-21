//! **G_FETCH_ROUND_CAP (FL.H3.5) — a page that queues 100 fetches in one tick gets all 100 performed.**
//!
//! gitlab (h37) queued 84 in one round and the old ceiling of 40 dropped 44 of them, leaving the page
//! half-rendered. The ceiling is raised (40 -> 160); pages under the old cap behave identically (the
//! ceiling is a truncation, so nothing at or below 40 changes). RED on the old build: only 40 served.
use manuk_text::FontContext;
use std::io::{Read, Write};
use std::net::TcpListener;

const N: usize = 100;
const HTML: &str = r##"<!doctype html><html><body><div id="d">x</div>
<script>
  for (var i = 0; i < 100; i++) { fetch('d' + i + '.json').then(function (r) { return r.text(); }); }
</script></body></html>"##;

#[test]
fn a_round_of_100_fetches_is_all_performed() {
    let tmp = std::env::temp_dir().join(format!("manuk-fcap-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    unsafe { std::env::set_var("MANUK_STATE", &tmp) };
    let served = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let counter = served.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut sock) = stream else { continue };
            let counter = counter.clone();
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 8192];
                if sock.read(&mut buf).unwrap_or(0) == 0 {
                    return;
                }
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = sock.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                );
            });
        }
    });
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let fonts = FontContext::new();
    let base = format!("http://{addr}/index.html");
    rt.block_on(async {
        let mut p = manuk_page::Page::load_async(HTML, &base, &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
    });
    let n = served.load(std::sync::atomic::Ordering::SeqCst);
    // the document itself is not served by this socket (inline HTML), so n counts only the fetches
    assert!(
        n >= N,
        "FL.H3.5: only {n} of {N} queued fetches were performed (round cap truncating)"
    );
}
