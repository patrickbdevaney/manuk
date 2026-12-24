//! W7.S6.a.a.a gate: the rest of the seam. In a sandboxed renderer (Landlock + seccomp, no socket, no filesystem) a page
//! sets `document.cookie`, opens a WebSocket, uses `localStorage` and IndexedDB — and the *broker's* jar and store hold
//! the results. Mutation: routing any one of them around the seam (`--bypass-seam=<entry>`) turns the page red.
use futures_util::{SinkExt, StreamExt};
use manuk_isolation::proto::{AgentReply, AgentReq, Down, Up};
use manuk_isolation::{NetFetcher, Renderer};
use manuk_net::transport::{NetReply, NetReq};
use std::io::{Read, Write};
use std::path::PathBuf;
use tokio_tungstenite::tungstenite::protocol::Message as TMessage;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

/// One port serves both: plain HTTP for the page, and a WebSocket echo on /ws (distinguished by the Upgrade header).
fn serve(tag: &str) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let tag = tag.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            l.set_nonblocking(true).unwrap();
            let l = tokio::net::TcpListener::from_std(l).unwrap();
            loop {
                let Ok((sock, _)) = l.accept().await else { continue };
                let tag = tag.clone();
                tokio::spawn(async move {
                    let mut peek = [0u8; 2048];
                    let n = sock.peek(&mut peek).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&peek[..n]).to_ascii_lowercase();
                    if head.contains("upgrade: websocket") {
                        let Ok(mut ws) = tokio_tungstenite::accept_async(sock).await else { return };
                        while let Some(Ok(m)) = ws.next().await {
                            if let TMessage::Text(t) = m {
                                let _ = ws.send(TMessage::Text(format!("echo:{t}"))).await;
                            }
                        }
                        return;
                    }
                    let mut sock = sock.into_std().unwrap();
                    sock.set_nonblocking(false).unwrap();
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf);
                    let body = format!(
                        "<html><head><title>start</title></head><body><h1>state {tag}</h1><script>\
                         document.cookie='sid-{tag}=abc123; path=/';\
                         var r={{}};\
                         r.cookie=document.cookie;\
                         localStorage.setItem('k-{tag}','v-{tag}');r.ls=localStorage.getItem('k-{tag}');\
                         var ws=new WebSocket('ws://'+location.host+'/ws');\
                         ws.onopen=function(){{ws.send('hi')}};\
                         ws.onmessage=function(e){{r.ws=e.data;document.title=JSON.stringify(r);}};\
                         document.title=JSON.stringify(r);\
                         </script></body></html>"
                    );
                    let _ = write!(
                        sock,
                        "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
    });
    port
}

/// Navigate a sandboxed renderer to `url` (settling the WebSocket) and return the page's title.
fn title_of(extra: &[&str], url: &str) -> (String, Renderer) {
    try_title_of(extra, url).expect("renderer died")
}

/// As `title_of`, but a renderer the sandbox killed (SIGSYS: it tried a local syscall instead of the seam) is `Err`.
fn try_title_of(extra: &[&str], url: &str) -> Result<(String, Renderer), String> {
    let site = manuk_isolation::site_of(url).unwrap();
    let mut r = Renderer::spawn_with(&exe(), &site, extra).unwrap();
    for q in [AgentReq::Navigate { url: url.into() }, AgentReq::Settle] {
        r.call(&Down::Agent(q), &mut NetFetcher)
            .map_err(|e| format!("{e:?}"))?;
    }
    let up = r
        .call(
            &Down::Agent(AgentReq::Eval {
                js: "document.title".into(),
            }),
            &mut NetFetcher,
        )
        .map_err(|e| format!("{e:?}"))?;
    match up {
        Up::Agent(AgentReply::Value { value }) => Ok((value, r)),
        o => panic!("{o:?}"),
    }
}

