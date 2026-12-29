//! FL.H2.e gate: a tab load reports its URL and title at **commit** (before the page is built), and every input reply
//! carries `document.title` as it is after the page's handler ran.
use manuk_isolation::proto::{Down, TabReply, TabReq, Up};
use manuk_isolation::{CommitHook, NetFetcher, Renderer};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const PAGE: &str = "<title>spa  home</title><a href=/x style='display:block;height:60px'>go</a>\
<script>document.title='after load script';document.querySelector('a').addEventListener('click',function(e){\
e.preventDefault();history.pushState({},'','/routed');document.title='routed page'})</script>";

#[test]
fn title_is_committed_and_follows_document_title() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for sock in l.incoming() {
            let Ok(mut sock) = sock else { continue };
            std::thread::spawn(move || {
                let _ = sock.read(&mut [0u8; 4096]);
                let _ = write!(
                    sock,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
            });
        }
    });
    let url = format!("http://127.0.0.1:{port}/");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"));
    let site = manuk_isolation::site_of(&url).unwrap();
    let mut r = Renderer::spawn_with(&exe, &site, &[]).unwrap();

    let commits = Arc::new(Mutex::new(Vec::new()));
    let seen = commits.clone();
    let mut hook: CommitHook = Box::new(move |u, t| seen.lock().unwrap().push((u, t)));
    let load = Down::Tab(TabReq::Load {
        url: url.clone(),
        w: 320,
        h: 240,
        post: None,
    });
    let reply = r
        .call_committing(&load, &mut NetFetcher, Some(&mut hook))
        .unwrap();
    // The commit carries the markup's title (no script has run); the load reply carries the script's.
    assert_eq!(
        *commits.lock().unwrap(),
        vec![(url, "spa home".to_string())]
    );
    let Up::Tab(TabReply::Loaded { title, .. }) = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(title, "after load script");

    let click = Down::Tab(TabReq::Click { x: 20.0, y: 30.0 });
    let reply = r.call(&click, &mut NetFetcher).unwrap();
    let Up::Tab(TabReply::Clicked { title, history, .. }) = reply else {
        panic!("{reply:?}")
    };
    assert_eq!(title, "routed page");
    assert_eq!(history.len(), 1, "{history:?}");
}
