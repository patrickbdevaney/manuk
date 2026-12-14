//! W7.S6.a.a.a.a gate: the streaming, probing, downloading and image fetches of a sandboxed renderer (Landlock +
//! seccomp, no socket, no filesystem) all cross the broker socket, the broker's log names each, and the renderer stays
//! alive. Mutation: routing any one of them around the seam (`--bypass-seam=<entry>`) turns that feature red.
use manuk_isolation::proto::{AgentReply, AgentReq, Down, TabReply, TabReq, Up};
use manuk_isolation::{NetFetcher, Renderer};
use manuk_net::transport::{NetReply, NetReq, StreamEvent, StreamKind};
use std::io::{Read, Write};
use std::path::PathBuf;

/// A 40x30 red PNG.
const PNG: [u8; 100] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x1e, 0x08, 0x02, 0x00, 0x00, 0x00, 0xd1, 0xbf, 0xcb,
    0x8a, 0x00, 0x00, 0x00, 0x2b, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0xed, 0xcd, 0x31, 0x0d, 0x00,
    0x00, 0x08, 0x03, 0xb0, 0x49, 0x98, 0x7f, 0x45, 0xc8, 0x42, 0x06, 0x1c, 0x4d, 0xfa, 0x37, 0xd3,
    0x9e, 0x88, 0x58, 0x2c, 0x16, 0x8b, 0xc5, 0x62, 0xb1, 0x58, 0x2c, 0x16, 0x8b, 0xff, 0xc6, 0x0b,
    0x65, 0x3b, 0x3f, 0xbd, 0x8b, 0x63, 0x12, 0x38, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];
/// How long the server holds back the second half of `/stream`.
const HOLD_MS: u64 = 1200;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

/// The broker (this process) owns the download directory; the renderer cannot write at all.
fn download_dir() -> PathBuf {
    static D: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    D.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("manuk-seam-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::env::set_var("MANUK_DOWNLOAD_DIR", &d);
        d
    })
    .clone()
}

fn serve() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for sock in l.incoming() {
            let Ok(mut sock) = sock else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = req.split_whitespace().nth(1).unwrap_or("/");
                let (path, name) = path.split_once("?n=").unwrap_or((path, "file.bin"));
                let disposition =
                    format!("content-disposition: attachment; filename=\"{name}\"\r\n");
                let link = format!(
                    "<html><head><title>dl</title></head><body style=\"margin:0\"><a href=\"/file.bin?n={name}\" style=\"display:block;height:80px\">get it</a></body></html>"
                );
                if path == "/stream" {
                    let a = "<html><head><title>streamed</title></head><body><p>head</p>";
                    let b = "<p>tail</p></body></html>";
                    let _ = write!(
                        sock,
                        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncache-control: no-store\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n{:x}\r\n{a}\r\n",
                        a.len()
                    );
                    let _ = sock.flush();
                    std::thread::sleep(std::time::Duration::from_millis(HOLD_MS));
                    let _ = write!(sock, "{:x}\r\n{b}\r\n0\r\n\r\n", b.len());
                    return;
                }
                let (ctype, extra, body): (&str, &str, Vec<u8>) = match path {
                    "/img.html" => (
                        "text/html",
                        "",
                        b"<html><head><title>img</title></head><body><img src=\"/a.png\"><script>var loaded=1</script></body></html>"
                            .to_vec(),
                    ),
                    "/fs.html" => (
                        "text/html",
                        "",
                        b"<html><head><title>start</title></head><body><script>fetch('/data').then(function(r){return r.body.getReader().read()}).then(function(c){document.title='read:'+c.value.length},function(e){document.title='err:'+e})</script></body></html>"
                            .to_vec(),
                    ),
                    "/data" => ("text/plain", "", b"0123456789".to_vec()),
                    "/a.png" => ("image/png", "", PNG.to_vec()),
                    "/dl.html" => ("text/html", "", link.into_bytes()),
                    "/file.bin" => (
                        "application/octet-stream",
                        &disposition,
                        b"downloaded-bytes".to_vec(),
                    ),
                    "/secret.html" => ("text/html", "", b"<html>secret</html>".to_vec()),
                    _ => ("text/plain", "", b"?".to_vec()),
                };
                let _ = write!(
                    sock,
                    "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncache-control: no-store\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(&body);
            });
        }
    });
    port
}

fn spawn(url: &str, extra: &[&str]) -> Renderer {
    download_dir();
    let site = manuk_isolation::site_of(url).unwrap();
    Renderer::spawn_with(&exe(), &site, extra).unwrap()
}

fn served(r: &Renderer, kind: &str, path: &str) -> bool {
    r.served
        .iter()
        .any(|l| l.starts_with(&format!("{kind} http://")) && l.ends_with(path))
}

