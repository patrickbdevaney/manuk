//! W7.S6.a.a gate: a sandboxed renderer loads pages with `Page::load_async` — scripts, stylesheets and subresources
//! included — with every network request crossing the broker socket. Six sites, each on its own loopback IP (an IP is
//! its own site), served by a real HTTP server, so the in-process baseline and the sandboxed load fetch the same bytes.
use manuk_isolation::proto::{Down, Up};
use manuk_isolation::{NetFetcher, Renderer, RendererError};
use manuk_net::transport::{NetReply, NetReq};
use std::io::{Read, Write};
use std::path::PathBuf;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

fn body_for(path: &str, n: usize) -> (&'static str, String) {
    match path {
        "/app.js" => (
            "application/javascript",
            format!("var o=document.getElementById('out');for(var i=0;i<{n};i++){{var d=document.createElement('p');d.textContent='row '+i;o.appendChild(d);}}document.title='scripted '+o.children.length;"),
        ),
        "/s.css" => ("text/css", "h1{color:red}p{margin:2px}".into()),
        // W7.S6.a.d.a: a page whose script comes from ANOTHER site (a CDN). `PORT` is filled in by `serve`.
        "/cdn" => (
            "text/html",
            "<html><head><title>start</title></head><body><div id=out></div><script src=http://127.0.0.2:PORT/app.js></script></body></html>".into(),
        ),
        _ => (
            "text/html",
            format!("<html><head><title>start</title><link rel=stylesheet href=/s.css></head><body><h1>site</h1><a href=/x>link</a><button>go</button><div id=out></div><script src=/app.js></script></body></html>"),
        ),
    }
}

