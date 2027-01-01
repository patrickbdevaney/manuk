//! W7.S6 — process-per-site isolation (design: docs/sprint/w7/SM-CONTAINMENT.md §4).
//!
//! The **broker** (this library, running in the shell / agent host) owns the network and the files. A **renderer**
//! (`manuk-renderer`, one per site) holds the engine and SpiderMonkey, receives one inherited stream ([`transport`]),
//! then enters [`sandbox::enter`]: Landlock (no file outside the system library roots) + seccomp (no
//! `socket`/`connect`/`bind`/`execve`/…).
//! Everything a renderer wants from the outside world is a [`proto::Up::Fetch`] the broker re-validates (I6).
//!
//! FL.S1.d: where there is no sandbox (Windows) [`unavailable_reason`] says why and nothing is isolated. The renderer
//! still spawns there with `--no-sandbox` (FL.S1.f.a), which only the transport gate uses.

pub mod orb;
pub mod proto;
pub mod renderer;
pub mod sandbox;
pub mod transport;

use base64::Engine as _;
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};

use proto::{Down, Up};

/// `Some(why)` where renderer isolation cannot run on this platform at all (no sandbox for it yet: Windows).
pub fn unavailable_reason() -> Option<&'static str> {
    (!cfg!(any(target_os = "linux", target_os = "macos"))).then_some(
        "renderer isolation is unavailable on this platform (the sandbox is Linux and macOS only); running in-process",
    )
}

fn signal_of(st: &ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::signal(st)
    }
    #[cfg(not(unix))]
    {
        let _ = st;
        None
    }
}

/// The site (registrable domain) of a URL — the unit of renderer isolation.
pub fn site_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let s = manuk_net::storage::site_of(&u);
    (!s.is_empty()).then_some(s)
}

/// How the broker satisfies a renderer's fetch. Production wires `manuk_net`; tests wire fixtures.
pub trait Fetcher {
    fn fetch(&mut self, url: &str) -> Result<(u16, Vec<u8>), String>;
    /// Serve one request that crossed the transport seam (cookies, cache and CORS ledger live behind this).
    /// Default: GETs are answered by `fetch_meta` (fixtures); anything else is refused. `NetFetcher` overrides this
    /// with the real network stack.
    fn net(&mut self, req: manuk_net::transport::NetReq) -> manuk_net::transport::NetReply {
        use manuk_net::transport::{NetReply, NetReq, WireResponse};
        let url = match &req {
            NetReq::FetchFrom { url, .. }
            | NetReq::FetchDocument { url }
            | NetReq::DocumentOrDownload { url } => url.clone(),
            _ => return NetReply::Err("fixture fetcher serves GET only".into()),
        };
        match self.fetch_meta(&url) {
            Ok(m) => NetReply::Response(WireResponse {
                status: m.status,
                headers: m
                    .content_type
                    .map(|c| vec![("content-type".to_string(), c)])
                    .unwrap_or_default(),
                body: m.body,
                final_url: url,
                http_version: 2,
            }),
            Err(e) => NetReply::Err(e),
        }
    }
    /// FL.H2.g.a: `req` as a future the broker can run while it keeps reading, so one renderer's fetches overlap.
    /// `None` (the default) serves it on the broker's thread through [`Fetcher::net`].
    fn net_concurrent(
        &mut self,
        _req: &manuk_net::transport::NetReq,
    ) -> Option<manuk_net::transport::PendingReply> {
        None
    }
    /// Like `fetch`, plus the `Content-Type` and whether `X-Content-Type-Options: nosniff` was set (ORB inputs).
    fn fetch_meta(&mut self, url: &str) -> Result<FetchMeta, String> {
        self.fetch(url).map(|(status, body)| FetchMeta {
            status,
            body,
            content_type: None,
            nosniff: false,
        })
    }
}

/// A fetched response with the headers ORB needs.
pub struct FetchMeta {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: Option<String>,
    pub nosniff: bool,
}
impl<F: FnMut(&str) -> Result<(u16, Vec<u8>), String>> Fetcher for F {
    fn fetch(&mut self, url: &str) -> Result<(u16, Vec<u8>), String> {
        self(url)
    }
}

