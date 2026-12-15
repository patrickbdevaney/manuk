//! **G_POLLER_YIELDS_TO_FETCH — a page that polls with a zero-delay timer for a fetch must see the
//! fetch land.** (USABLE.0.a; dailymotion.com painted a 13 px blank page until this.)
//!
//! The poll never converges on its own: the awaited response is only performed by the host AFTER the
//! drain returns, so the drain burned its whole 20,000-task ceiling, recorded a give-up, and the host
//! then declined further script rounds. `run_deferred` now yields to the host when a fetch is queued.
//!
//! The poller abandons the wait after 5000 tries (as real players do), so a drain that spins past
//! that without letting the host fetch leaves the page on `gave-up`.
//!
//! **To watch it go RED:** set `MANUK_POLL_YIELD_OFF=1` (the mutation hook in `run_deferred`).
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
                let _ = s.read(&mut buf);
                let body = "hello-from-the-network";
                let _ = s.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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
fn a_zero_delay_poller_waiting_on_a_fetch_sees_it_land() {
    let fonts = FontContext::new();
    let o = origin();
    let html = format!(
        r##"<!doctype html><html><body><div id="out">blank</div><script>
            var got = null;
            fetch("{o}/data").then(function(r){{ return r.text(); }}).then(function(t){{ got = t; }});
            var tries = 0;
            (function poll() {{
              if (got !== null) {{ document.getElementById('out').textContent = got; return; }}
              // A real player gives up after a bounded number of tries; so does this one.
              if (++tries > 5000) {{ document.getElementById('out').textContent = 'gave-up'; return; }}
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
    assert_eq!(page.dom().text_content(n), "hello-from-the-network");
}
