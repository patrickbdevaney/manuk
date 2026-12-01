//! W7.H1.b: an inline `<script>` authorized by a CSP **hash** source (`'sha256-…'`) must run.
//! crates.io (SvelteKit) ships its boot script this way; the engine only knew nonces, blocked the
//! script, and the page stayed blank with no error. Gate can go red: with hash matching removed the
//! `H` script is blocked (out == "") and `U` (unhashed) is blocked either way.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Minimal HTTP/1.1 server: one thread per connection, routed on the request line. The whole
/// request is logged, because the load-bearing assertion here is about a request that must NEVER
/// APPEAR — which is only observable from the server side.
fn serve(
    label: &'static str,
    log: Arc<Mutex<Vec<String>>>,
    route: impl Fn(&str) -> String + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let route = Arc::new(route);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut sock) = stream else { continue };
            let (log, route) = (log.clone(), route.clone());
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = req.lines().next().unwrap_or("").to_string();
                log.lock().unwrap().push(format!("{label} {line}"));
                let resp = route(&line);
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            });
        }
    });
    addr
}

fn resp(headers: &str, ctype: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Every script on the page appends one letter to `#out`. The final string names exactly which
/// scripts ran, in order — so a failure says *which* rule broke rather than just "not equal".
fn mark(letter: &str) -> String {
    format!("document.getElementById('out').textContent += '{letter}';")
}

fn load(url: &str, fonts: &manuk_text::FontContext) -> manuk_page::Page {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let loaded = rt
        .block_on(manuk_page::prefetch_document(url))
        .expect("navigation must complete");
    match loaded {
        manuk_page::Loaded::Prefetched(pre) => {
            manuk_page::Page::from_prefetched(*pre, fonts, 800.0)
        }
        _ => panic!("expected a prefetched document"),
    }
}

fn out_of(page: &manuk_page::Page) -> String {
    let root = page.dom().root();
    let hits = manuk_css::query_selector_all(page.dom(), root, "#out");
    assert!(!hits.is_empty(), "the gate page must contain #out");
    page.dom().text_content(hits[0])
}

#[test]
fn csp_hash_source_authorizes_the_matching_inline_script_only() {
    let tmp = std::env::temp_dir().join(format!("manuk-csp-hash-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    std::env::set_var("MANUK_STATE", &tmp);
    let fonts = manuk_text::FontContext::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let site = serve("site", log.clone(), move |_line| {
        resp(
            "Content-Security-Policy: script-src 'sha256-d4aS05K9Cs5BQblxllyJEt8sBu6Dr3yO8aTKNvHtMeA='\r\n",
            "text/html",
            r#"<!doctype html><html><body><div id="out"></div>
<script>document.getElementById('out').textContent += 'H';</script>
<script>{ const u = 1; document.getElementById('out').textContent += 'U'; }</script>
</body></html>"#,
        )
    });
    let page = load(&format!("http://{site}/"), &fonts);
    assert_eq!(
        out_of(&page).trim(),
        "H",
        "only the hashed inline script may run"
    );
}
