//! **G_EXTERNAL_SCRIPT_HAS_NO_CHILDREN — an executed `<script src>` element keeps zero child nodes.**
//! (USABLE.0.a.b; login.yahoo.com painted a 0 px page until this.)
//!
//! Next/React hydrates `<head>` script elements and, on completing one, throws a hydration
//! mismatch if the live element still has a child. The engine used to leave the fetched source
//! as a text child, so React threw, retried forever (re-creating the head each pass, 3.5 GB) and
//! the task was preempted at the 5 s budget.
//!
//! **To watch it go RED:** set `MANUK_SCRIPT_TEXT_CHILD=1` (mutation hook restoring the old behaviour).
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
                let body = "window.__ext = 1;";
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
fn an_executed_external_script_element_has_no_child_nodes() {
    let fonts = FontContext::new();
    let o = origin();
    let html = format!(
        r##"<!doctype html><html><head><script src="{o}/ext.js"></script></head><body><div id="out">unset</div><script>
            try {{ var s = document.getElementsByTagName('script')[0];
            document.getElementById('out').textContent =
              'ext=' + window.__ext + ' kids=' + s.childNodes.length + ' text=' + s.textContent.length; }} catch (e) {{ document.getElementById('out').textContent = 'ERR ' + e; }}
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
    assert_eq!(page.dom().text_content(n), "ext=1 kids=0 text=0");
}