/// `fetch`-style streaming then the streaming document loader, both inside the sandbox.
fn stream_probe(port: u16, extra: &[&str]) -> (Up, Renderer) {
    let url = format!("http://127.0.0.1:{port}/stream");
    let mut r = spawn(&url, extra);
    let up = r.call(&Down::StreamProbe { url }, &mut NetFetcher).unwrap();
    (up, r)
}

fn agent(r: &mut Renderer, q: AgentReq) -> Result<AgentReply, String> {
    match r.call(&Down::Agent(q), &mut NetFetcher) {
        Ok(Up::Agent(x)) => Ok(x),
        o => Err(format!("{o:?}")),
    }
}

/// Load the `<img>` page and read the image's laid-out width as the page sees it (lean never decodes the pixels, so
/// `naturalWidth` stays 0 there; the probed size is what layout uses).
fn image_width(port: u16, extra: &[&str]) -> (String, Renderer) {
    let url = format!("http://127.0.0.1:{port}/img.html");
    let mut r = spawn(&url, extra);
    agent(&mut r, AgentReq::Navigate { url }).unwrap();
    agent(&mut r, AgentReq::Settle).unwrap();
    let w = match agent(
        &mut r,
        AgentReq::Eval {
            js: "String(document.querySelector('img').getBoundingClientRect().width)".into(),
        },
    )
    .unwrap()
    {
        AgentReply::Value { value } => value,
        o => panic!("{o:?}"),
    };
    (w, r)
}

fn tab(r: &mut Renderer, q: TabReq) -> TabReply {
    match r.call(&Down::Tab(q), &mut NetFetcher).unwrap() {
        Up::Tab(t) => t,
        o => panic!("{o:?}"),
    }
}

fn load(url: String) -> TabReq {
    TabReq::Load {
        url,
        w: 320,
        h: 240,
        post: None,
    }
}

/// A GUI tab: open the page with the download link, click it, and load what the click asked for (as the shell does).
fn click_download(port: u16, name: &str, extra: &[&str]) -> (TabReply, Renderer) {
    let url = format!("http://127.0.0.1:{port}/dl.html?n={name}");
    let mut r = spawn(&url, extra);
    let opened = tab(&mut r, load(url));
    if !matches!(opened, TabReply::Loaded { .. }) {
        return (opened, r);
    }
    let TabReply::Clicked {
        navigate: Some(href),
        ..
    } = tab(&mut r, TabReq::Click { x: 20.0, y: 40.0 })
    else {
        panic!("the click did not hit the link");
    };
    (tab(&mut r, load(href)), r)
}

