//! W7.S6.a.a — the transport seam. A sandboxed renderer has no socket, so every request the engine makes through
//! the entry points below (`fetch_from`/`fetch`, `fetch_document`, `post_document`, `request_from`/`request`,
//! `cors_preflight`, `request_streaming`) is, when a [`Transport`] is installed, turned into a [`NetReq`], carried to
//! the broker, and answered with a [`NetReply`]. The broker process installs nothing and runs [`dispatch`], which
//! calls the real network code — so cookies, the HTTP cache and the CORS ledger live in exactly one process.
use crate::{HttpVersion, Response};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

/// What a renderer asks of the network. The broker re-validates every field (I6).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum NetReq {
    FetchFrom {
        url: String,
        initiator: Option<String>,
    },
    FetchDocument {
        url: String,
    },
    PostDocument {
        url: String,
        content_type: String,
        body: Vec<u8>,
        initiator: Option<String>,
    },
    Request {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        initiator: Option<String>,
    },
    CorsPreflight {
        page_origin: String,
        url: String,
        method: String,
        headers: Vec<(String, String)>,
    },
    /// `initiator` is the page making the request (a streaming request has no cookie scope of its own).
    Streaming {
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        initiator: String,
    },
    /// `document.cookie` getter / setter: the jar is the broker's.
    CookieGet {
        url: String,
    },
    CookieSet {
        url: String,
        assignment: String,
    },
    /// `localStorage` (`sessionStorage` is per-renderer memory and never crosses).
    WebStore {
        op: String,
        origin: String,
        key: String,
        value: String,
    },
    /// IndexedDB / CacheStorage: the page's op JSON, run against the broker's one store.
    Store {
        kind: StoreKind,
        origin: String,
        req: String,
    },
    WsConnect {
        url: String,
        protocols: Vec<String>,
        page_origin: String,
    },
    WsSend {
        id: u64,
        data: Vec<u8>,
        binary: bool,
    },
    /// Wait up to `wait_ms` for the next frame (the renderer polls; its one socket is never held for long).
    WsRecv {
        id: u64,
        wait_ms: u32,
    },
    WsClose {
        id: u64,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum StoreKind {
    Idb,
    Caches,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum WsReply {
    Opened { id: u64, protocol: String },
    Text(String),
    Binary(Vec<u8>),
    Idle,
    Closed,
    Ok,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct WireResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub final_url: String,
    pub http_version: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum NetReply {
    Response(WireResponse),
    Preflight(bool),
    Err(String),
    /// A string-or-null answer (`document.cookie`, a storage op).
    Text(Option<String>),
    Bool(bool),
    Ws(WsReply),
    /// The broker refused the request (initiator not this renderer's site, ORB, …).
    Denied(String),
}

fn ver_code(v: HttpVersion) -> u8 {
    match v {
        HttpVersion::Http09 => 0,
        HttpVersion::Http10 => 1,
        HttpVersion::Http11 => 2,
        HttpVersion::Http2 => 3,
        HttpVersion::Http3 => 4,
        HttpVersion::Other => 5,
    }
}
fn ver_of(c: u8) -> HttpVersion {
    match c {
        0 => HttpVersion::Http09,
        1 => HttpVersion::Http10,
        2 => HttpVersion::Http11,
        3 => HttpVersion::Http2,
        4 => HttpVersion::Http3,
        _ => HttpVersion::Other,
    }
}

impl WireResponse {
    pub fn from_response(r: &Response) -> Self {
        WireResponse {
            status: r.status,
            headers: r.headers.clone(),
            body: r.body.to_vec(),
            final_url: r.final_url.to_string(),
            http_version: ver_code(r.http_version),
        }
    }
    pub fn into_response(self) -> anyhow::Result<Response> {
        Ok(Response {
            status: self.status,
            headers: self.headers,
            body: Bytes::from(self.body),
            final_url: url::Url::parse(&self.final_url)?,
            http_version: ver_of(self.http_version),
        })
    }
}

/// How a renderer reaches the broker. Blocking: the renderer's one socket is the whole channel.
pub trait Transport: Send + Sync {
    fn call(&self, req: NetReq) -> NetReply;
}

static TRANSPORT: OnceLock<Arc<dyn Transport>> = OnceLock::new();

/// Install the process-wide transport (renderer only). Once; later calls are ignored.
pub fn install(t: Arc<dyn Transport>) {
    let _ = TRANSPORT.set(t);
}

/// Gate-only mutation: name an entry point that must skip the seam (so the sandboxed load can be shown to go red).
static BYPASS: OnceLock<String> = OnceLock::new();
pub fn bypass_for_gate(entry: &str) {
    let _ = BYPASS.set(entry.to_string());
}

/// The transport for entry point `entry`, if one is installed and `entry` is not bypassed.
pub fn active_for(entry: &str) -> Option<&'static Arc<dyn Transport>> {
    if BYPASS.get().is_some_and(|b| b == entry) {
        return None;
    }
    TRANSPORT.get()
}

/// Turn a reply into the `Result<Response>` the entry points return.
pub(crate) fn response_of(r: NetReply) -> anyhow::Result<Response> {
    match r {
        NetReply::Response(w) => w.into_response(),
        NetReply::Err(e) => anyhow::bail!("{e}"),
        NetReply::Denied(e) => anyhow::bail!("broker denied: {e}"),
        _ => anyhow::bail!("broker protocol: unexpected reply kind"),
    }
}

/// IndexedDB / CacheStorage op for the page at `origin`: over the seam in a renderer, against the local store otherwise.
pub fn storage_op(kind: StoreKind, origin: &str, req: &str) -> Option<String> {
    if let Some(t) = active_for("storage") {
        return match t.call(NetReq::Store {
            kind,
            origin: origin.into(),
            req: req.into(),
        }) {
            NetReply::Text(o) => o,
            _ => None,
        };
    }
    run_store(kind, origin, req)
}

fn run_store(kind: StoreKind, origin: &str, req: &str) -> Option<String> {
    match kind {
        StoreKind::Idb => crate::idb::handle(origin, req),
        StoreKind::Caches => crate::cachestorage::handle(origin, req),
    }
}

/// One `localStorage` op (`get set remove clear keys`) as the JS seam wants it back: `None` = null, else the string
/// (`set` answers "true"/"false"; `keys` a JSON array; `remove`/`clear` "").
pub fn local_storage_op(op: &str, origin: &str, key: &str, value: &str) -> Option<String> {
    if let Some(t) = active_for("webstorage") {
        return match t.call(NetReq::WebStore {
            op: op.into(),
            origin: origin.into(),
            key: key.into(),
            value: value.into(),
        }) {
            NetReply::Text(o) => o,
            _ => None,
        };
    }
    run_web_store(op, origin, key, value)
}

fn run_web_store(op: &str, origin: &str, key: &str, value: &str) -> Option<String> {
    use crate::webstorage as w;
    let a = w::Area::Local;
    match op {
        "get" => w::get(a, origin, key),
        "set" => Some(w::set(a, origin, key, value).to_string()),
        "remove" => {
            w::remove(a, origin, key);
            Some(String::new())
        }
        "clear" => {
            w::clear(a, origin);
            Some(String::new())
        }
        "keys" => Some(serde_json::to_string(&w::keys(a, origin)).unwrap_or_else(|_| "[]".into())),
        _ => None,
    }
}

struct WsTable {
    next: u64,
    conns: std::collections::HashMap<u64, Arc<tokio::sync::Mutex<crate::websocket::WebSocketConn>>>,
}
fn ws_table() -> &'static std::sync::Mutex<WsTable> {
    static T: OnceLock<std::sync::Mutex<WsTable>> = OnceLock::new();
    T.get_or_init(|| {
        std::sync::Mutex::new(WsTable {
            next: 1,
            conns: Default::default(),
        })
    })
}
fn ws_get(id: u64) -> Option<Arc<tokio::sync::Mutex<crate::websocket::WebSocketConn>>> {
    ws_table().lock().ok()?.conns.get(&id).cloned()
}

/// Broker side: perform `req` with the real network stack (no transport may be installed in this process).
pub async fn dispatch(req: NetReq) -> NetReply {
    fn ok(r: anyhow::Result<Response>) -> NetReply {
        match r {
            Ok(r) => NetReply::Response(WireResponse::from_response(&r)),
            Err(e) => NetReply::Err(format!("{e:#}")),
        }
    }
    fn hdrs(h: &[(String, String)]) -> Vec<(&str, &str)> {
        h.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }
    use crate::websocket::{WebSocketConn, WsMessage};
    match req {
        NetReq::CookieGet { url } => NetReply::Text(Some(crate::document_cookie(&url))),
        NetReq::CookieSet { url, assignment } => {
            NetReply::Bool(crate::set_document_cookie(&url, &assignment))
        }
        NetReq::WebStore {
            op,
            origin,
            key,
            value,
        } => NetReply::Text(run_web_store(&op, &origin, &key, &value)),
        NetReq::Store { kind, origin, req } => NetReply::Text(run_store(kind, &origin, &req)),
        NetReq::WsConnect {
            url,
            protocols,
            page_origin,
        } => {
            match WebSocketConn::connect_from(&url, &protocols, Some(page_origin.as_str())).await {
                Ok(c) => {
                    let protocol = c.protocol().to_string();
                    let mut t = ws_table().lock().unwrap();
                    let id = t.next;
                    t.next += 1;
                    t.conns.insert(id, Arc::new(tokio::sync::Mutex::new(c)));
                    NetReply::Ws(WsReply::Opened { id, protocol })
                }
                Err(e) => NetReply::Err(format!("{e:#}")),
            }
        }
        NetReq::WsSend { id, data, binary } => {
            let Some(c) = ws_get(id) else {
                return NetReply::Ws(WsReply::Closed);
            };
            let m = if binary {
                WsMessage::Binary(data)
            } else {
                WsMessage::Text(String::from_utf8_lossy(&data).into_owned())
            };
            let r = c.lock().await.send(m).await;
            match r {
                Ok(()) => NetReply::Ws(WsReply::Ok),
                Err(e) => NetReply::Err(format!("{e:#}")),
            }
        }
        NetReq::WsRecv { id, wait_ms } => {
            let Some(c) = ws_get(id) else {
                return NetReply::Ws(WsReply::Closed);
            };
            let wait = std::time::Duration::from_millis(wait_ms.min(200) as u64);
            let got = tokio::time::timeout(wait, async { c.lock().await.recv().await }).await;
            match got {
                Err(_) => NetReply::Ws(WsReply::Idle),
                Ok(Ok(Some(WsMessage::Text(t)))) => NetReply::Ws(WsReply::Text(t)),
                Ok(Ok(Some(WsMessage::Binary(b)))) => NetReply::Ws(WsReply::Binary(b)),
                Ok(Ok(None)) => {
                    ws_table().lock().unwrap().conns.remove(&id);
                    NetReply::Ws(WsReply::Closed)
                }
                Ok(Err(e)) => {
                    ws_table().lock().unwrap().conns.remove(&id);
                    NetReply::Err(format!("{e:#}"))
                }
            }
        }
        NetReq::WsClose { id } => {
            let c = ws_table().lock().unwrap().conns.remove(&id);
            if let Some(c) = c {
                let _ = c.lock().await.close().await;
            }
            NetReply::Ws(WsReply::Ok)
        }
        NetReq::FetchFrom { url, initiator } => {
            ok(crate::fetch_from(&url, initiator.as_deref()).await)
        }
        NetReq::FetchDocument { url } => ok(crate::fetch_document(&url).await),
        NetReq::PostDocument {
            url,
            content_type,
            body,
            initiator,
        } => ok(
            crate::post_document(&url, &content_type, Bytes::from(body), initiator.as_deref())
                .await,
        ),
        NetReq::Request {
            method,
            url,
            headers,
            body,
            initiator,
        } => ok(crate::request_from(
            &method,
            &url,
            &hdrs(&headers),
            Bytes::from(body),
            initiator.as_deref(),
        )
        .await),
        NetReq::CorsPreflight {
            page_origin,
            url,
            method,
            headers,
        } => match crate::cors_preflight(&page_origin, &url, &method, &headers).await {
            Ok(b) => NetReply::Preflight(b),
            Err(e) => NetReply::Err(format!("{e:#}")),
        },
        NetReq::Streaming {
            method,
            url,
            headers,
            body,
            ..
        } => {
            let mut buf: Vec<u8> = Vec::new();
            let r = crate::request_streaming(
                &method,
                &url,
                &hdrs(&headers),
                Bytes::from(body),
                |_| {},
                |c| buf.extend_from_slice(c),
            )
            .await;
            match r {
                Ok(m) => NetReply::Response(WireResponse {
                    status: m.status,
                    headers: m.headers,
                    body: buf,
                    final_url: m.final_url.to_string(),
                    http_version: ver_code(m.http_version),
                }),
                Err(e) => NetReply::Err(format!("{e:#}")),
            }
        }
    }
}
