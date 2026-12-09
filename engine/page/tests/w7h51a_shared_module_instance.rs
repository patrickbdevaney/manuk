#![cfg(feature = "spidermonkey")]
//! **W7.H5.1.a — two runtime-inserted module scripts SHARE their imported dependency instance.**
//!
//! X's hydration loads its app as several runtime-inserted `<script type=module src>` that all import
//! one React chunk. A module registry cleared after each script re-instantiated that chunk per script:
//! two copies of React, the second script's hooks saw a null dispatcher (`t.H is null`) and X painted its
//! "Something went wrong" boundary instead of its login page. Reduced case: `shared.js` counts its own
//! evaluations in a global; both scripts import it; the count must be 1 (red = 2).
//!
//! ⚠ ONE `#[test]` in this binary: two SpiderMonkey contexts in one manuk-page binary tear each other down.

use manuk_text::FontContext;
use std::io::{Read, Write};
use std::net::TcpListener;

const HTML: &str = r##"<!doctype html><html><body><div id="d">x</div>
<script>
  ['app/a.js', 'app/b.js'].forEach(function (src) {
    var s = document.createElement('script');
    s.type = 'module';
    s.src = src;
    document.body.appendChild(s);
  });
</script>
</body></html>"##;

const A: &str = "import { inst } from './shared.js'; globalThis.__a = inst;";
const B: &str = "import { inst } from './shared.js'; globalThis.__b = inst;\n\
document.getElementById('d').textContent = 'evals=' + globalThis.__evals + ' same=' + (globalThis.__a === inst);";
const SHARED: &str = "globalThis.__evals = (globalThis.__evals || 0) + 1; export const inst = {};";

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
                let (status, body) = match path.as_str() {
                    "/app/a.js" => ("200 OK", A),
                    "/app/b.js" => ("200 OK", B),
                    "/app/shared.js" => ("200 OK", SHARED),
                    _ => ("404 Not Found", ""),
                };
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .as_bytes(),
                );
                let _ = sock.flush();
            });
        }
    });
    format!("http://{addr}/index.html")
}

#[test]
fn two_runtime_inserted_modules_share_one_instance_of_their_dependency() {
    let tmp = std::env::temp_dir().join(format!("manuk-w7h51a-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    unsafe { std::env::set_var("MANUK_STATE", &tmp) };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let fonts = FontContext::new();
    let base = serve();
    let d = rt.block_on(async {
        let mut p = manuk_page::Page::load_async(HTML, &base, &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        let root = p.dom().root();
        let hit = manuk_css::query_selector_all(p.dom(), root, "#d");
        p.dom().text_content(hit[0])
    });
    let _ = std::fs::remove_dir_all(&tmp);
    println!("W7H51a shared dep: d={d:?}");
    assert_eq!(
        d, "evals=1 same=true",
        "the shared dependency must be evaluated once and be the same instance in both module scripts"
    );
}