/// `manuk_net` as the broker's network stack.
pub struct NetFetcher;
impl Fetcher for NetFetcher {
    fn net_concurrent(
        &mut self,
        req: &manuk_net::transport::NetReq,
    ) -> Option<manuk_net::transport::PendingReply> {
        Some(Box::pin(manuk_net::transport::dispatch(req.clone())))
    }
    fn net(&mut self, req: manuk_net::transport::NetReq) -> manuk_net::transport::NetReply {
        manuk_net::runtime().block_on(manuk_net::transport::dispatch(req))
    }
    fn fetch(&mut self, url: &str) -> Result<(u16, Vec<u8>), String> {
        manuk_net::runtime()
            .block_on(manuk_net::fetch_document(url))
            .map(|r| (r.status, r.body.to_vec()))
            .map_err(|e| format!("{e:#}"))
    }
    fn fetch_meta(&mut self, url: &str) -> Result<FetchMeta, String> {
        let r = manuk_net::runtime()
            .block_on(manuk_net::fetch_document(url))
            .map_err(|e| format!("{e:#}"))?;
        Ok(FetchMeta {
            status: r.status,
            content_type: r.header("content-type").map(str::to_string),
            nosniff: r
                .header("x-content-type-options")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff")),
            body: r.body.to_vec(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub enum RendererError {
    /// The renderer process is gone (crash / abort / kill). `signal` is set when it died of one.
    Dead {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// W7.H6.5: the renderer did not answer within its deadline (a hung page: an endless script, a stopped process).
    /// The broker has already SIGKILLed it; the tab shows its crash page instead of freezing the shell.
    Hung {
        after_ms: u64,
    },
    Protocol(String),
}

/// One live renderer process for one site.
pub struct Renderer {
    pub site: String,
    child: Child,
    r: BufReader<transport::RecvEnd>,
    /// Shared with the tasks that answer concurrent fetches.
    w: Arc<Mutex<BufWriter<transport::SendEnd>>>,
    /// Concurrent fetches not yet answered, and when the last one was.
    inflight: Arc<Mutex<InFlight>>,
    /// At most this many of the renderer's fetches are on the network at once.
    slots: Arc<tokio::sync::Semaphore>,
    /// Fetches the broker refused (initiator site mismatch) — visible to tests and the audit log.
    pub denied: Vec<String>,
    /// Cross-site responses the broker withheld under ORB (readable types: HTML/XML/JSON).
    pub orb_blocked: Vec<String>,
    /// Every seam request the broker served for this renderer, as `kind url` (the audit log).
    pub served: Vec<String>,
    /// Broker-side WebSocket ids this renderer opened (it may only drive its own).
    ws_ids: std::collections::HashSet<u64>,
    /// Broker-side streams this renderer opened, with what ORB still has to decide about each.
    streams: std::collections::HashMap<u64, StreamGate>,
    /// W7.H6.5: longest silence tolerated on the socket (read or write) before the renderer counts as hung.
    deadline: Option<std::time::Duration>,
    /// FL.S1: the submitting page of a cross-site form POST, recorded by the broker (never taken from the renderer).
    /// Consumed by the first `PostDocument` this renderer makes, so the POST goes out with that page as the SameSite
    /// initiator even though this fresh renderer never showed it.
    pub post_initiator: Option<String>,
}

/// Concurrent fetches on the network at once, per renderer.
const PARALLEL_FETCHES: usize = 32;
/// Unanswered concurrent requests a renderer may queue before the broker stops reading to serve one itself
/// (a hostile renderer must not grow the broker without bound).
const QUEUED_FETCHES: usize = 512;

struct InFlight {
    n: usize,
    last_done: std::time::Instant,
    /// URLs ORB withheld, waiting to join [`Renderer::orb_blocked`].
    orb_blocked: Vec<String>,
}

/// A request that passed the site checks.
struct Admitted {
    req: manuk_net::transport::NetReq,
    url: String,
    cross_site: bool,
}

/// ORB state of one streamed response (`cross_site` page requests only; documents are navigations).
struct StreamGate {
    url: String,
    cross_site: bool,
    /// A `Head` withheld until the first chunk can be sniffed.
    head: Option<manuk_net::transport::WireMeta>,
    /// The chunk that decided, delivered right after its `Head`.
    queued: Option<manuk_net::transport::StreamEvent>,
}

/// Would ORB withhold this cross-site response? A response that opted in to CORS is readable anyway.
fn orb_blocks(headers: &[(String, String)], status: u16, body: &[u8]) -> bool {
    let hdr = |n: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.as_str())
    };
    hdr("access-control-allow-origin").is_none()
        && orb::decide(
            hdr("content-type"),
            hdr("x-content-type-options").is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff")),
            status,
            body,
        ) == orb::Orb::Block
}

fn request_line(req: &manuk_net::transport::NetReq) -> Option<String> {
    use manuk_net::transport::{NetReq as Q, StreamKind};
    Some(match req {
        Q::FetchFrom { url, .. } => format!("fetch {url}"),
        Q::FetchDocument { url } => format!("document {url}"),
        Q::DocumentOrDownload { url } => format!("document_or_download {url}"),
        Q::PostDocument { url, .. } => format!("post_document {url}"),
        Q::Request { method, url, .. } => format!("request {method} {url}"),
        Q::CorsPreflight { url, .. } => format!("preflight {url}"),
        Q::StreamOpen {
            kind: StreamKind::Document,
            url,
            ..
        } => format!("stream_document {url}"),
        Q::StreamOpen { url, .. } => format!("stream_request {url}"),
        Q::Prefix { url, .. } => format!("prefix {url}"),
        _ => return None,
    })
}

fn is_timeout(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

impl Renderer {
    /// Spawn `exe` (the renderer binary) for `site`, handing it exactly one stream to the broker and nothing else.
    pub fn spawn(exe: &Path, site: &str) -> std::io::Result<Renderer> {
        Self::spawn_with(exe, site, &[])
    }

    /// As [`Renderer::spawn`] plus extra renderer args (`--no-sandbox` is the gate's red control, never used in production).
    pub fn spawn_with(exe: &Path, site: &str, extra: &[&str]) -> std::io::Result<Renderer> {
        // Where there is no sandbox, fail loudly rather than pretend; only an explicit `--no-sandbox` spawns.
        if let Some(why) = unavailable_reason().filter(|_| !extra.contains(&"--no-sandbox")) {
            return Err(std::io::Error::new(std::io::ErrorKind::Unsupported, why));
        }
        let mut cmd = Command::new(exe);
        cmd.arg("--site")
            .arg(site)
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        let (child, recv, send) = transport::spawn(&mut cmd)?;
        let w = BufWriter::new(send);
        Ok(Renderer {
            site: site.to_string(),
            child,
            r: BufReader::new(recv),
            w: Arc::new(Mutex::new(w)),
            inflight: Arc::new(Mutex::new(InFlight {
                n: 0,
                last_done: std::time::Instant::now(),
                orb_blocked: vec![],
            })),
            slots: Arc::new(tokio::sync::Semaphore::new(PARALLEL_FETCHES)),
            denied: vec![],
            post_initiator: None,
            ws_ids: Default::default(),
            streams: Default::default(),
            served: vec![],
            orb_blocked: vec![],
            deadline: None,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// `Some` when the process has already exited (reaps it), without talking to it.
    pub fn try_dead(&mut self) -> Option<RendererError> {
        match self.child.try_wait() {
            Ok(Some(st)) => Some(RendererError::Dead {
                code: st.code(),
                signal: signal_of(&st),
            }),
            _ => None,
        }
    }

    fn dead(&mut self) -> RendererError {
        match self.child.wait() {
            Ok(st) => RendererError::Dead {
                code: st.code(),
                signal: signal_of(&st),
            },
            Err(e) => RendererError::Protocol(e.to_string()),
        }
    }

    /// W7.H6.5: bound every later socket read/write by `d` (`None` = wait forever, the pre-W7.H6.5 behaviour).
    pub fn set_deadline(&mut self, d: Option<std::time::Duration>) {
        if self.deadline == d {
            return;
        }
        self.deadline = d;
        transport::set_timeouts(self.r.get_ref(), self.w.lock().unwrap().get_ref(), d);
    }

    /// A deadline ran out: the renderer is hung. Kill it (SIGKILL also ends a SIGSTOPped process) and say so.
    fn hung(&mut self) -> RendererError {
        self.kill();
        RendererError::Hung {
            after_ms: self.deadline.map(|d| d.as_millis() as u64).unwrap_or(0),
        }
    }

    pub fn send(&mut self, m: &Down) -> Result<(), RendererError> {
        let written = proto::write(&mut *self.w.lock().unwrap(), m);
        match written {
            Ok(()) => Ok(()),
            Err(e) if is_timeout(&e) => Err(self.hung()),
            Err(_) => Err(self.dead()),
        }
    }

    /// Send a request and serve the renderer's `Fetch`es until it answers with a terminal message.
    pub fn call(&mut self, m: &Down, fetcher: &mut dyn Fetcher) -> Result<Up, RendererError> {
        self.call_committing(m, fetcher, None)
    }

    /// [`Renderer::call`] that hands `commit(url, title)` each `Up::Commit` a load sends on its way.
    pub fn call_committing(
        &mut self,
        m: &Down,
        fetcher: &mut dyn Fetcher,
        commit: Option<&mut CommitHook>,
    ) -> Result<Up, RendererError> {
        self.call_hooked(m, fetcher, commit, None)
    }

    /// [`Renderer::call_committing`] that also hands `interim` each early paint (`Up::Interim`) of a slow load.
    pub fn call_hooked(
        &mut self,
        m: &Down,
        fetcher: &mut dyn Fetcher,
        mut commit: Option<&mut CommitHook>,
        mut interim: Option<&mut InterimHook>,
    ) -> Result<Up, RendererError> {
        self.send(m)?;
        loop {
            self.await_frame()?;
            let read = proto::read(&mut self.r);
            let blocked = std::mem::take(&mut self.inflight.lock().unwrap().orb_blocked);
            self.orb_blocked.extend(blocked);
            let up: Up = match read {
                Ok(Some(u)) => u,
                Err(e) if is_timeout(&e) => return Err(self.hung()),
                Ok(None) | Err(_) => return Err(self.dead()),
            };
            match up {
                Up::Commit { url, title } => {
                    if let Some(f) = commit.as_mut() {
                        f(url, title);
                    }
                }
                Up::Interim { w, h, rgba } => {
                    // The renderer is untrusted: a frame whose bytes do not match its size is dropped.
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(rgba)
                        .ok()
                        .filter(|b| {
                            Some(b.len())
                                == (w as usize)
                                    .checked_mul(h as usize)
                                    .and_then(|n| n.checked_mul(4))
                        });
                    if let (Some(f), Some(rgba)) = (interim.as_mut(), bytes) {
                        f(Frame {
                            w,
                            h,
                            rgba,
                            scroll_y: 0.0,
                        });
                    }
                }
                Up::Fetch { url, initiator } => {
                    // The renderer is untrusted: it may only fetch on behalf of its own site.
                    let ok = site_of(&initiator).as_deref() == Some(self.site.as_str())
                        && url::Url::parse(&url).is_ok();
                    let reply = if !ok {
                        self.denied.push(url);
                        Down::FetchDenied
                    } else {
                        let cross_site = site_of(&url).as_deref() != Some(self.site.as_str());
                        match fetcher.fetch_meta(&url) {
                            Ok(m)
                                if cross_site
                                    && orb::decide(
                                        m.content_type.as_deref(),
                                        m.nosniff,
                                        m.status,
                                        &m.body,
                                    ) == orb::Orb::Block =>
                            {
                                self.orb_blocked.push(url);
                                Down::FetchDenied
                            }
                            Ok(m) => Down::FetchOk {
                                status: m.status,
                                body: m.body,
                            },
                            Err(e) => Down::FetchErr { error: e },
                        }
                    };
                    self.send(&reply)?;
                }
                Up::Net { id, req } => match self.admit(req) {
                    Err(reply) => self.send(&Down::Net { id, reply })?,
                    Ok(a) => {
                        if let Some(a) = self.spawn_fetch(id, a, fetcher) {
                            let reply = self.serve_admitted(a, fetcher);
                            self.send(&Down::Net { id, reply })?;
                        }
                    }
                },
                other => return Ok(other),
            }
        }
    }

    /// Wait until the renderer has something to read. It is hung only if it stays silent for the whole deadline
    /// **while owed nothing**: one waiting on the broker's own fetches is not.
    fn await_frame(&mut self) -> Result<(), RendererError> {
        let Some(d) = self.deadline else {
            return Ok(());
        };
        if !self.r.buffer().is_empty() {
            return Ok(());
        }
        let started = std::time::Instant::now();
        loop {
            let (owed, last_done) = {
                let f = self.inflight.lock().unwrap();
                (f.n > 0, f.last_done)
            };
            let quiet = started.max(last_done).elapsed();
            let wait = if owed {
                d
            } else if quiet >= d {
                return Err(self.hung());
            } else {
                d - quiet
            };
            if transport::wait_readable(self.r.get_ref(), wait) {
                return Ok(());
            }
        }
    }

    /// Run `a` on the network runtime and answer `id` when it finishes. Hands `a` back when it has to be served
    /// here instead (a kind that needs `&mut self`, or a fetcher that is not concurrent).
    fn spawn_fetch(&mut self, id: u64, a: Admitted, fetcher: &mut dyn Fetcher) -> Option<Admitted> {
        use manuk_net::transport::{NetReply, NetReq};
        if !matches!(
            a.req,
            NetReq::FetchFrom { .. }
                | NetReq::FetchDocument { .. }
                | NetReq::Request { .. }
                | NetReq::Prefix { .. }
                | NetReq::CorsPreflight { .. }
        ) || self.inflight.lock().unwrap().n >= QUEUED_FETCHES
        {
            return Some(a);
        }
        let Some(fetch) = fetcher.net_concurrent(&a.req) else {
            return Some(a);
        };
        self.inflight.lock().unwrap().n += 1;
        let (w, inflight, slots) = (self.w.clone(), self.inflight.clone(), self.slots.clone());
        let Admitted {
            url, cross_site, ..
        } = a;
        manuk_net::runtime().spawn(async move {
            let _slot = slots.acquire_owned().await;
            // A second task, so a panic in the fetch is an error reply and not a renderer waiting forever.
            let mut reply = tokio::spawn(fetch)
                .await
                .unwrap_or_else(|e| NetReply::Err(format!("broker fetch failed: {e}")));
            if let NetReply::Response(r) = &reply {
                if cross_site && orb_blocks(&r.headers, r.status, &r.body) {
                    inflight.lock().unwrap().orb_blocked.push(url);
                    reply = NetReply::Denied("ORB".into());
                }
            }
            // Writing can block: keep it off the async workers.
            let _ = tokio::task::spawn_blocking(move || {
                // A failed write means the renderer is gone; its next read says so.
                let _ = proto::write(&mut *w.lock().unwrap(), &Down::Net { id, reply });
                let mut f = inflight.lock().unwrap();
                f.n -= 1;
                f.last_done = std::time::Instant::now();
            })
            .await;
        });
        None
    }

    /// Re-validate and serve one seam request. The renderer is untrusted (I6): each request must be made on behalf of
    /// its own site, and a cross-site response a CORS reader could not see is withheld (ORB).
    pub fn serve_net(
        &mut self,
        req: manuk_net::transport::NetReq,
        fetcher: &mut dyn Fetcher,
    ) -> manuk_net::transport::NetReply {
        match self.admit(req) {
            Ok(a) => self.serve_admitted(a, fetcher),
            Err(reply) => reply,
        }
    }

    /// The site checks: the request, or the refusal to send back.
    fn admit(
        &mut self,
        req: manuk_net::transport::NetReq,
    ) -> Result<Admitted, manuk_net::transport::NetReply> {
        use manuk_net::transport::{NetReply, NetReq};
        let mut req = req;
        // FL.S1: a cross-site POST navigation. The broker, not the renderer, says who submitted the form.
        let mut post_trusted = false;
        if let NetReq::PostDocument { url, initiator, .. } = &mut req {
            if site_of(url).as_deref() == Some(self.site.as_str()) {
                if let Some(i) = self.post_initiator.take() {
                    *initiator = Some(i);
                    post_trusted = true;
                }
            }
        }
        let mine = |u: &str| site_of(u).as_deref() == Some(self.site.as_str());
        let (url, allowed) = match &req {
            NetReq::FetchFrom { url, initiator } => {
                (url.clone(), mine(initiator.as_deref().unwrap_or(url)))
            }
            NetReq::FetchDocument { url } => (url.clone(), mine(url)),
            NetReq::PostDocument { url, initiator, .. } => (
                url.clone(),
                post_trusted || mine(initiator.as_deref().unwrap_or(url)),
            ),
            NetReq::Request { url, initiator, .. } => {
                (url.clone(), initiator.as_deref().is_some_and(&mine))
            }
            NetReq::CorsPreflight {
                url, page_origin, ..
            } => (url.clone(), mine(page_origin)),
            NetReq::StreamOpen {
                kind: manuk_net::transport::StreamKind::Page,
                url,
                initiator,
                ..
            } => (url.clone(), mine(initiator)),
            // A document stream is a navigation: the URL itself must be this site's.
            NetReq::StreamOpen { url, .. } => (url.clone(), mine(url)),
            NetReq::Prefix { url, initiator, .. } => (url.clone(), mine(initiator)),
            NetReq::DocumentOrDownload { url } => (url.clone(), mine(url)),
            NetReq::StreamRecv { id, .. } | NetReq::StreamClose { id } => {
                (format!("stream-id:{id}"), self.streams.contains_key(id))
            }
            NetReq::CookieGet { url } | NetReq::CookieSet { url, .. } => (url.clone(), mine(url)),
            NetReq::WebStore { origin, .. } | NetReq::Store { origin, .. } => {
                (origin.clone(), mine(origin))
            }
            NetReq::WsConnect {
                url, page_origin, ..
            } => (url.clone(), mine(page_origin)),
            NetReq::WsSend { id, .. } | NetReq::WsRecv { id, .. } | NetReq::WsClose { id } => {
                (format!("ws-id:{id}"), self.ws_ids.contains(id))
            }
        };
        let id_op = matches!(
            req,
            NetReq::WsSend { .. }
                | NetReq::WsRecv { .. }
                | NetReq::WsClose { .. }
                | NetReq::StreamRecv { .. }
                | NetReq::StreamClose { .. }
        );
        if !allowed || (!id_op && url::Url::parse(&url).is_err()) {
            self.denied.push(url);
            return Err(NetReply::Denied(
                "initiator is not this renderer's site".into(),
            ));
        }
        let cross_site = !id_op && !mine(&url);
        if let Some(line) = request_line(&req) {
            self.served.push(line);
        }
        Ok(Admitted {
            req,
            url,
            cross_site,
        })
    }

    fn serve_admitted(
        &mut self,
        a: Admitted,
        fetcher: &mut dyn Fetcher,
    ) -> manuk_net::transport::NetReply {
        use manuk_net::transport::{NetReply, NetReq};
        let Admitted {
            req,
            url,
            cross_site,
        } = a;
        if let NetReq::StreamRecv { id, .. } = req {
            return self.stream_recv(id, req, fetcher);
        }
        if let NetReq::StreamClose { id } = req {
            self.streams.remove(&id);
        }
        let page_stream = matches!(
            req,
            NetReq::StreamOpen {
                kind: manuk_net::transport::StreamKind::Page,
                ..
            }
        );
        let reply = fetcher.net(req);
        if let NetReply::StreamId(id) = reply {
            self.streams.insert(
                id,
                StreamGate {
                    url: url.clone(),
                    cross_site: page_stream && cross_site,
                    head: None,
                    queued: None,
                },
            );
        }
        if let NetReply::Ws(manuk_net::transport::WsReply::Opened { id, .. }) = &reply {
            self.ws_ids.insert(*id);
        }
        if let NetReply::Response(w) = &reply {
            if cross_site && orb_blocks(&w.headers, w.status, &w.body) {
                self.orb_blocked.push(url);
                return NetReply::Denied("ORB".into());
            }
        }
        reply
    }

    /// One stream event, with ORB applied to a cross-site page request before its `Head` is released.
    fn stream_recv(
        &mut self,
        id: u64,
        req: manuk_net::transport::NetReq,
        fetcher: &mut dyn Fetcher,
    ) -> manuk_net::transport::NetReply {
        use manuk_net::transport::{NetReply, NetReq, StreamEvent};
        if let Some(ev) = self.streams.get_mut(&id).and_then(|g| g.queued.take()) {
            return NetReply::Stream(ev);
        }
        let reply = fetcher.net(req);
        let Some(g) = self.streams.get_mut(&id) else {
            return reply;
        };
        if !g.cross_site {
            return reply;
        }
        let NetReply::Stream(ev) = reply else {
            return reply;
        };
        let (head, body): (_, &[u8]) = match &ev {
            StreamEvent::Head(m) => {
                g.head = Some(m.clone());
                return NetReply::Stream(StreamEvent::Idle);
            }
            StreamEvent::Chunk(c) if g.head.is_some() => (g.head.take().unwrap(), c),
            StreamEvent::End(_) if g.head.is_some() => (g.head.take().unwrap(), &[]),
            _ => return NetReply::Stream(ev),
        };
        if orb_blocks(&head.headers, head.status, body) {
            self.orb_blocked.push(g.url.clone());
            self.streams.remove(&id);
            fetcher.net(NetReq::StreamClose { id });
            return NetReply::Denied("ORB".into());
        }
        g.queued = Some(ev);
        NetReply::Stream(StreamEvent::Head(head))
    }

    /// Resident memory of the renderer, proportional share (PSS, KiB) from `/proc/<pid>/smaps_rollup`.
    pub fn pss_kb(&self) -> Option<u64> {
        let s = std::fs::read_to_string(format!("/proc/{}/smaps_rollup", self.pid())).ok()?;
        s.lines()
            .find_map(|l| l.strip_prefix("Pss:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // Transfers this renderer left open are stopped with it.
        for id in self.streams.keys() {
            manuk_net::transport::close_stream(*id);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The set of live renderers, keyed by site. A crash of one is reported for that site only; the rest are untouched.
pub struct Broker {
    pub(crate) exe: std::path::PathBuf,
    pub renderers: std::collections::BTreeMap<String, Renderer>,
}

impl Broker {
    pub fn new(exe: impl Into<std::path::PathBuf>) -> Broker {
        Broker {
            exe: exe.into(),
            renderers: Default::default(),
        }
    }

    /// Navigate the renderer for `url`'s site (spawning it on first use). A dead renderer for that site is replaced.
    pub fn navigate(&mut self, url: &str, fetcher: &mut dyn Fetcher) -> Result<Up, RendererError> {
        let site =
            site_of(url).ok_or_else(|| RendererError::Protocol(format!("no site for {url}")))?;
        let alive = self
            .renderers
            .get_mut(&site)
            .map(|r| matches!(r.child.try_wait(), Ok(None)))
            .unwrap_or(false);
        if !alive {
            let r = Renderer::spawn(&self.exe, &site)
                .map_err(|e| RendererError::Protocol(e.to_string()))?;
            self.renderers.insert(site.clone(), r);
        }
        let r = self.renderers.get_mut(&site).unwrap();
        r.call(
            &Down::Navigate {
                url: url.to_string(),
            },
            fetcher,
        )
    }
}

/// One same-site run of the agent's session history (FL.S1.a).
struct Seg {
    site: String,
    entries: Vec<String>,
    idx: usize,
}

/// An agent context whose browser lives in a sandboxed `manuk-renderer`: observe, act and navigate are proto messages.
/// A renderer that dies mid-task surfaces as `RendererError::Dead`; the next `navigate` respawns it.
pub struct IsolatedAgent {
    broker: Broker,
    fetcher: Box<dyn Fetcher>,
    site: Option<String>,
    /// FL.S1.a: the session history across renderers, one segment per same-site run. Only `segs[cur]` is live in its
    /// renderer; every other segment is the snapshot taken when it was left.
    segs: Vec<Seg>,
    cur: usize,
    /// Gate-only mutations (FL.S1.a): never perform the cross-site hop a renderer declined / never step history
    /// across renderers — the two-site parity check must go red on either.
    pub skip_hops: bool,
    pub local_history_only: bool,
    /// Gate-only mutation: silently drop `Click` messages instead of sending them (the parity check must go red).
    pub drop_clicks: bool,
    /// Viewport each renderer is given when spawned.
    viewport: (u32, u32),
    /// Extra renderer arguments (`--jitless`).
    pub renderer_args: Vec<&'static str>,
    /// FL.S1.b.a.a: script every renderer runs first in each document it loads (sent right after spawn).
    pub init_script: Option<String>,
}

impl IsolatedAgent {
    pub fn new(exe: impl Into<std::path::PathBuf>, fetcher: Box<dyn Fetcher>) -> IsolatedAgent {
        IsolatedAgent {
            broker: Broker::new(exe),
            fetcher,
            site: None,
            segs: Vec::new(),
            cur: 0,
            skip_hops: false,
            local_history_only: false,
            drop_clicks: false,
            viewport: (800, 600),
            renderer_args: Vec::new(),
            init_script: None,
        }
    }

    pub fn set_viewport(&mut self, w: u32, h: u32) {
        self.viewport = (w, h);
    }

    fn ask(&mut self, req: proto::AgentReq) -> Result<proto::AgentReply, RendererError> {
        let site = self
            .site
            .clone()
            .ok_or_else(|| RendererError::Protocol("no page loaded".into()))?;
        self.ask_site(&site, req)
    }

    fn ask_site(
        &mut self,
        site: &str,
        req: proto::AgentReq,
    ) -> Result<proto::AgentReply, RendererError> {
        let r = self
            .broker
            .renderers
            .get_mut(site)
            .ok_or_else(|| RendererError::Protocol("no renderer".into()))?;
        match r.call(&Down::Agent(req), self.fetcher.as_mut())? {
            Up::Agent(a) => Ok(a),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    fn alive(&mut self, site: &str) -> bool {
        self.broker
            .renderers
            .get_mut(site)
            .map(|r| matches!(r.child.try_wait(), Ok(None)))
            .unwrap_or(false)
    }

    /// Make sure `site` has a live renderer, spawning (and sizing) one if not.
    fn ensure(&mut self, site: &str) -> Result<(), RendererError> {
        if !self.alive(site) {
            let exe = self.broker.exe.clone();
            let r = Renderer::spawn_with(&exe, site, &self.renderer_args)
                .map_err(|e| RendererError::Protocol(e.to_string()))?;
            self.broker.renderers.insert(site.to_string(), r);
            let (w, h) = self.viewport;
            self.ask_site(site, proto::AgentReq::Viewport { w, h })?;
            if let Some(js) = self.init_script.clone() {
                self.ask_site(site, proto::AgentReq::InitScript { js })?;
            }
        }
        Ok(())
    }

    /// Record the live segment's history in `segs[cur]` (before leaving it).
    fn snapshot_current(&mut self) {
        let Some(site) = self.site.clone() else {
            return;
        };
        if let Ok(proto::AgentReply::History { mut entries, index }) =
            self.ask_site(&site, proto::AgentReq::History)
        {
            // Leaving by a new navigation drops the forward entries, as in one stack.
            entries.truncate(index + 1);
            if let Some(s) = self.segs.get_mut(self.cur) {
                s.entries = entries;
                s.idx = index;
            }
        }
    }

    /// Navigate; a different site gets (or respawns) its own renderer. The context moves to that renderer only
    /// once the load succeeded: a failed navigation leaves the previous page current, as in-process.
    pub fn navigate(&mut self, url: &str) -> Result<proto::AgentReply, RendererError> {
        self.go(url, None)
    }

    /// FL.S1.a: a navigation, or (with `post` = content type and body) a cross-site form POST whose initiator is the
    /// page being left, named by the broker.
    fn go(
        &mut self,
        url: &str,
        post: Option<(String, String)>,
    ) -> Result<proto::AgentReply, RendererError> {
        let site =
            site_of(url).ok_or_else(|| RendererError::Protocol(format!("no site for {url}")))?;
        let alive = self.alive(&site);
        let same = self.site.as_deref() == Some(site.as_str());
        if same && alive && post.is_none() {
            let reply = self.ask_site(&site, proto::AgentReq::Navigate { url: url.into() })?;
            if !matches!(reply, proto::AgentReply::Err { .. }) {
                // A new navigation drops every later segment, as it drops forward entries in one stack.
                self.segs.truncate(self.cur + 1);
            }
            return Ok(reply);
        }
        let initiator = self.site.clone().filter(|_| !same);
        if !same {
            self.snapshot_current();
        }
        self.ensure(&site)?;
        self.ask_site(&site, proto::AgentReq::ResetHistory)?;
        let reply = match post {
            Some((content_type, body)) => {
                if let (Some(r), Some(i)) = (self.broker.renderers.get_mut(&site), initiator) {
                    r.post_initiator = Some(format!("https://{i}/"));
                }
                self.ask_site(
                    &site,
                    proto::AgentReq::NavigatePost {
                        url: url.into(),
                        content_type,
                        body,
                    },
                )?
            }
            None => self.ask_site(&site, proto::AgentReq::Navigate { url: url.into() })?,
        };
        let failed = matches!(reply, proto::AgentReply::Err { .. });
        if self.site.is_none() || !failed {
            // A dead renderer of the same site replaces its own segment; otherwise a new segment follows this one.
            let keep = if same || self.segs.is_empty() {
                self.cur
            } else {
                self.cur + 1
            };
            self.segs.truncate(keep);
            self.segs.push(Seg {
                site: site.clone(),
                entries: Vec::new(),
                idx: 0,
            });
            self.cur = self.segs.len() - 1;
            self.site = Some(site);
        }
        Ok(reply)
    }

    /// FL.S1.a: back / forward across renderers. Within a same-site run the renderer steps its own history; past
    /// its end the broker re-enters the neighbouring segment's renderer (reloading that entry, as in-process does).
    fn traverse(&mut self, fwd: bool) -> anyhow::Result<()> {
        let step = if fwd {
            proto::AgentReq::Forward
        } else {
            proto::AgentReq::Back
        };
        let proto::AgentReply::History { entries, index } =
            loop_reply(self.ask(proto::AgentReq::History))?
        else {
            anyhow::bail!("unexpected renderer reply to History");
        };
        let local = if fwd {
            index + 1 < entries.len()
        } else {
            index > 0
        };
        let target = if fwd {
            Some(self.cur + 1)
        } else {
            self.cur.checked_sub(1)
        };
        let Some(t) = target.filter(|t| !local && *t < self.segs.len() && !self.local_history_only)
        else {
            // Nowhere further: the renderer's own answer (and error text) is the in-process one.
            return loop_reply(self.ask(step)).map(drop);
        };
        if let Some(s) = self.segs.get_mut(self.cur) {
            s.entries = entries;
            s.idx = index;
        }
        let (site, entries) = (self.segs[t].site.clone(), self.segs[t].entries.clone());
        anyhow::ensure!(!entries.is_empty(), "no page in history to enter");
        let at = if fwd { 0 } else { entries.len() - 1 };
        self.ensure(&site)
            .map_err(|e| anyhow::anyhow!("renderer: {e:?}"))?;
        loop_reply(self.ask_site(&site, proto::AgentReq::Enter { entries, index: at }))?;
        self.segs[t].idx = at;
        self.cur = t;
        self.site = Some(site);
        Ok(())
    }

    pub fn observe(&mut self) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::Observe)
    }
    pub fn observe_diff(&mut self) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::ObserveDiff)
    }
    pub fn click(&mut self, role: &str, name: &str) -> Result<proto::AgentReply, RendererError> {
        if self.drop_clicks {
            return Ok(proto::AgentReply::Done {
                outcome: "Inert".into(),
            });
        }
        self.ask(proto::AgentReq::Click {
            role: role.into(),
            name: name.into(),
        })
    }
    pub fn type_into(
        &mut self,
        field: &str,
        text: &str,
    ) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::Type {
            field: field.into(),
            text: text.into(),
        })
    }
    pub fn submit(&mut self) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::Submit)
    }
    pub fn scroll_by(&mut self, dy: f32) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::Scroll { dy })
    }
    pub fn eval(&mut self, js: &str) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::Eval { js: js.into() })
    }
    pub fn settle(&mut self) -> Result<proto::AgentReply, RendererError> {
        self.ask(proto::AgentReq::Settle)
    }
    /// FL.S1.c.a.a: take over a GUI tab's renderer: its live page becomes this agent's page. The renderer is
    /// held (for [`IsolatedAgent::release_renderer`]) even when this errs.
    pub fn adopt_renderer(&mut self, r: Renderer, history: Vec<String>) -> anyhow::Result<()> {
        let site = r.site.clone();
        self.broker.renderers.clear();
        self.broker.renderers.insert(site.clone(), r);
        self.segs = vec![Seg {
            site: site.clone(),
            entries: Vec::new(),
            idx: 0,
        }];
        self.cur = 0;
        self.site = Some(site);
        let (w, h) = self.viewport;
        self.loop_ask(proto::AgentReq::Viewport { w, h })?;
        if let Some(js) = self.init_script.clone() {
            self.loop_ask(proto::AgentReq::InitScript { js })?;
        }
        self.loop_ask(proto::AgentReq::AdoptTab { history })?;
        Ok(())
    }

    /// FL.S1.c.a.a: hand the renderer that holds the live page back, with that page returned to its tab:
    /// `(renderer, url, title)`. `None` when it is gone. Renderers of other sites are dropped.
    pub fn release_renderer(&mut self) -> Option<(Renderer, String, String)> {
        let reply = self.loop_ask(proto::AgentReq::ReleaseTab);
        let site = self.site.take();
        let r = site.and_then(|s| self.broker.renderers.remove(&s));
        self.broker.renderers.clear();
        self.segs.clear();
        self.cur = 0;
        match reply {
            Ok(proto::AgentReply::Released { url, title }) => r.map(|r| (r, url, title)),
            _ => None,
        }
    }

    /// The live renderer's pid (tests kill it to prove the Dead path).
    pub fn pid(&self) -> Option<u32> {
        self.site
            .as_ref()
            .and_then(|s| self.broker.renderers.get(s))
            .map(|r| r.pid())
    }
}

/// Which browser an agent context runs on: in this process, or in a sandboxed renderer (`MANUK_ISOLATE=1`, opt-in).
pub enum AgentBackend {
    InProcess(manuk_agent::AgentBrowser),
    Isolated(IsolatedAgent),
}

/// The `MANUK_ISOLATE` decision, apart from the host so every platform's answer is testable on any of them:
/// `0` opts out, `1` asks for isolation, otherwise `on_by_default`. Where isolation is `unavailable` the answer
/// is always no, and a caller that wanted it is told once on stderr.
pub fn requested_given(env: Option<&str>, unavailable: Option<&str>, on_by_default: bool) -> bool {
    let wanted = match env {
        Some("0") => false,
        Some("1") => true,
        _ => on_by_default,
    };
    match unavailable {
        Some(why) => {
            if wanted {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| eprintln!("manuk: WARNING: {why}"));
            }
            false
        }
        None => wanted,
    }
}

/// Whether GUI tabs run in per-site sandboxed renderers. On by default where the sandbox works (Linux with
/// Landlock); `MANUK_ISOLATE=0` opts out, `MANUK_ISOLATE=1` forces it (and fails loudly if it cannot be done).
/// On macOS it is opt-in (`MANUK_ISOLATE=1`); where there is no sandbox it is always false, with a warning unless
/// opted out.
pub fn isolate_requested() -> bool {
    let unavailable = unavailable_reason();
    requested_given(
        std::env::var("MANUK_ISOLATE").ok().as_deref(),
        unavailable,
        unavailable.is_some() || sandbox::supported(),
    )
}

/// Whether agent contexts (`agent-run`, `manuk-mcp`, [`AgentBackend::from_env`]) use the isolated backend.
/// Still opt-in (`MANUK_ISOLATE=1`): a broker plus renderer costs about 18 MB per agent, which is an open
/// trade against the per-agent memory bar.
pub fn agent_isolate_requested() -> bool {
    requested_given(
        std::env::var("MANUK_ISOLATE").ok().as_deref(),
        unavailable_reason(),
        false,
    )
}

fn reply_of(r: anyhow::Result<proto::AgentReply>) -> proto::AgentReply {
    r.unwrap_or_else(|e| proto::AgentReply::Err {
        error: format!("{e:#}"),
    })
}

impl AgentBackend {
    /// Pick the backend from `MANUK_ISOLATE`. `exe` is the renderer binary, used only when isolating.
    pub fn from_env(
        exe: impl Into<std::path::PathBuf>,
        fetcher: Box<dyn Fetcher>,
        w: u32,
        h: u32,
    ) -> AgentBackend {
        if agent_isolate_requested() {
            let mut a = IsolatedAgent::new(exe, fetcher);
            a.set_viewport(w, h);
            AgentBackend::Isolated(a)
        } else {
            AgentBackend::InProcess(manuk_agent::AgentBrowser::new(w, h))
        }
    }

    pub fn is_isolated(&self) -> bool {
        matches!(self, AgentBackend::Isolated(_))
    }

    /// Execute one request on whichever backend this is. Same request, same reply type, either way — the parity
    /// the gate checks. `Err` is only a dead/unreachable renderer; browser-level failures are `AgentReply::Err`.
    pub async fn run(&mut self, req: proto::AgentReq) -> Result<proto::AgentReply, RendererError> {
        use proto::{AgentReply as R, AgentReq as Q};
        match self {
            AgentBackend::Isolated(a) => a.ask_or_navigate(req),
            AgentBackend::InProcess(b) => Ok(match req {
                Q::Navigate { url } => reply_of(
                    b.perform(manuk_agent::BrowserAction::Navigate(url))
                        .await
                        .map(|o| R::Done {
                            outcome: format!("{o:?}"),
                        }),
                ),
                Q::Click { role, name } => match manuk_a11y::Role::parse(&role) {
                    Some(role) => reply_of(
                        b.perform(manuk_agent::BrowserAction::Click { role, name })
                            .await
                            .map(|o| R::Done {
                                outcome: format!("{o:?}"),
                            }),
                    ),
                    None => R::Err {
                        error: format!("unknown role {role}"),
                    },
                },
                Q::Type { field, text } => reply_of(
                    b.perform(manuk_agent::BrowserAction::Type { field, text })
                        .await
                        .map(|o| R::Done {
                            outcome: format!("{o:?}"),
                        }),
                ),
                Q::Submit => reply_of(
                    b.perform(manuk_agent::BrowserAction::Submit { near: None })
                        .await
                        .map(|o| R::Done {
                            outcome: format!("{o:?}"),
                        }),
                ),
                Q::Scroll { dy } => reply_of(
                    b.perform(manuk_agent::BrowserAction::ScrollBy(dy))
                        .await
                        .map(|o| R::Done {
                            outcome: format!("{o:?}"),
                        }),
                ),
                Q::Settle => {
                    b.settle().await;
                    R::Done {
                        outcome: "settled".into(),
                    }
                }
                Q::Eval { js } => reply_of(b.eval_value(&js).await.map(|value| R::Value { value })),
                Q::Observe => reply_of(b.a11y_tree().map(|t| {
                    fn n(t: &manuk_a11y::A11yNode) -> usize {
                        1 + t.children.iter().map(n).sum::<usize>()
                    }
                    R::Snapshot {
                        nodes: n(&t),
                        text: proto::render_tree(&t),
                    }
                })),
                Q::Viewport { .. }
                | Q::Look
                | Q::Screenshot
                | Q::ClickByName { .. }
                | Q::ClickAt { .. }
                | Q::SubmitForm { .. }
                | Q::Back
                | Q::Forward
                | Q::ScrollTo { .. }
                | Q::History
                | Q::ResetHistory
                | Q::Enter { .. }
                | Q::TakeDeferred
                | Q::NavigatePost { .. }
                | Q::Tree
                | Q::ActivateNode { .. }
                | Q::SubmitNode { .. }
                | Q::TypeNode { .. }
                | Q::FocusNode { .. }
                | Q::HoverNode { .. }
                | Q::RevealNode { .. }
                | Q::PressKey { .. }
                | Q::BeginAct
                | Q::SettleLine
                | Q::DocGen
                | Q::Clickables
                | Q::HiddenLabels
                | Q::InitScript { .. }
                | Q::Tabs { .. }
                | Q::TakeNotes
                | Q::Upload { .. }
                | Q::Drag { .. }
                | Q::ArmDialog { .. }
                | Q::Query { .. }
                | Q::AdoptTab { .. }
                | Q::ReleaseTab
                | Q::Frame { .. } => R::Err {
                    error: "loop-only request: drive it through `LoopBrowser`".into(),
                },
                Q::ObserveDiff => reply_of(b.observe_diff().map(|d| {
                    let f = |v: Vec<(manuk_a11y::Role, String)>| {
                        v.into_iter()
                            .map(|(r, n)| format!("{} {n:?}", r.as_str()))
                            .collect()
                    };
                    R::Diff {
                        added: f(d.added),
                        removed: f(d.removed),
                    }
                })),
            }),
        }
    }
}

impl IsolatedAgent {
    fn ask_or_navigate(
        &mut self,
        req: proto::AgentReq,
    ) -> Result<proto::AgentReply, RendererError> {
        match req {
            proto::AgentReq::Navigate { url } => self.navigate(&url),
            proto::AgentReq::Click { role, name } => self.click(&role, &name),
            other => self.ask(other),
        }
    }
}

/// The broker blocks on the net runtime while it serves the renderer, which tokio forbids from inside another
/// runtime's task; `block_in_place` makes it legal (the caller needs a multi-thread runtime).
fn blocking<T>(f: impl FnOnce() -> T) -> T {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::task::block_in_place(f)
    } else {
        f()
    }
}

/// The renderer's reply as the loop wants it: an `Err` reply is the same message the in-process call raises.
fn loop_reply(r: Result<proto::AgentReply, RendererError>) -> anyhow::Result<proto::AgentReply> {
    match r {
        Ok(proto::AgentReply::Err { error }) => Err(anyhow::anyhow!(error)),
        Ok(a) => Ok(a),
        Err(e) => Err(anyhow::anyhow!("renderer: {e:?}")),
    }
}

impl IsolatedAgent {
    /// FL.S1.b.a: one request, with the renderer's `Err` reply raised as an error (for `manuk-mcp`'s backend, which
    /// runs this agent on its own plain thread).
    pub fn call(&mut self, req: proto::AgentReq) -> anyhow::Result<proto::AgentReply> {
        self.loop_ask(req)
    }