#[test]
fn sandboxed_page_uses_cookie_websocket_and_localstorage_through_the_broker() {
    let port = serve("ok");
    let url = format!("http://127.0.0.1:{port}/");
    let (title, mut r) = title_of(&[], &url);
    println!("SEAM_STATE\ttitle={title}");
    assert!(
        title.contains("sid-ok=abc123"),
        "cookie not readable: {title}"
    );
    assert!(title.contains("v-ok"), "localStorage not usable: {title}");
    assert!(title.contains("echo:hi"), "websocket echo missing: {title}");
    // The broker (this process) holds the state: the renderer has no jar or profile of its own.
    let jar = manuk_net::document_cookie(&url);
    assert!(jar.contains("sid-ok=abc123"), "broker jar: {jar:?}");
    let origin = manuk_net::webstorage::origin_of(&url).unwrap();
    assert_eq!(
        manuk_net::webstorage::get(manuk_net::webstorage::Area::Local, &origin, "k-ok").as_deref(),
        Some("v-ok")
    );
    // A renderer may not touch another site's jar, storage or sockets (I6).
    let other = format!("http://127.0.0.2:{port}/");
    let mut probe = |req: NetReq| match r.call(&Down::NetProbe { req }, &mut NetFetcher).unwrap() {
        Up::NetResult(x) => x,
        o => panic!("{o:?}"),
    };
    assert!(matches!(
        probe(NetReq::CookieGet { url: url.clone() }),
        NetReply::Text(Some(_))
    ));
    // IndexedDB / CacheStorage run in the broker too: an own-origin op returns the store's JSON.
    let me = manuk_net::webstorage::origin_of(&url).unwrap();
    for kind in [
        manuk_net::transport::StoreKind::Idb,
        manuk_net::transport::StoreKind::Caches,
    ] {
        let req = if kind == manuk_net::transport::StoreKind::Idb {
            r#"{"op":"databases"}"#
        } else {
            r#"{"op":"names"}"#
        };
        assert!(
            matches!(probe(NetReq::Store { kind, origin: me.clone(), req: req.into() }), NetReply::Text(Some(ref s)) if s.starts_with('[')),
            "{kind:?}"
        );
    }
    assert!(matches!(
        probe(NetReq::CookieGet { url: other.clone() }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::CookieSet {
            url: other.clone(),
            assignment: "x=1".into()
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::WebStore {
            op: "get".into(),
            origin: manuk_net::webstorage::origin_of(&other).unwrap(),
            key: "k".into(),
            value: String::new()
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::Store {
            kind: manuk_net::transport::StoreKind::Idb,
            origin: manuk_net::webstorage::origin_of(&other).unwrap(),
            req: "{}".into()
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::WsConnect {
            url: format!("ws://127.0.0.1:{port}/ws"),
            protocols: vec![],
            page_origin: other.clone()
        }),
        NetReply::Denied(_)
    ));
    assert!(matches!(
        probe(NetReq::WsSend {
            id: 9999,
            data: vec![],
            binary: false
        }),
        NetReply::Denied(_)
    ));
}

#[test]
fn routing_cookie_websocket_or_localstorage_around_the_seam_turns_the_page_red() {
    use manuk_net::webstorage::{get, origin_of, Area};
    for entry in ["document_cookie", "websocket", "webstorage"] {
        let port = serve("mut");
        let url = format!("http://127.0.0.1:{port}/");
        let flag = format!("--bypass-seam={entry}");
        // Routing localStorage around the seam makes the renderer open the profile itself; the sandbox kills it
        // (SIGSYS). That is the page going red, so a dead renderer counts for `webstorage` only.
        let (title, _r) = match try_title_of(&[flag.as_str()], &url) {
            Ok(x) => x,
            Err(e) if entry == "webstorage" && e.contains("signal: Some(31)") => {
                println!("SEAM_STATE_MUTATION\t{entry}\trenderer killed by the sandbox: {e}");
                assert!(
                    get(Area::Local, &origin_of(&url).unwrap(), "k-mut").is_none(),
                    "bypassed localStorage still reached the broker store"
                );
                assert!(manuk_net::document_cookie(&url).contains("sid-mut=abc123"));
                continue;
            }
            Err(e) => panic!("{entry}: {e}"),
        };
        println!("SEAM_STATE_MUTATION\t{entry}\ttitle={title}");
        let jar_has = manuk_net::document_cookie(&url).contains("sid-mut=abc123");
        let ls_has = get(Area::Local, &origin_of(&url).unwrap(), "k-mut").is_some();
        let ws_ok = title.contains("echo:hi");
        match entry {
            "document_cookie" => assert!(!jar_has, "bypassed cookie still reached the broker jar"),
            "webstorage" => assert!(
                !ls_has,
                "bypassed localStorage still reached the broker store"
            ),
            _ => assert!(!ws_ok, "bypassed websocket still echoed: {title}"),
        }
        // The other two are untouched by this bypass (the mutation is specific, not a blanket break).
        if entry != "document_cookie" {
            assert!(jar_has, "{entry}: cookie should still reach the broker");
        }
        if entry != "webstorage" {
            assert!(
                ls_has,
                "{entry}: localStorage should still reach the broker"
            );
        }
        if entry != "websocket" {
            assert!(ws_ok, "{entry}: websocket should still work: {title}");
        }
    }
}
