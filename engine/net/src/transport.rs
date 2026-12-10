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
        NetReply::Preflight(_) => anyhow::bail!("broker protocol: unexpected preflight reply"),
    }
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
    match req {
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