    /// An activating request (`ActivateNode`, `SubmitNode`, ...), performing a cross-site hop the renderer declined.
    pub fn call_activation(
        &mut self,
        req: proto::AgentReq,
    ) -> anyhow::Result<manuk_agent::Activation> {
        self.activation(req)
    }

    /// Back / forward across renderers.
    pub fn go_history(&mut self, fwd: bool) -> anyhow::Result<()> {
        self.traverse(fwd)
    }

    /// Pid of the renderer holding the live page, if any.
    pub fn renderer_pid(&self) -> Option<u32> {
        self.pid()
    }

    fn loop_ask(&mut self, req: proto::AgentReq) -> anyhow::Result<proto::AgentReply> {
        loop_reply(blocking(|| self.ask(req)))
    }

    fn activation(&mut self, req: proto::AgentReq) -> anyhow::Result<manuk_agent::Activation> {
        let a = match self.loop_ask(req)? {
            proto::AgentReply::Activated { activation } => activation,
            other => anyhow::bail!("unexpected renderer reply {other:?}"),
        };
        // FL.S1.a: a link or form that leaves this renderer's site was declined by the renderer; perform it here.
        if let manuk_agent::Activation::Navigated(u) | manuk_agent::Activation::Submitted(u) = &a {
            if site_of(u) != self.site && !self.skip_hops {
                if let proto::AgentReply::Deferred { nav: Some(nav) } =
                    self.loop_ask(proto::AgentReq::TakeDeferred)?
                {
                    let reply = match nav {
                        manuk_agent::DeferredNav::Get(url) => blocking(|| self.go(&url, None)),
                        manuk_agent::DeferredNav::Post {
                            url,
                            content_type,
                            body,
                        } => blocking(|| self.go(&url, Some((content_type, body)))),
                    };
                    loop_reply(reply)?;
                }
            }
        }
        Ok(a)
    }
}

/// W7.S6.a.b.a.a: the model-driven loop over a sandboxed renderer. The grant check, the Action-Guard and the
/// model call run in the caller's process; only the page is on the other side.
impl manuk_agent::LoopBrowser for IsolatedAgent {
    fn observe(&mut self) -> anyhow::Result<manuk_agent::Observation> {
        match self.loop_ask(proto::AgentReq::Look)? {
            proto::AgentReply::Look {
                url,
                title,
                text,
                links,
                semantics,
                scroll_y,
                content_height,
                viewport,
            } => Ok(manuk_agent::Observation {
                url,
                title,
                text,
                links: links
                    .into_iter()
                    .map(|(text, href)| manuk_page::Link { text, href })
                    .collect(),
                semantics,
                scroll_y,
                content_height,
                viewport,
            }),
            other => anyhow::bail!("unexpected renderer reply {other:?}"),
        }
    }
    async fn screenshot(&mut self) -> Option<Vec<u8>> {
        match self.loop_ask(proto::AgentReq::Screenshot) {
            Ok(proto::AgentReply::Png { bytes }) => bytes,
            _ => None,
        }
    }
    async fn navigate(&mut self, url: &str) -> anyhow::Result<()> {
        loop_reply(blocking(|| IsolatedAgent::navigate(self, url))).map(drop)
    }
    fn scroll_by(&mut self, dy: f32) {
        // A dead renderer surfaces at the next observation.
        let _ = self.loop_ask(proto::AgentReq::Scroll { dy });
    }
    fn type_into(&mut self, field: &str, text: &str) -> anyhow::Result<()> {
        self.loop_ask(proto::AgentReq::Type {
            field: field.into(),
            text: text.into(),
        })
        .map(drop)
    }
    async fn click_by_name(
        &mut self,
        role: &manuk_a11y::Role,
        name: &str,
    ) -> anyhow::Result<manuk_agent::Activation> {
        if self.drop_clicks {
            return Ok(manuk_agent::Activation::Inert);
        }
        self.activation(proto::AgentReq::ClickByName {
            role: role.as_str().into(),
            name: name.into(),
        })
    }
    async fn click_at(&mut self, x: f32, y: f32) -> anyhow::Result<manuk_agent::Activation> {
        self.activation(proto::AgentReq::ClickAt { x, y })
    }
    async fn submit(
        &mut self,
        near: Option<(&manuk_a11y::Role, &str)>,
    ) -> anyhow::Result<manuk_agent::Activation> {
        self.activation(proto::AgentReq::SubmitForm {
            field: near.map(|(r, n)| (r.as_str().into(), n.into())),
        })
    }
    async fn back(&mut self) -> anyhow::Result<()> {
        blocking(|| self.traverse(false))
    }
    async fn forward(&mut self) -> anyhow::Result<()> {
        blocking(|| self.traverse(true))
    }
    fn scroll_to(&mut self, role: &manuk_a11y::Role, name: &str) -> anyhow::Result<()> {
        self.loop_ask(proto::AgentReq::ScrollTo {
            role: role.as_str().into(),
            name: name.into(),
        })
        .map(drop)
    }
}

impl manuk_agent::LoopBrowser for AgentBackend {
    fn observe(&mut self) -> anyhow::Result<manuk_agent::Observation> {
        match self {
            AgentBackend::InProcess(b) => b.observe(),
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::observe(a),
        }
    }
    async fn screenshot(&mut self) -> Option<Vec<u8>> {
        match self {
            AgentBackend::InProcess(b) => manuk_agent::LoopBrowser::screenshot(b).await,
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::screenshot(a).await,
        }
    }
    async fn navigate(&mut self, url: &str) -> anyhow::Result<()> {
        match self {
            AgentBackend::InProcess(b) => b.navigate(url).await,
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::navigate(a, url).await,
        }
    }
    fn scroll_by(&mut self, dy: f32) {
        match self {
            AgentBackend::InProcess(b) => b.scroll_by(dy),
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::scroll_by(a, dy),
        }
    }
    fn type_into(&mut self, field: &str, text: &str) -> anyhow::Result<()> {
        match self {
            AgentBackend::InProcess(b) => b.type_into(field, text),
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::type_into(a, field, text),
        }
    }
    async fn click_by_name(
        &mut self,
        role: &manuk_a11y::Role,
        name: &str,
    ) -> anyhow::Result<manuk_agent::Activation> {
        match self {
            AgentBackend::InProcess(b) => b.click_by_name(role, name).await,
            AgentBackend::Isolated(a) => {
                manuk_agent::LoopBrowser::click_by_name(a, role, name).await
            }
        }
    }
    async fn click_at(&mut self, x: f32, y: f32) -> anyhow::Result<manuk_agent::Activation> {
        match self {
            AgentBackend::InProcess(b) => b.click_at(x, y).await,
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::click_at(a, x, y).await,
        }
    }
    async fn submit(
        &mut self,
        near: Option<(&manuk_a11y::Role, &str)>,
    ) -> anyhow::Result<manuk_agent::Activation> {
        match self {
            AgentBackend::InProcess(b) => b.submit(near).await,
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::submit(a, near).await,
        }
    }
    async fn back(&mut self) -> anyhow::Result<()> {
        match self {
            AgentBackend::InProcess(b) => b.back().await,
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::back(a).await,
        }
    }
    async fn forward(&mut self) -> anyhow::Result<()> {
        match self {
            AgentBackend::InProcess(b) => b.forward().await,
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::forward(a).await,
        }
    }
    fn scroll_to(&mut self, role: &manuk_a11y::Role, name: &str) -> anyhow::Result<()> {
        match self {
            AgentBackend::InProcess(b) => b.scroll_to(role, name),
            AgentBackend::Isolated(a) => manuk_agent::LoopBrowser::scroll_to(a, role, name),
        }
    }
}

/// A frame a tab hands the compositor: `w*h*4` RGBA.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// Document scroll offset the frame was painted at.
    pub scroll_y: f32,
}

