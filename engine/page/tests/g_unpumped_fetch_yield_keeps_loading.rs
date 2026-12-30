//! **G_UNPUMPED_FETCH_YIELD_KEEPS_LOADING — a fetch the host has not had a chance to take is not a
//! give-up.** (FL.H1.3.c; dailymotion.com painted a blank page, content height 0.)
//!
//! The load runs the parser's scripts, then the deferred ones, and only later injected scripts and the
//! fetch pump. A page that queues a `fetch` and polls with a zero-delay timer for an injected script
//! (dailymotion's `C.getPlayer`) yielded for the fetch in both script phases; the second yield was
//! "unserved", so the page was declared non-converging and the injected script was never run.
//!
//! **To watch it go RED:** `MANUK_UNPUMPED_YIELD_COUNTS=1`.
use manuk_text::FontContext;
use std::io::{Read, Write};
use std::net::TcpListener;

fn origin() -> String {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in l.incoming() {
            let Ok(mut s) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let body = if req.starts_with("GET /player.js") {
                    "window.player = 'player-ready';"
                } else if req.starts_with("GET /defer.js") {
                    "window.deferred = 1;"
                } else {
                    "data"
                };
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    format!("http://{addr}")
}

#[test]
fn a_poller_waiting_on_an_injected_script_survives_two_script_phases_with_a_fetch_queued() {
    let fonts = FontContext::new();
    let o = origin();
    let html = format!(
        r##"<!doctype html><html><head><script defer src="{o}/defer.js"></script></head>
        <body><div id="out">blank</div><script>
            fetch("{o}/data").then(function(){{}});
            var s = document.createElement('script'); s.src = '{o}/player.js';
            document.head.appendChild(s);
            (function poll() {{
              if (window.player) {{ document.getElementById('out').textContent = window.player; return; }}
              setTimeout(poll, 0);
            }})();
        </script></body></html>"##
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(&html, &format!("{o}/index.html"), &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });
    let root = page.dom().root();
    let n = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    assert_eq!(
        page.dom().text_content(n),
        "player-ready",
        "injected script never ran"
    );
}
