//! FL.H2.g gate: a tab load with an external script sends the parsed document's paint **before the script is even
//! asked for**, styled, with none of the page's own code run; a page without scripts sends none.
use manuk_isolation::proto::{Down, TabReply, TabReq, Up};
use manuk_isolation::{Frame, InterimHook, NetFetcher, Renderer};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PAGE: &str = "<title>t</title><link rel=stylesheet href=/a.css><body style='margin:0' onload=\"document.title='handler ran'\">\
<div class=bar></div><p style='font-size:40px'>text that is there before any script</p>\
<script>document.querySelector('.bar').style.background='rgb(0,0,255)'</script><script src=/s.js></script>";
const PLAIN: &str = "<title>t</title><p style='font-size:40px'>no script here</p>";

#[test]
fn a_scripted_load_paints_the_document_first() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for sock in l.incoming() {
            let Ok(mut sock) = sock else { continue };
            let log = log.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n])
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                log.lock().unwrap().push(path.clone());
                let (kind, body) = match path.as_str() {
                    "/a.css" => ("text/css", ".bar{height:40px;background:rgb(0,255,0)}"),
                    "/s.js" => ("text/javascript", "document.title='script ran'"),
                    "/plain" => ("text/html", PLAIN),
                    _ => ("text/html", PAGE),
                };
                let _ = write!(
                    sock,
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    let base = format!("http://127.0.0.1:{port}");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"));
    let site = manuk_isolation::site_of(&base).unwrap();
    let mut r = Renderer::spawn_with(&exe, &site, &[]).unwrap();

    // Each paint, with whether the script had been requested by the time it arrived.
    let paints = Arc::new(Mutex::new(Vec::<(Frame, bool)>::new()));
    let (seen, log) = (paints.clone(), asked.clone());
    let mut hook: InterimHook = Box::new(move |f| {
        let script_asked = log.lock().unwrap().iter().any(|p| p == "/s.js");
        seen.lock().unwrap().push((f, script_asked));
    });
    let mut load = |path: &str| {
        let req = Down::Tab(TabReq::Load {
            url: format!("{base}{path}"),
            w: 320,
            h: 240,
            post: None,
        });
        let reply = r
            .call_hooked(&req, &mut NetFetcher, None, Some(&mut hook))
            .unwrap();
        let Up::Tab(TabReply::Loaded { title, .. }) = reply else {
            panic!("{reply:?}")
        };
        title
    };

    assert_eq!(load("/"), "handler ran");
    {
        let got = paints.lock().unwrap();
        assert_eq!(got.len(), 1, "one early paint");
        let (f, script_asked) = &got[0];
        assert!(!script_asked, "painted only after the script request");
        assert_eq!((f.w, f.h), (320, 960), "four viewports tall");
        // The stylesheet is applied and the inline script has NOT run (it would turn the bar blue).
        assert_eq!(&f.rgba[(10 * 320 + 300) * 4..][..3], &[0, 255, 0]);
        assert!(
            f.rgba
                .chunks_exact(4)
                .any(|p| p[0] < 80 && p[1] < 80 && p[2] < 80),
            "no text"
        );
    }
    assert_eq!(load("/plain"), "t");
    assert_eq!(
        paints.lock().unwrap().len(),
        1,
        "a script-free page needs no early paint"
    );
}
