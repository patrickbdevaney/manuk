//! **W7.H5.3.a — a module graph is evaluated ONCE per page, including by an `import()` that runs
//! after the deferred-script pass.**
//!
//! crates.io (SvelteKit) imports `entry/start` statically and `entry/app` via `import()` after its
//! first await. The page seam cleared the module registry at the end of the deferred pass, so the late
//! `import()` re-compiled the shared Svelte runtime chunk: TWO instances, two `active_effect` slots,
//! and the page component (instance 2) ran with `active_effect === null` — "n is null reading .nodes",
//! then `missing_context`, so `<main>` stayed empty. Fix: the registry lives for the page (cleared at
//! the next navigation seed and on `Page` drop), not for the deferred pass.
//!
//! Red without the fix: the late import re-evaluates `shared.js`, so `seen` is 2, not 1.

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
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let (st, body) = match path.as_str() {
                    "/app/shared.js" => ("200 OK", "globalThis.__sharedCount = (globalThis.__sharedCount || 0) + 1; export const id = globalThis.__sharedCount;\n".to_string()),
                    "/app/late.js" => ("200 OK", "import { id } from './shared.js'; export const seen = id;\n".to_string()),
                    _ => ("404 Not Found", "<!doctype html><html></html>".to_string()),
                };
                let _ = s.write_all(format!("HTTP/1.1 {st}\r\nContent-Type: text/javascript\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            });
        }
    });
    format!("http://{addr}")
}

#[test]
fn late_dynamic_import_reuses_the_static_graph_instance() {
    let fonts = FontContext::new();
    let origin = origin();
    let html = format!(
        r#"<!doctype html><html><body><div id="out">-</div>
<script type="module">
  import {{ id }} from './app/shared.js';
  setTimeout(function () {{
    import('./app/late.js').then(
      function (m) {{ document.getElementById('out').textContent = 'first=' + id + ' late-saw=' + m.seen + ' evals=' + globalThis.__sharedCount; }},
      function (e) {{ document.getElementById('out').textContent = 'rejected:' + e; }});
  }}, 150);
</script></body></html>"#
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut page = rt.block_on(manuk_page::Page::load_async(
        &html,
        &format!("{origin}/index.html"),
        &fonts,
        800.0,
    ));
    rt.block_on(page.finish_loading(&fonts, 800.0));
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    assert_eq!(
        got, "first=1 late-saw=1 evals=1",
        "W7.H5.3.a: a late import() re-evaluated a module the static graph already evaluated (two \
         instances of one chunk — the SvelteKit `active_effect` split). got: {got:?}"
    );
}

#[test]
fn second_deferred_pass_keeps_the_module_instances() {
    let fonts = FontContext::new();
    let origin = origin();
    let html = format!(
        r#"<!doctype html><html><body><div id="out">-</div>
<script type="module">
  import {{ id }} from './app/shared.js';
  setTimeout(function () {{
    import('./app/late.js').then(
      function (m) {{ document.getElementById('out').textContent = 'first=' + id + ' late-saw=' + m.seen + ' evals=' + globalThis.__sharedCount; }},
      function (e) {{ document.getElementById('out').textContent = 'rejected:' + e; }});
  }}, 150);
</script></body></html>"#
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut page = rt.block_on(manuk_page::Page::load_async(
        &html,
        &format!("{origin}/index.html"),
        &fonts,
        800.0,
    ));
    // A second deferred pass of the SAME page (what a script-inserted module triggers) re-seeds the
    // graph; it must not forget the instances the first pass evaluated.
    page.run_deferred_scripts(&fonts, 800.0);
    rt.block_on(page.finish_loading(&fonts, 800.0));
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    assert_eq!(
        got, "first=1 late-saw=1 evals=1",
        "W7.H5.3.a: a late import() re-evaluated a module the static graph already evaluated (two \
         instances of one chunk — the SvelteKit `active_effect` split). got: {got:?}"
    );
}
