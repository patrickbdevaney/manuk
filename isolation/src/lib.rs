//! W7.S6 — process-per-site isolation (design: docs/sprint/w7/SM-CONTAINMENT.md §4).
//!
//! The **broker** (this library, running in the shell / agent host) owns the network and the files. A **renderer**
//! (`manuk-renderer`, one per site) holds the engine and SpiderMonkey, receives one inherited socket, then enters
//! [`sandbox::enter`]: Landlock (no file outside the system library roots) + seccomp (no `socket`/`connect`/`bind`/`execve`/…).
//! Everything a renderer wants from the outside world is a [`proto::Up::Fetch`] the broker re-validates (I6).

pub mod orb;
pub mod proto;
pub mod sandbox;

use std::io::{BufReader, BufWriter};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use proto::{Down, Up};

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
            NetReq::FetchFrom { url, .. } | NetReq::FetchDocument { url } => url.clone(),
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
    Protocol(String),
}

/// One live renderer process for one site.
pub struct Renderer {
    pub site: String,
    child: Child,
    r: BufReader<UnixStream>,
    w: BufWriter<UnixStream>,
    /// Fetches the broker refused (initiator site mismatch) — visible to tests and the audit log.
    pub denied: Vec<String>,
    /// Cross-site responses the broker withheld under ORB (readable types: HTML/XML/JSON).
    pub orb_blocked: Vec<String>,
}

impl Renderer {
    /// Spawn `exe` (the renderer binary) for `site`, handing it exactly one socket (fd 3) and nothing else.
    pub fn spawn(exe: &Path, site: &str) -> std::io::Result<Renderer> {
        Self::spawn_with(exe, site, &[])
    }

    /// As [`Renderer::spawn`] plus extra renderer args (`--no-sandbox` is the gate's red control, never used in production).
    pub fn spawn_with(exe: &Path, site: &str, extra: &[&str]) -> std::io::Result<Renderer> {
        let (broker_end, child_end) = UnixStream::pair()?;
        let cfd = child_end.as_raw_fd();
        let mut cmd = Command::new(exe);
        cmd.arg("--site")
            .arg(site)
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        unsafe {
            cmd.pre_exec(move || {
                // Put the socket at fd 3 (dup2 clears CLOEXEC on the new fd); every other fd is CLOEXEC in Rust.
                if libc::dup2(cfd, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        drop(child_end);
        let w = BufWriter::new(broker_end.try_clone()?);
        Ok(Renderer {
            site: site.to_string(),
            child,
            r: BufReader::new(broker_end),
            w,
            denied: vec![],
            orb_blocked: vec![],
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    fn dead(&mut self) -> RendererError {
        match self.child.wait() {
            Ok(st) => RendererError::Dead {
                code: st.code(),
                signal: st.signal(),
            },
            Err(e) => RendererError::Protocol(e.to_string()),
        }
    }

    pub fn send(&mut self, m: &Down) -> Result<(), RendererError> {
        proto::write(&mut self.w, m).map_err(|_| self.dead())
    }

    /// Send a request and serve the renderer's `Fetch`es until it answers with a terminal message.
    pub fn call(&mut self, m: &Down, fetcher: &mut dyn Fetcher) -> Result<Up, RendererError> {
        self.send(m)?;
        loop {
            let up: Up = match proto::read(&mut self.r) {
                Ok(Some(u)) => u,
                Ok(None) | Err(_) => return Err(self.dead()),
            };
            match up {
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
                Up::Net(req) => {
                    let reply = self.serve_net(req, fetcher);
                    self.send(&Down::Net(reply))?;
                }
                other => return Ok(other),
            }
        }
    }

    /// Re-validate and serve one seam request. The renderer is untrusted (I6): each request must be made on behalf of
    /// its own site, and a cross-site response a CORS reader could not see is withheld (ORB).
    pub fn serve_net(
        &mut self,
        req: manuk_net::transport::NetReq,
        fetcher: &mut dyn Fetcher,
    ) -> manuk_net::transport::NetReply {
        use manuk_net::transport::{NetReply, NetReq};
        let mine = |u: &str| site_of(u).as_deref() == Some(self.site.as_str());
        let (url, allowed) = match &req {
            NetReq::FetchFrom { url, initiator } => {
                (url.clone(), mine(initiator.as_deref().unwrap_or(url)))
            }
            NetReq::FetchDocument { url } => (url.clone(), mine(url)),
            NetReq::PostDocument { url, initiator, .. } => {
                (url.clone(), mine(initiator.as_deref().unwrap_or(url)))
            }
            NetReq::Request { url, initiator, .. } => {
                (url.clone(), initiator.as_deref().is_some_and(&mine))
            }
            NetReq::CorsPreflight {
                url, page_origin, ..
            } => (url.clone(), mine(page_origin)),
            NetReq::Streaming { url, initiator, .. } => (url.clone(), mine(initiator)),
        };
        if !allowed || url::Url::parse(&url).is_err() {
            self.denied.push(url);
            return NetReply::Denied("initiator is not this renderer's site".into());
        }
        let cross_site = !mine(&url);
        let reply = fetcher.net(req);
        if let NetReply::Response(w) = &reply {
            let hdr = |n: &str| {
                w.headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(n))
                    .map(|(_, v)| v.as_str())
            };
            let cors_ok = hdr("access-control-allow-origin").is_some();
            let nosniff = hdr("x-content-type-options")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff"));
            if cross_site
                && !cors_ok
                && orb::decide(hdr("content-type"), nosniff, w.status, &w.body) == orb::Orb::Block
            {
                self.orb_blocked.push(url);
                return NetReply::Denied("ORB".into());
            }
        }
        reply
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
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The set of live renderers, keyed by site. A crash of one is reported for that site only; the rest are untouched.
pub struct Broker {
    exe: std::path::PathBuf,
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