#[test]
fn sandboxed_streaming_probe_download_and_image_fetches_cross_the_broker() {
    let port = serve();

    // fetch streaming (request_streaming) + the streaming document loader (fetch_streaming).
    let (up, mut r) = stream_probe(port, &[]);
    match &up {
        Up::Streamed {
            status,
            first_chunk_ms,
            total_ms,
            body,
            page_title,
        } => {
            println!(
                "SEAM_FETCH\tstream status={status} first_chunk_ms={first_chunk_ms} total_ms={total_ms} title={page_title}"
            );
            assert_eq!(*status, 200);
            assert!(String::from_utf8_lossy(body).contains("<p>tail</p>"));
            assert_eq!(page_title, "streamed");
            // Incremental: the first chunk reached the renderer while the server still held the rest.
            assert!(
                *total_ms >= HOLD_MS && first_chunk_ms + HOLD_MS / 2 < *total_ms,
                "not incremental: first {first_chunk_ms} total {total_ms}"
            );
        }
        o => panic!("{o:?}"),
    }
    assert!(served(&r, "stream_request", "/stream"), "{:?}", r.served);
    assert!(served(&r, "stream_document", "/stream"), "{:?}", r.served);
    assert!(r.try_dead().is_none(), "renderer died");

    // The page's own `fetch()` with a body reader.
    let url = format!("http://127.0.0.1:{port}/fs.html");
    let mut r = spawn(&url, &[]);
    agent(&mut r, AgentReq::Navigate { url }).unwrap();
    agent(&mut r, AgentReq::Settle).unwrap();
    let title = agent(
        &mut r,
        AgentReq::Eval {
            js: "document.title".into(),
        },
    )
    .unwrap();
    println!("SEAM_FETCH\tpage fetch title={title:?} log={:?}", r.served);
    assert!(
        matches!(&title, AgentReply::Value { value } if value == "read:10"),
        "{title:?}"
    );
    assert!(
        r.served.iter().any(|l| l.ends_with("/data")),
        "{:?}",
        r.served
    );

    // <img>.
    let (w, mut r) = image_width(port, &[]);
    println!("SEAM_FETCH\timg width={w} log={:?}", r.served);
    assert_eq!(w, "40");
    assert!(served(&r, "fetch", "/a.png"), "{:?}", r.served);
    assert!(r.try_dead().is_none(), "renderer died");

    // Media prefix probe: the lean profile sizes the image from a Range request.
    let (w, mut r) = image_width(port, &["--lean"]);
    println!("SEAM_FETCH\tlean width={w} log={:?}", r.served);
    assert_eq!(w, "40");
    assert!(served(&r, "prefix", "/a.png"), "{:?}", r.served);
    assert!(!served(&r, "fetch", "/a.png"), "{:?}", r.served);
    assert!(r.try_dead().is_none(), "renderer died");

    // Download link: the broker writes the file.
    let (reply, mut r) = click_download(port, "file.bin", &[]);
    println!("SEAM_FETCH\tdownload={reply:?} log={:?}", r.served);
    let TabReply::Downloaded { path, bytes, .. } = reply else {
        panic!("expected a download: {reply:?}");
    };
    assert_eq!(bytes, 16);
    assert!(PathBuf::from(&path).starts_with(download_dir()), "{path}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "downloaded-bytes");
    assert!(
        served(&r, "document_or_download", "/file.bin?n=file.bin"),
        "{:?}",
        r.served
    );
    assert!(r.try_dead().is_none(), "renderer died");

    // The new request kinds keep the site rule (I6).
    let other = format!("http://localhost:{port}/secret.html");
    let mut probe = |req: NetReq| match r.call(&Down::NetProbe { req }, &mut NetFetcher).unwrap() {
        Up::NetResult(x) => x,
        o => panic!("{o:?}"),
    };
    let open = |kind, url: &str, initiator: &str| NetReq::StreamOpen {
        kind,
        method: "GET".into(),
        url: url.into(),
        headers: vec![],
        body: vec![],
        initiator: initiator.into(),
    };
    for req in [
        NetReq::DocumentOrDownload { url: other.clone() },
        NetReq::Prefix {
            url: other.clone(),
            max: 10,
            initiator: other.clone(),
        },
        open(StreamKind::Document, &other, ""),
        open(StreamKind::Page, &other, &other),
        NetReq::StreamRecv {
            id: 9999,
            wait_ms: 1,
        },
        NetReq::StreamClose { id: 9999 },
    ] {
        assert!(
            matches!(probe(req.clone()), NetReply::Denied(_)),
            "not denied: {req:?}"
        );
    }
    // ORB holds on a streamed response too: a cross-site HTML body is withheld before its head is released.
    let mine = format!("http://127.0.0.1:{port}/");
    let NetReply::StreamId(id) = probe(open(StreamKind::Page, &other, &mine)) else {
        panic!("cross-site subresource stream did not open");
    };
    let verdict = loop {
        match probe(NetReq::StreamRecv { id, wait_ms: 200 }) {
            NetReply::Stream(StreamEvent::Idle) => {}
            x => break x,
        }
    };
    assert!(
        matches!(&verdict, NetReply::Denied(e) if e == "ORB"),
        "{verdict:?}"
    );
}

#[test]
fn bypassing_the_seam_turns_exactly_that_feature_red() {
    let port = serve();
    for entry in ["request_streaming", "fetch_streaming"] {
        let flag = format!("--bypass-seam={entry}");
        let (up, _r) = stream_probe(port, &[flag.as_str()]);
        println!("SEAM_FETCH_MUTATION\t{entry}\t{up:?}");
        assert!(
            matches!(&up, Up::Failed { error } if error.starts_with(entry)),
            "{entry}: {up:?}"
        );
    }
    let (w, r) = image_width(port, &["--bypass-seam=fetch_from"]);
    println!("SEAM_FETCH_MUTATION\tfetch_from\timg width={w}");
    assert_ne!(w, "40", "bypassed image fetch still loaded");
    assert!(!served(&r, "fetch", "/a.png"));
    let (w, r) = image_width(port, &["--lean", "--bypass-seam=fetch_prefix"]);
    println!("SEAM_FETCH_MUTATION\tfetch_prefix\timg width={w}");
    // The probe is gone (the engine falls back to fetching the whole image, which is what the probe exists to avoid).
    assert!(!served(&r, "prefix", "/a.png"), "{:?}", r.served);
    assert!(served(&r, "fetch", "/a.png"), "{:?}", r.served);

    let (reply, r) = click_download(
        port,
        "mutated.bin",
        &["--bypass-seam=fetch_document_or_download"],
    );
    println!("SEAM_FETCH_MUTATION\tfetch_document_or_download\t{reply:?}");
    assert!(matches!(reply, TabReply::Err { .. }), "{reply:?}");
    assert!(r.served.is_empty(), "{:?}", r.served);
    assert!(!download_dir().join("mutated.bin").exists());
}
