#![cfg(feature = "spidermonkey")]
//! **W7.H5.1 — a runtime-inserted `<script type="module" src>` runs as a MODULE.**
//!
//! `fetch_and_run_dynamic_scripts` compiled every fetched source as a classic script, so a module a
//! loader appends (`s.type = 'module'; s.src = …; appendChild(s)`, the Vite/Rollup hydration shape)
//! died on `SyntaxError: import declarations may only appear at top level of a module` before one line
//! ran. Measured on the human corpus: startpage.com painted white because of exactly this.
//!
//! The reduced case pins the three things the module path must get right: it is compiled as a module
//! (`import` is legal), its static import resolves against the MODULE's url (`./lib/dep.js` under
//! `/app/`, not the document's `/`), and `import.meta.url` is the module's own url.
//! Red without the fix: `#d` stays `x`. `MANUK_NO_DYN_MODULES=1` is the old behaviour (arm 2).
//!
//! ⚠ ONE `#[test]` in this binary: two SpiderMonkey contexts in one manuk-page binary tear each
//! other down.

use manuk_text::FontContext;
use std::io::{Read, Write};
use std::net::TcpListener;

const HTML: &str = r##"<!doctype html><html><body><div id="d">x</div>
<script>
  var s = document.createElement('script');
  s.type = 'module';
  s.src = 'app/app.js';
  document.body.appendChild(s);
</script>
</body></html>"##;

const APP: &str = "import { v } from './lib/dep.js';\n\
document.getElementById('d').textContent = v + ':' + import.meta.url.endsWith('/app/app.js');\n\
export const done = true;";
const DEP: &str = "export const v = 'dep';";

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
                    "/app/app.js" => ("200 OK", APP),
                    "/app/lib/dep.js" => ("200 OK", DEP),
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

fn run(rt: &tokio::runtime::Runtime, fonts: &FontContext) -> String {
    let base = serve();
    rt.block_on(async {
        let mut p = manuk_page::Page::load_async(HTML, &base, fonts, 800.0).await;
        p.finish_loading(fonts, 800.0).await;
        let root = p.dom().root();
        let hit = manuk_css::query_selector_all(p.dom(), root, "#d");
        p.dom().text_content(hit[0])
    })
}

#[test]
fn a_runtime_inserted_module_script_runs_as_a_module() {
    let tmp = std::env::temp_dir().join(format!("manuk-w7h51-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok();
    unsafe { std::env::set_var("MANUK_STATE", &tmp) };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let fonts = FontContext::new();

    let on = run(&rt, &fonts);
    println!("W7H51 dyn modules ON: d={on:?}");
    assert_eq!(
        on, "dep:true",
        "the inserted module must run as a module, resolve ./lib/dep.js against its own url, and see \
         its own import.meta.url"
    );

    unsafe { std::env::set_var("MANUK_NO_DYN_MODULES", "1") };
    let off = run(&rt, &fonts);
    unsafe { std::env::remove_var("MANUK_NO_DYN_MODULES") };
    let _ = std::fs::remove_dir_all(&tmp);
    println!("W7H51 dyn modules OFF (old classic-only path): d={off:?}");
    assert_eq!(
        off, "x",
        "control: the classic-only path must fail on this page, or the gate proves nothing"
    );
}
