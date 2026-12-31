//! FL.H2.g.a gate: a sandboxed tab's subresource fetches overlap. Five scripts, each held 1 s by the server, load in
//! about one second, and the broker does not call the renderer hung while it is the one waiting on the network.
//! Red: a broker that serves one request at a time (the second load, through a fetcher without `net_concurrent`).
use manuk_isolation::proto::{Down, TabReply, TabReq, Up};
use manuk_isolation::{FetchMeta, Fetcher, NetFetcher, Renderer};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `NetFetcher` as it was: every request served on the broker's thread.
struct Serial;
impl Fetcher for Serial {
    fn net(&mut self, req: manuk_net::transport::NetReq) -> manuk_net::transport::NetReply {
        NetFetcher.net(req)
    }
    fn fetch(&mut self, url: &str) -> Result<(u16, Vec<u8>), String> {
        NetFetcher.fetch(url)
    }
    fn fetch_meta(&mut self, url: &str) -> Result<FetchMeta, String> {
        NetFetcher.fetch_meta(url)
    }
}

/// The page on `/`, five scripts on `/sN.js` held one second each. Returns the port and the peak number of scripts
/// the server was holding at once.
fn serve() -> (u16, Arc<AtomicUsize>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (now, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let top = peak.clone();
    std::thread::spawn(move || {
        for sock in l.incoming() {
            let Ok(mut sock) = sock else { continue };
            let (now, peak) = (now.clone(), peak.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n])
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                let (kind, body) = if let Some(i) =
                    path.strip_prefix("/s").and_then(|p| p.split(".js").next())
                {
                    peak.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_secs(1));
                    now.fetch_sub(1, Ordering::SeqCst);
                    (
                        "text/javascript",
                        format!("window.ran=(window.ran||'')+'{i}'"),
                    )
                } else {
                    let scripts: String = (1..=5)
                        .map(|i| format!("<script src=/s{i}.js></script>"))
                        .collect();
                    (
                        "text/html",
                        format!("<title>t</title><body onload=\"document.title=window.ran\"><p>x</p>{scripts}"),
                    )
                };
                let _ = write!(
                    sock,
                    "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    (port, top)
}

/// Load `/` in a fresh renderer: (title, time, scripts held at once).
fn load(fetcher: &mut dyn Fetcher, deadline: Duration) -> (String, Duration, usize) {
    let (port, peak) = serve();
    let base = format!("http://127.0.0.1:{port}");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"));
    let site = manuk_isolation::site_of(&base).unwrap();
    let mut r = Renderer::spawn_with(&exe, &site, &[]).unwrap();
    // Start-up is not part of the load.
    r.call(&Down::Ping, fetcher).unwrap();
    r.set_deadline(Some(deadline));
    let req = Down::Tab(TabReq::Load {
        url: format!("{base}/"),
        w: 320,
        h: 240,
        post: None,
    });
    let t = Instant::now();
    let reply = r.call(&req, fetcher).unwrap();
    let took = t.elapsed();
    let Up::Tab(TabReply::Loaded { title, .. }) = reply else {
        panic!("{reply:?}")
    };
    (title, took, peak.load(Ordering::SeqCst))
}

#[test]
fn five_held_scripts_load_together() {
    let (title, took, peak) = load(&mut NetFetcher, Duration::from_secs(30));
    eprintln!("concurrent: {took:?}, {peak} at once");
    assert_eq!(title, "12345", "every script ran, in document order");
    assert_eq!(peak, 5, "the five requests did not overlap");
    assert!(took < Duration::from_millis(2500), "load took {took:?}");

    let (title, took, peak) = load(&mut Serial, Duration::from_secs(30));
    eprintln!("serial: {took:?}, {peak} at once");
    assert_eq!((title.as_str(), peak), ("12345", 1));
    assert!(
        took >= Duration::from_secs(5),
        "the control is not red: {took:?}"
    );

    // A silence deadline shorter than the fetches: the renderer is waiting on us, so it is not hung.
    let (title, ..) = load(&mut NetFetcher, Duration::from_millis(700));
    assert_eq!(title, "12345");
}