/// Serve every request on 127.0.0.1:port (all of 127.0.0.0/8 reaches it); page size depends on the IP's last octet.
fn serve() -> u16 {
    let l = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let Ok(n) = s.read(&mut buf) else { return };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let host = req
                    .lines()
                    .find_map(|l| l.strip_prefix("host: ").or(l.strip_prefix("Host: ")))
                    .unwrap_or("")
                    .to_string();
                let last: usize = host
                    .split(':')
                    .next()
                    .and_then(|h| h.rsplit('.').next())
                    .and_then(|o| o.parse().ok())
                    .unwrap_or(1);
                let (ct, body) = body_for(&path, 40 * last);
                let body = body.replace("PORT", &port.to_string());
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

fn count(n: &manuk_a11y::A11yNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn in_process(url: &str) -> (String, usize) {
    let rt = manuk_net::runtime();
    let resp = rt.block_on(manuk_net::fetch_document(url)).unwrap();
    let fonts = manuk_text::FontContext::new();
    let p = rt.block_on(manuk_page::Page::load_async(
        &resp.decoded_text(),
        resp.final_url.as_str(),
        &fonts,
        800.0,
    ));
    let title = p
        .dom()
        .find_first("title")
        .map(|t| p.dom().text_content(t))
        .unwrap_or_default();
    (title, count(&p.a11y_tree()))
}

fn urls(port: u16) -> Vec<String> {
    (1..=6)
        .map(|i| format!("http://127.0.0.{i}:{port}/"))
        .collect()
}

#[test]
fn sandboxed_load_async_matches_in_process_on_six_sites() {
    let port = serve();
    let mut worst = 0.0f64;
    for url in urls(port) {
        let (t0, n0) = in_process(&url);
        assert!(
            t0.starts_with("scripted "),
            "baseline did not run the script: {t0:?} for {url}"
        );
        let site = manuk_isolation::site_of(&url).unwrap();
        let mut r = Renderer::spawn(&exe(), &site).unwrap();
        let up = r.call(&Down::Navigate { url: url.clone() }, &mut NetFetcher);
        let Ok(Up::Loaded {
            title,
            a11y_nodes,
            sandboxed,
            ..
        }) = up
        else {
            panic!("{url}: {up:?}")
        };
        assert!(sandboxed, "{url}: not sandboxed");
        assert_eq!(
            title, t0,
            "{url}: sandboxed page did not run its subresource script"
        );
        let d = (a11y_nodes as f64 - n0 as f64).abs() / n0 as f64;
        worst = worst.max(d);
        println!(
            "SEAM_PAIR\t{url}\tin_process={n0}\tsandboxed={a11y_nodes}\tdelta={:.4}",
            d
        );
        assert!(d <= 0.02, "{url}: a11y nodes {a11y_nodes} vs {n0}");
        assert!(n0 > 40, "baseline too small to mean anything: {n0}");
    }
    println!("SEAM_WORST\t{worst:.4}");
}

/// W7.S6.a.d.a: the engine fetches scripts and stylesheets with no initiator; in a renderer that means "my page", so a
/// cross-site (CDN) subresource must load. Found on python.org (jQuery from ajax.googleapis.com was denied).
#[test]
fn a_sandboxed_page_runs_its_cross_site_script() {
    let port = serve();
    let url = format!("http://127.0.0.1:{port}/cdn");
    let mut r = Renderer::spawn(&exe(), "127.0.0.1").unwrap();
    let up = r.call(&Down::Navigate { url }, &mut NetFetcher);
    let Ok(Up::Loaded { title, .. }) = up else {
        panic!("{up:?}")
    };
    // 127.0.0.2 serves a script that appends 40 * 2 rows: only a loaded cross-site script gives this title.
    assert_eq!(title, "scripted 80", "denied: {:?}", r.denied);
}

#[test]
fn a_request_for_another_site_as_initiator_is_denied() {
    let port = serve();
    let mut r = Renderer::spawn(&exe(), "127.0.0.1").unwrap();
    let mine = format!("http://127.0.0.1:{port}/");
    let other = format!("http://127.0.0.2:{port}/");
    let mut probe = |req: NetReq| match r.call(&Down::NetProbe { req }, &mut NetFetcher).unwrap() {
        Up::NetResult(x) => x,
        o => panic!("{o:?}"),
    };
    // Control: its own site, as itself, is served (so the denials below can go red).
    assert!(matches!(
        probe(NetReq::FetchFrom {
            url: mine.clone(),
            initiator: Some(mine.clone())
        }),
        NetReply::Response(_)
    ));
    // Initiator claims another site.
    assert!(matches!(
        probe(NetReq::FetchFrom {
            url: mine.clone(),
            initiator: Some(other.clone())
        }),
        NetReply::Denied(_)
    ));
    // No initiator and a URL outside the site.
    assert!(matches!(
        probe(NetReq::FetchFrom {
            url: other.clone(),
            initiator: None
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::FetchDocument { url: other.clone() }),
        NetReply::Denied(_)
    ));
    // A bodied request without an initiator is the embedder's trusted path: never available to a renderer.
    assert!(matches!(
        probe(NetReq::Request {
            method: "POST".into(),
            url: mine.clone(),
            headers: vec![],
            body: vec![],
            initiator: None
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::CorsPreflight {
            page_origin: other.clone(),
            url: mine.clone(),
            method: "PUT".into(),
            headers: vec![]
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::StreamOpen {
            kind: manuk_net::transport::StreamKind::Page,
            method: "GET".into(),
            url: mine.clone(),
            headers: vec![],
            body: vec![],
            initiator: other.clone()
        }),
        NetReply::Denied(_)
    ));
    assert!(r.denied.len() >= 6, "{:?}", r.denied);
}

#[test]
fn routing_one_entry_point_around_the_seam_turns_the_sandboxed_load_red() {
    let port = serve();
    let url = format!("http://127.0.0.3:{port}/");
    // fetch_from is how page.rs fetches the stylesheet and script; with it bypassed the sandboxed renderer tries its own socket.
    let mut r = Renderer::spawn_with(&exe(), "127.0.0.3", &["--bypass-seam=fetch_from"]).unwrap();
    match r.call(&Down::Navigate { url: url.clone() }, &mut NetFetcher) {
        Ok(Up::Loaded { title, .. }) => {
            println!("SEAM_MUTATION\tloaded-without-script {title:?}");
            assert!(
                !title.starts_with("scripted "),
                "bypassed entry point still delivered the script: {title:?}"
            )
        }
        Ok(Up::Failed { .. }) | Err(RendererError::Dead { .. }) => println!("SEAM_MUTATION\tred"),
        o => panic!("{o:?}"),
    }
    // Control: the same renderer without the bypass loads it.
    let mut ok = Renderer::spawn(&exe(), "127.0.0.3").unwrap();
    let Ok(Up::Loaded { title, .. }) = ok.call(&Down::Navigate { url }, &mut NetFetcher) else {
        panic!("control failed")
    };
    assert!(title.starts_with("scripted "));
}
