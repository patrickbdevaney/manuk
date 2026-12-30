//! FL.H1.2.b — an `@import`ed sheet cascades **where it is imported**, under the conditions the
//! `@import` names, and keeps doing so after a re-cascade.
//!
//! Before: imported sheets were put ahead of every other sheet (so an earlier `<link>` beat them,
//! the reverse of Chrome), their media / `supports()` / `layer()` conditions were ignored, a late
//! `@import` was applied, and the re-cascade paths did not include them at all. Stylo also logged
//! `Saw @import rule, but no way to trigger the load` once per rule.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;

use manuk_text::FontContext;

fn origin() -> String {
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in l.incoming() {
            let Ok(mut s) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("");
                let body = match path {
                    "/reset.css" => "#order, #late { width: 11px }",
                    "/theme.css" => "@import 'nested.css';\n#order { width: 22px }",
                    "/nested.css" => "#order { width: 99px } #nested { width: 33px }",
                    "/print.css" => "#print { width: 44px }",
                    "/wide.css" => "#wide { width: 55px }",
                    "/layered.css" => "#layer { width: 66px }",
                    "/sup.css" => "#sup { width: 77px }",
                    "/late.css" => "#late { width: 88px }",
                    _ => "",
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    base
}

/// Stylo reports through the `log` crate.
#[derive(Default)]
struct Log(Mutex<Vec<String>>);
impl log::Log for Log {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        self.0.lock().unwrap().push(r.args().to_string());
    }
    fn flush(&self) {}
}
static LOG: Log = Log(Mutex::new(Vec::new()));

#[test]
fn imported_sheets_cascade_at_the_import_with_its_conditions() {
    log::set_logger(&LOG).expect("first logger");
    log::set_max_level(log::LevelFilter::Info);

    let fonts = FontContext::new();
    let base = origin();
    let html = r#"<!doctype html><html><head>
        <link rel="stylesheet" href="reset.css">
        <style>@import url(theme.css);
          @import url(print.css) print;
          @import url(wide.css) screen and (min-width: 100px);
          @import url(layered.css) layer(base);
          @import url(sup.css) supports(not (display: block));
        </style>
        <style>div { width: 5px } #layer { width: 6px } #nothing { width: 0 }</style>
        <style>#x { width: 1px } @import url(late.css);</style>
      </head><body>
        <div id="order"></div><div id="nested"></div><div id="print"></div><div id="wide"></div>
        <div id="layer"></div><div id="sup"></div><div id="late"></div>
      </body></html>"#;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut page = rt.block_on(manuk_page::Page::load_async(
        html,
        &format!("{base}/index.html"),
        &fonts,
        800.0,
    ));
    rt.block_on(page.finish_loading(&fonts, 800.0));

    // `div { width: 5px }` is weaker than every `#id` rule, so each id shows its imported value
    // or 5px when the import must not apply.
    let want: [(&str, f32); 7] = [
        ("#order", 22.0), // beats the earlier <link> (11) and its own import (99)
        ("#nested", 33.0),
        ("#print", 5.0), // @import … print
        ("#wide", 55.0), // @import … screen and (min-width)
        ("#layer", 6.0), // layer(base) loses to the unlayered rule
        ("#sup", 5.0),   // supports(not (display: block))
        ("#late", 11.0), // an @import after a style rule is ignored
    ];
    let check = |page: &manuk_page::Page, when: &str| {
        let dom = page.dom();
        let rects = page.root_box.node_rects(dom);
        for (sel, w) in want {
            let n = manuk_css::query_selector_all(dom, dom.root(), sel)[0];
            let got = rects.get(&n).map(|r| r.width).unwrap_or(-1.0);
            assert!(
                (got - w).abs() < 0.5,
                "{when}: {sel} is {got}px, want {w}px"
            );
        }
    };
    check(&page, "after load");

    // A later re-cascade reads the sheet list by another route; it must see the imports too.
    page.relayout_zoomed(&fonts, 800.0, 1.0);
    check(&page, "after relayout");

    let log = LOG.0.lock().unwrap();
    assert!(
        !log.iter().any(|l| l.contains("no way to trigger the load")),
        "Stylo still logs the dropped @import"
    );
}