/// What a [`IsoTab::pump`] found.
#[derive(Debug, Default)]
pub struct PumpOutcome {
    /// The page's DOM moved.
    pub changed: bool,
    /// A navigation asked for before any input since the load: a redirect.
    pub redirect: bool,
    pub input: InputOutcome,
}

/// Where a click or key press wants the tab to go next, if anywhere.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputOutcome {
    /// History API ops the page queued, `(kind, url)`.
    pub history: Vec<(u8, String)>,
    pub navigate: Option<String>,
    pub post: Option<proto::PostForm>,
    /// The input submitted a login form with a password.
    pub login: Option<proto::Login>,
}

/// Whether a GUI tab's renderer is up. A crashed tab keeps showing its crash page until reloaded.
#[derive(Debug, Clone, PartialEq)]
pub enum TabState {
    Empty,
    Live,
    Crashed { reason: String },
}

/// Told the URL and title of a tab load as soon as its document arrives.
pub type CommitHook = Box<dyn FnMut(String, String) + Send>;
/// Handed the early paint of a load that is still running its scripts.
pub type InterimHook = Box<dyn FnMut(Frame) + Send>;

/// One GUI tab backed by its own sandboxed `manuk-renderer`. The renderer ships frames and takes input; when it dies
/// the tab (and only this tab) shows a crash page, and `reload` respawns it.
pub struct IsoTab {
    exe: std::path::PathBuf,
    fetcher: Box<dyn Fetcher>,
    renderer: Option<Renderer>,
    pub url: String,
    pub title: String,
    pub state: TabState,
    /// The file the last load saved instead of showing, until the shell takes it.
    pub downloaded: Option<String>,
    fonts: manuk_text::FontContext,
    /// Gate-only mutation: a dead renderer is NOT turned into a crash page (the tab keeps its error and paints nothing).
    pub skip_crash_page: bool,
    pending_post_initiator: Option<String>,
    /// Gate-only mutation: do not tell the broker who submitted a cross-site POST (the CSRF hole the gate guards).
    pub drop_post_initiator: bool,
    /// FL.H2.e: called (on the thread driving the tab) when a load commits.
    pub on_commit: Option<CommitHook>,
    /// FL.H2.g: called the same way with the early paint of a slow load.
    pub on_interim: Option<InterimHook>,
}

fn crash_reason(e: &RendererError) -> String {
    match e {
        RendererError::Dead {
            signal: Some(s), ..
        } => format!("the renderer process was killed by signal {s}"),
        RendererError::Dead { code, .. } => {
            format!("the renderer process exited (code {code:?})")
        }
        RendererError::Hung { after_ms } => format!(
            "the page stopped responding for {:.1} s, so its renderer process was stopped",
            *after_ms as f64 / 1000.0
        ),
        RendererError::Protocol(p) => format!("renderer protocol error: {p}"),
    }
}

fn env_ms(var: &str, default: u64) -> Option<std::time::Duration> {
    let ms = std::env::var(var)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(default);
    (ms > 0).then(|| std::time::Duration::from_millis(ms))
}

/// W7.H6.5: how long a GUI tab's renderer may stay silent before it counts as hung and is killed. Input and frame
/// requests: `MANUK_ISO_HANG_MS` (default 10 s); a page load (scripts run during it): `MANUK_ISO_LOAD_HANG_MS`
/// (default 60 s). `0` disables the deadline (the gate's red control: a hung renderer then freezes the caller).
pub fn hang_deadline(load: bool) -> Option<std::time::Duration> {
    if load {
        env_ms("MANUK_ISO_LOAD_HANG_MS", 60_000)
    } else {
        env_ms("MANUK_ISO_HANG_MS", 10_000)
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl IsoTab {
    pub fn new(exe: impl Into<std::path::PathBuf>, fetcher: Box<dyn Fetcher>) -> IsoTab {
        IsoTab {
            exe: exe.into(),
            fetcher,
            renderer: None,
            url: String::new(),
            title: String::new(),
            state: TabState::Empty,
            downloaded: None,
            fonts: manuk_text::FontContext::new(),
            skip_crash_page: false,
            pending_post_initiator: None,
            drop_post_initiator: false,
            on_commit: None,
            on_interim: None,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.renderer.as_ref().map(|r| r.pid())
    }

    /// FL.S1.c.a.a: give this tab's renderer (with its live page) to the in-window agent. Until
    /// [`IsoTab::give_back`] the tab has none and shows its last frame.
    pub fn lend(&mut self) -> Option<Renderer> {
        if !matches!(self.state, TabState::Live) {
            return None;
        }
        let mut r = self.renderer.take()?;
        r.set_deadline(hang_deadline(true));
        Some(r)
    }

    /// FL.S1.c.a.a: the agent is done (or the human took over). `None` = the renderer was lost. A tab that was
    /// navigated meanwhile has a new renderer and keeps it.
    pub fn give_back(&mut self, lent: Option<(Renderer, String, String)>) {
        if self.renderer.is_some() {
            return;
        }
        match lent {
            Some((r, url, title)) => {
                self.renderer = Some(r);
                self.url = url;
                self.title = title;
                self.state = TabState::Live;
            }
            None => {
                self.state = TabState::Crashed {
                    reason: "the page's renderer process was lost while the agent held it".into(),
                };
            }
        }
    }

    fn ask(&mut self, req: proto::TabReq) -> Result<proto::TabReply, RendererError> {
        let r = self
            .renderer
            .as_mut()
            .ok_or_else(|| RendererError::Protocol("no renderer".into()))?;
        r.set_deadline(hang_deadline(matches!(req, proto::TabReq::Load { .. })));
        match r.call_hooked(
            &Down::Tab(req),
            self.fetcher.as_mut(),
            self.on_commit.as_mut(),
            self.on_interim.as_mut(),
        ) {
            Ok(Up::Tab(t)) => Ok(t),
            Ok(other) => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
            Err(e) => {
                if !self.skip_crash_page {
                    self.state = TabState::Crashed {
                        reason: crash_reason(&e),
                    };
                }
                self.renderer = None;
                Err(e)
            }
        }
    }

    /// Load `url` in this tab, (re)spawning the tab's renderer if it is gone. A different site gets a fresh renderer.
    pub fn load(&mut self, url: &str, w: u32, h: u32) -> Result<(), RendererError> {
        self.load_with(url, w, h, None)
    }

    /// A `<form method=post>` navigation of this tab.
    pub fn load_post(
        &mut self,
        post: proto::PostForm,
        w: u32,
        h: u32,
    ) -> Result<(), RendererError> {
        let url = post.url.clone();
        // A cross-site POST reaches a fresh renderer that never showed the submitting page. The broker records who
        // submitted (this tab's current URL) and hands it to the new renderer's side of the seam, so the request
        // withholds the target's SameSite cookies (CSRF); the renderer cannot choose it.
        let cross = self.renderer.as_ref().map(|r| r.site.as_str()) != site_of(&url).as_deref();
        let initiator = (cross && !self.url.is_empty()).then(|| self.url.clone());
        self.pending_post_initiator = initiator.filter(|_| !self.drop_post_initiator);
        self.load_with(&url, w, h, Some(post))
    }

    fn load_with(
        &mut self,
        url: &str,
        w: u32,
        h: u32,
        post: Option<proto::PostForm>,
    ) -> Result<(), RendererError> {
        let site =
            site_of(url).ok_or_else(|| RendererError::Protocol(format!("no site for {url}")))?;
        if self
            .renderer
            .as_ref()
            .map(|r| r.site != site)
            .unwrap_or(true)
        {
            let r = Renderer::spawn(&self.exe, &site)
                .map_err(|e| RendererError::Protocol(e.to_string()))?;
            self.renderer = Some(r);
        }
        if let (Some(r), Some(i)) = (self.renderer.as_mut(), self.pending_post_initiator.take()) {
            r.post_initiator = Some(i);
        }
        let previous = std::mem::replace(&mut self.url, url.to_string());
        match self.ask(proto::TabReq::Load {
            url: url.into(),
            w,
            h,
            post,
        })? {
            proto::TabReply::Loaded { url, title, .. } => {
                self.url = url;
                self.title = title;
                self.state = TabState::Live;
                Ok(())
            }
            proto::TabReply::Downloaded { path, .. } => {
                // An attachment is not a page: the tab stays where it was.
                self.url = previous;
                self.downloaded = Some(path);
                Ok(())
            }
            proto::TabReply::Err { error } => Err(RendererError::Protocol(error)),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// Reload the tab's URL; after a crash this spawns a fresh renderer.
    pub fn reload(&mut self, w: u32, h: u32) -> Result<(), RendererError> {
        let u = self.url.clone();
        self.load(&u, w, h)
    }

    /// The tab's current frame. A crashed tab paints its crash page (drawn by the broker side, never by the dead
    /// renderer); a live one asks its renderer.
    pub fn frame(&mut self, w: u32, h: u32) -> Result<Frame, RendererError> {
        if let TabState::Crashed { reason } = &self.state {
            return Ok(self.crash_frame(reason.clone(), w, h));
        }
        let reply = match self.ask(proto::TabReq::Frame { w, h }) {
            Ok(r) => r,
            // The renderer died under this call: this tab now shows its crash page, right away.
            Err(e) => match &self.state {
                TabState::Crashed { reason } => {
                    let reason = reason.clone();
                    return Ok(self.crash_frame(reason, w, h));
                }
                _ => return Err(e),
            },
        };
        match reply {
            proto::TabReply::Frame {
                w,
                h,
                rgba,
                scroll_y,
            } if rgba.len() == (w as usize) * (h as usize) * 4 => Ok(Frame {
                w,
                h,
                rgba,
                scroll_y,
            }),
            other => Err(RendererError::Protocol(format!(
                "bad frame reply {other:?}"
            ))),
        }
    }

    fn crash_frame(&self, reason: String, w: u32, h: u32) -> Frame {
        let html = format!(
            "<html><body style=\"font-family:sans-serif;background:#f1f3f4;margin:48px\">\
             <h1>This tab crashed</h1><p>{}</p><p>Other tabs are unaffected. Reload to try again.</p>\
             <p style=\"color:#666\">{}</p></body></html>",
            html_escape(&reason),
            html_escape(&self.url)
        );
        let p = manuk_page::Page::load(&html, "about:crashed", &self.fonts, w as f32);
        let c = p.paint(&self.fonts, w, h);
        Frame {
            w: c.width(),
            h: c.height(),
            rgba: c.rgba_bytes().to_vec(),
            scroll_y: 0.0,
        }
    }

    /// Click at viewport (x, y). A link's target is navigated by the broker side (this tab only).
    pub fn click(&mut self, x: f32, y: f32, w: u32, h: u32) -> Result<(), RendererError> {
        match self.ask(proto::TabReq::Click { x, y })? {
            proto::TabReply::Clicked {
                navigate: Some(u), ..
            } => self.load(&u, w, h),
            proto::TabReply::Clicked { post: Some(p), .. } => self.load_post(p, w, h),
            proto::TabReply::Clicked { .. } => Ok(()),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    fn input(&mut self, req: proto::TabReq) -> Result<InputOutcome, RendererError> {
        match self.ask(req)? {
            proto::TabReply::Clicked {
                navigate,
                post,
                history,
                login,
                title,
            } => {
                self.title = title;
                Ok(InputOutcome {
                    navigate,
                    post,
                    history,
                    login,
                })
            }
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// Click at viewport (x, y) and return where it wants to go, WITHOUT loading it: the shell owns history and the
    /// address bar, so it navigates (`goto`) itself.
    pub fn click_nav(&mut self, x: f32, y: f32) -> Result<InputOutcome, RendererError> {
        self.input(proto::TabReq::Click { x, y })
    }

    /// The pointer moved to viewport (x, y). `None` = it is still over the same element.
    pub fn hover(&mut self, x: f32, y: f32) -> Result<Option<InputOutcome>, RendererError> {
        match self.ask(proto::TabReq::Hover { x, y })? {
            proto::TabReply::Unchanged => Ok(None),
            proto::TabReply::Clicked {
                navigate,
                post,
                history,
                login,
                title,
            } => {
                self.title = title;
                Ok(Some(InputOutcome {
                    navigate,
                    post,
                    history,
                    login,
                }))
            }
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// A key press or release, for the focused field or the page's default action.
    pub fn key(
        &mut self,
        key: &str,
        down: bool,
        shift: bool,
        meta: bool,
    ) -> Result<InputOutcome, RendererError> {
        self.input(proto::TabReq::Key {
            key: key.into(),
            down,
            shift,
            meta,
        })
    }

    /// Lay the page out again at a new viewport width / zoom (window resize, Ctrl+plus).
    pub fn relayout(&mut self, w: u32, h: u32, zoom: f32) -> Result<(), RendererError> {
        match self.ask(proto::TabReq::Relayout { w, h, zoom })? {
            proto::TabReply::Scrolled { .. } => Ok(()),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// Let the page's event loop run with no input (timers, fetch/XHR).
    pub fn pump(&mut self) -> Result<PumpOutcome, RendererError> {
        match self.ask(proto::TabReq::Pump)? {
            proto::TabReply::Pumped {
                changed,
                navigate,
                post,
                history,
                redirect,
                title,
            } => {
                self.title = title;
                Ok(PumpOutcome {
                    changed,
                    redirect,
                    input: InputOutcome {
                        navigate,
                        post,
                        history,
                        login: None,
                    },
                })
            }
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// The page's accessibility tree, bounds in document coordinates.
    pub fn a11y(&mut self) -> Result<manuk_a11y::A11yNode, RendererError> {
        match self.ask(proto::TabReq::A11y)? {
            proto::TabReply::A11y { root } => root
                .into_node()
                .map_err(|e| RendererError::Protocol(e.to_string())),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// A screen reader focused the field `node`.
    pub fn focus_node(&mut self, node: u64) -> Result<InputOutcome, RendererError> {
        self.input(proto::TabReq::Focus { node })
    }

    /// A screen reader set the value of the field `node`.
    pub fn set_value(&mut self, node: u64, value: &str) -> Result<InputOutcome, RendererError> {
        self.input(proto::TabReq::SetValue {
            node,
            value: value.into(),
        })
    }

    /// The URL a saved login may be looked up for: the tab's URL, only while it belongs to the site its renderer
    /// serves. After a cross-site redirect the renderer hosts another site's page, so nothing is filled or saved
    /// until a reload gives the page its own renderer.
    pub fn login_url(&self) -> Option<String> {
        let site = &self.renderer.as_ref()?.site;
        (site_of(&self.url).as_ref() == Some(site)).then(|| self.url.clone())
    }

    /// Type a saved login into the page's form. The caller has checked the human gesture and `login_url`.
    pub fn fill_login(&mut self, login: proto::Login) -> Result<InputOutcome, RendererError> {
        self.input(proto::TabReq::FillLogin(login))
    }

    /// IME commit / paste into the focused field.
    pub fn text(&mut self, text: &str) -> Result<InputOutcome, RendererError> {
        self.input(proto::TabReq::Text { text: text.into() })
    }

    /// The page's text runs (document coordinates) and content height.
    pub fn runs(&mut self) -> Result<(Vec<proto::TextRun>, f32), RendererError> {
        match self.ask(proto::TabReq::Runs)? {
            proto::TabReply::Runs {
                runs,
                content_height,
            } => Ok((runs, content_height)),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    pub fn scroll_by(&mut self, dy: f32) -> Result<f32, RendererError> {
        match self.ask(proto::TabReq::ScrollBy { dy })? {
            proto::TabReply::Scrolled { scroll_y } => Ok(scroll_y),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    pub fn scroll_to(&mut self, y: f32) -> Result<f32, RendererError> {
        match self.ask(proto::TabReq::ScrollTo { y })? {
            proto::TabReply::Scrolled { scroll_y } => Ok(scroll_y),
            other => Err(RendererError::Protocol(format!("unexpected {other:?}"))),
        }
    }

    /// Notice a renderer that died while nobody was talking to it (an OOM kill of an idle or background tab):
    /// the tab turns into its crash page now. Returns true when this call changed the tab's state.
    pub fn poll_dead(&mut self) -> bool {
        let Some(e) = self.renderer.as_mut().and_then(|r| r.try_dead()) else {
            return false;
        };
        self.renderer = None;
        if self.skip_crash_page {
            return false;
        }
        self.state = TabState::Crashed {
            reason: crash_reason(&e),
        };
        true
    }

    /// Test hook: make this tab's renderer fault.
    pub fn crash_renderer(&mut self) {
        let _ = self.ask(proto::TabReq::Crash);
    }

    /// Test hook: SIGKILL the renderer from outside (what the OOM killer does); the tab learns on its next call.
    pub fn kill_renderer(&mut self) {
        if let Some(r) = self.renderer.as_mut() {
            r.kill();
        }
    }
}
