//! manuk-net — the networking layer.
//!
//! Per CLAUDE.md we *reuse* the mature Rust networking stack: `tokio`, `hyper`,
//! `rustls` (pure-Rust TLS, no OpenSSL), with `webpki-roots` trust anchors.
//!
//! **P0.4 net redesign:** a process-global pooled `hyper_util::client::legacy::Client`
//! over a `hyper-rustls::HttpsConnector` (ALPN `h2,http/1.1`) — one stack that gives
//! connection pooling + Happy Eyeballs (B2), automatic HTTP/2 (B3), and a streamable
//! response body (B1). `Content-Encoding` (gzip/deflate/br) is decoded via
//! `async-compression` over the body stream.
//!
//! [`fetch`] is GET-with-redirects; [`request`] is a general single request (any
//! method/headers/body) used by API clients such as the agent's Groq backend.

use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
/// `pub` so callers (the shell's page-fetch pump) can build request bodies without a direct
/// `bytes` dependency.
pub use bytes::Bytes;
use futures_util::StreamExt;
use http_body_util::{BodyStream, Full};
use hyper::body::Incoming;
use hyper::header::{
    ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONTENT_ENCODING, LOCATION, USER_AGENT,
};
use hyper::Request;
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use tokio::io::AsyncReadExt;
use tokio_util::io::StreamReader;
use url::Url;

pub mod aia;
pub mod botauth;
pub mod cookies;
pub mod pq;
pub mod pqsig;

pub mod cors;
pub mod egress;
pub mod nettrace;
pub mod replay;
pub mod scope;
pub mod seal;
pub mod secrets;
pub mod storage_state;
pub mod taint;
pub mod transport;
/// E7 storage layer — RFC 6265 cookie jar.
pub mod webstorage;

/// IndexedDB — the structured, origin-partitioned store the app web assumes exists.
pub mod idb;

/// The Cache API — `caches`, the request/response store the offline web is built on.
pub mod cachestorage;
pub mod ledger;
pub mod partition;

pub mod downloads;

pub mod multipart;

/// E7 storage layer — profile/container/site-partitioned cookies, localStorage, history.
pub mod storage;

/// E7 — SOCKS5 proxying (user-provided proxy; no bundled VPN).
pub mod proxy;

/// WebSocket transport (live chat, DMs, presence, cloud live-logs) — borrowed from
/// `tokio-tungstenite`, with our own ring-pinned TLS. See [`websocket::WebSocketConn`].
pub mod websocket;

/// Content-Security-Policy enforcement — `script-src`, the directive that carries CSP's whole
/// security argument. See [`csp::Csp`].
pub mod csp;

/// W4.E2 lean agent profile: defer image bodies, refuse tracker hosts.
pub mod lean;

/// E5 native content-blocking (feature `adblock`).
#[cfg(feature = "adblock")]
pub mod blocker;
/// W7.H3 human-mode EasyList+EasyPrivacy blocking (inert without `adblock`).
pub mod humanblock;

/// W7.H3.a.a.a: plain-host filter rules as hash tables (shared with `build.rs`).
#[cfg(feature = "adblock")]
#[allow(dead_code)] // the splitting half runs in build.rs; here only tests use it
mod hostsplit;

/// **Honest `User-Agent`** (F1) — truthful, never competitor mimicry (CLAUDE.md Axis
/// F). Form: `Mozilla/5.0 (<real-os>; <real-arch>) Manuk/<ver> (+standards)`. The
/// `Mozilla/5.0` prefix is the *universal* compatibility token (every engine + many
/// bots send it; it names no specific competitor); the OS/arch are the machine's
/// **real** values (`std::env::consts`), and the product token names Manuk + its real
/// version. **No** Chrome/Safari/Firefox spoofing, header-order copying, or JA3/JA4
/// mimicry — see the module policy + the `user_agent_is_honest` guard test.
pub fn user_agent() -> &'static str {
    static UA: OnceLock<String> = OnceLock::new();
    UA.get_or_init(|| {
        let os = match std::env::consts::OS {
            "linux" => "X11; Linux",
            "macos" => "Macintosh; macOS",
            "windows" => "Windows NT",
            other => other,
        };
        format!(
            "Mozilla/5.0 ({}; {}) Manuk/{} (+standards)",
            os,
            std::env::consts::ARCH,
            env!("CARGO_PKG_VERSION")
        )
    })
}

/// `Accept-Language` default (English; a real preference, not a fingerprint knob).
const ACCEPT_LANGUAGE_STR: &str = "en-US,en;q=0.9";

/// Maximum number of 3xx redirects to follow before giving up.
const MAX_REDIRECTS: usize = 10;

type NetConnector = HttpsConnector<HttpConnector<egress::GuardResolver>>;
type NetClient = Client<TimedConnector, Full<Bytes>>;

/// The pooled client's connector, wrapped so a NEW connection (DNS + TCP + TLS) is timed for
/// `MANUK_NET_TRACE`. Pure delegation otherwise.
#[derive(Clone)]
struct TimedConnector(NetConnector);

/// FL.P1.4.a.a.b.a: process-global IO instants (ns since `io_base`, 0 = unset) of the request on the
/// wire, to split `fetch_ttfb` into request-write / server-response / response-read. Valid for ONE
/// request in flight (the attribution bench is serial); reset by `send_raw` before each request.
static IO_WRITE_END: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static IO_READ_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// FL.P1.4.a.a.b.a.a: ENTRY of the FIRST >0-byte write call of the request (splits the write stage into hyper handoff + socket write).
static IO_WRITE_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// FL.P1.4.a.a.b.a.a.a: ENTRY of the first TimedIo call of any kind (read/write/flush) after the request was submitted = the
/// connection task's first poll (splits the handoff into task wake-up + in-task dispatch).
static IO_POLL_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// FL.P1.4.a.a.b.a.a.a.a: the first `Waker::wake` call on a hyper-spawned task after the request was submitted (stamped by
/// `ProbeExec`'s waker wrapper; splits ttfb_wake into submit -> wake() call and wake() -> first IO poll).
static TASK_WAKE_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// FL.P1.4.a.a.b.a.a.a.a.a.a.a: the first worker unpark (IO-driver / park return) after the first task wake, and the first
/// poll of a hyper-spawned task after that wake. Split `ttfb_wake_sched` into wake -> unpark, unpark -> task poll, poll -> IO poll.
static UNPARK_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static TASK_POLL_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a: the first worker park ENTRY (tokio `on_thread_park`) after the first task wake. Splits
/// `ttfb_sched_park` into busy (wake() -> park entry: the session thread still running other work) and idle (park entry -> unpark).
static PARK_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a: the first RETURN of the pooled `Client::request` future's poll after the first task wake
/// (stamped by `CallerProbe`). Splits `ttfb_sched_busy` into caller (wake() -> that poll returns: hyper send_request / pool code
/// the session thread runs after the submit) and rest (poll return -> connection task's first poll: the scheduler + other tasks).
static CALLER_EXIT_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a: the first RETURN of the session runtime's ROOT (`block_on`) future's poll after the caller's poll
/// returned (stamped by `RootProbe`). Splits `ttfb_busy_rest` into root (the outer session future's code after the request future
/// yields) and post (root poll returns -> park entry: scheduler maintenance + any spawned task polled first).
static ROOT_EXIT_FIRST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a: entry/exit of the `join` arm that runs `prewarm_js` (agent `load_url`) after the request future yields;
/// first stamp after wake() only. Splits `ttfb_rest_root` into `ttfb_root_prewarm` (exit - entry) and `ttfb_root_other`.
static PREWARM_ENTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PREWARM_EXIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a: ns of prewarm_js's sub-stages [engine_handle, global_eval, precompile], stored with the exit stamp.
static PREWARM_SUBS: [std::sync::atomic::AtomicU64; 4] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

/// Record prewarm_js's sub-stage durations (ns) under MANUK_PHASE_TIMING, same gating as [`phase_stamp_prewarm`].
pub fn phase_stamp_prewarm_subs(ns: [u64; 4]) {
    if phase_timing_on() && TASK_WAKE_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        for (a, v) in PREWARM_SUBS.iter().zip(ns) {
            a.store(v, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Stamp the prewarm arm's entry (`enter`) or exit under MANUK_PHASE_TIMING (no-op otherwise).
pub fn phase_stamp_prewarm(enter: bool) {
    if phase_timing_on() && TASK_WAKE_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        let a = if enter { &PREWARM_ENTER } else { &PREWARM_EXIT };
        let _ = a.compare_exchange(
            0,
            io_now_ns(),
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// Wraps the session runtime's root future (mcp session_loop); under MANUK_PHASE_TIMING stamps `ROOT_EXIT_FIRST`.
pub struct RootProbe<F>(pub F);
impl<F: std::future::Future> std::future::Future for RootProbe<F> {
    type Output = F::Output;
    fn poll(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<F::Output> {
        // SAFETY: structural pin projection of the only field; never moved out.
        let inner = unsafe { self.map_unchecked_mut(|s| &mut s.0) };
        let r = inner.poll(cx);
        if phase_timing_on() && CALLER_EXIT_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            let _ = ROOT_EXIT_FIRST.compare_exchange(
                0,
                io_now_ns(),
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        r
    }
}

/// Wraps the caller's request future; under MANUK_PHASE_TIMING stamps `CALLER_EXIT_FIRST` when a poll returns after the wake.
struct CallerProbe<F>(F);
impl<F: std::future::Future + Unpin> std::future::Future for CallerProbe<F> {
    type Output = F::Output;
    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<F::Output> {
        let r = std::pin::Pin::new(&mut self.0).poll(cx);
        if phase_timing_on() && TASK_WAKE_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            let _ = CALLER_EXIT_FIRST.compare_exchange(
                0,
                io_now_ns(),
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        r
    }
}

/// Tokio `on_thread_park` hook for the session runtime (MANUK_PHASE_TIMING only; a no-op otherwise).
pub fn phase_park_hook() -> Option<fn()> {
    fn stamp() {
        if TASK_WAKE_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            let _ = PARK_FIRST.compare_exchange(
                0,
                io_now_ns(),
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
    phase_timing_on().then_some(stamp as fn())
}

/// Tokio `on_thread_unpark` hook for the session runtime (MANUK_PHASE_TIMING only; a no-op otherwise).
pub fn phase_unpark_hook() -> Option<fn()> {
    fn stamp() {
        if TASK_WAKE_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            let _ = UNPARK_FIRST.compare_exchange(
                0,
                io_now_ns(),
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
    phase_timing_on().then_some(stamp as fn())
}

fn phase_timing_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MANUK_PHASE_TIMING").is_some())
}

struct StampWaker(std::task::Waker);
impl std::task::Wake for StampWaker {
    fn wake(self: std::sync::Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        let _ = TASK_WAKE_FIRST.compare_exchange(
            0,
            io_now_ns(),
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        );
        self.0.wake_by_ref();
    }
}

/// Polls `inner` with a waker that stamps `TASK_WAKE_FIRST` (only when MANUK_PHASE_TIMING is set).
struct WakeProbe<F>(std::pin::Pin<Box<F>>);
impl<F: std::future::Future> std::future::Future for WakeProbe<F> {
    type Output = F::Output;
    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<F::Output> {
        if TASK_WAKE_FIRST.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            let _ = TASK_POLL_FIRST.compare_exchange(
                0,
                io_now_ns(),
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        let w = std::task::Waker::from(std::sync::Arc::new(StampWaker(cx.waker().clone())));
        let mut cx2 = std::task::Context::from_waker(&w);
        self.0.as_mut().poll(&mut cx2)
    }
}

/// `TokioExecutor` that, under MANUK_PHASE_TIMING, wraps each spawned hyper task in a `WakeProbe`.
#[derive(Clone)]
struct ProbeExec(TokioExecutor);
impl<F> hyper::rt::Executor<F> for ProbeExec
where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
{
    fn execute(&self, fut: F) {
        if phase_timing_on() {
            self.0.execute(WakeProbe(Box::pin(fut)));
        } else {
            self.0.execute(fut);
        }
    }
}

fn io_poll_stamp() {
    if IO_POLL_FIRST.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        let _ = IO_POLL_FIRST.compare_exchange(
            0,
            io_now_ns(),
            std::sync::atomic::Ordering::Relaxed,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

fn io_now_ns() -> u64 {
    static BASE: OnceLock<std::time::Instant> = OnceLock::new();
    BASE.get_or_init(std::time::Instant::now)
        .elapsed()
        .as_nanos() as u64
        + 1
}

/// Pure-delegation IO wrapper that stamps the last write completion and the first read after it.
struct TimedIo<T>(T);

impl<T: hyper::rt::Read + Unpin> hyper::rt::Read for TimedIo<T> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: hyper::rt::ReadBufCursor<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        io_poll_stamp();
        let r = std::pin::Pin::new(&mut self.0).poll_read(cx, buf);
        if r.is_ready() && IO_WRITE_END.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            let _ = IO_READ_FIRST.compare_exchange(
                0,
                io_now_ns(),
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        r
    }
}

impl<T: hyper::rt::Write + Unpin> hyper::rt::Write for TimedIo<T> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        io_poll_stamp();
        let t0 = io_now_ns();
        let r = std::pin::Pin::new(&mut self.0).poll_write(cx, buf);
        if matches!(r, std::task::Poll::Ready(Ok(n)) if n > 0)
            && IO_READ_FIRST.load(std::sync::atomic::Ordering::Relaxed) == 0
        {
            let t = io_now_ns();
            let _ = IO_WRITE_FIRST.compare_exchange(
                0,
                t0,
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
            IO_WRITE_END.store(t, std::sync::atomic::Ordering::Relaxed);
        }
        r
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        io_poll_stamp();
        std::pin::Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
    }
    fn is_write_vectored(&self) -> bool {
        self.0.is_write_vectored()
    }
    fn poll_write_vectored(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bufs: &[std::io::IoSlice<'_>],
    ) -> std::task::Poll<std::io::Result<usize>> {
        io_poll_stamp();
        let t0 = io_now_ns();
        let r = std::pin::Pin::new(&mut self.0).poll_write_vectored(cx, bufs);
        if matches!(r, std::task::Poll::Ready(Ok(n)) if n > 0)
            && IO_READ_FIRST.load(std::sync::atomic::Ordering::Relaxed) == 0
        {
            let t = io_now_ns();
            let _ = IO_WRITE_FIRST.compare_exchange(
                0,
                t0,
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
            );
            IO_WRITE_END.store(t, std::sync::atomic::Ordering::Relaxed);
        }
        r
    }
}

impl<T: hyper_util::client::legacy::connect::Connection>
    hyper_util::client::legacy::connect::Connection for TimedIo<T>
{
    fn connected(&self) -> hyper_util::client::legacy::connect::Connected {
        self.0.connected()
    }
}

impl tower_service::Service<hyper::Uri> for TimedConnector {
    type Response = TimedIo<<NetConnector as tower_service::Service<hyper::Uri>>::Response>;
    type Error = <NetConnector as tower_service::Service<hyper::Uri>>::Error;
    type Future = std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self::Response, Self::Error>> + Send>,
    >;

    fn poll_ready(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, uri: hyper::Uri) -> Self::Future {
        let fut = self.0.call(uri.clone());
        let clock = CONNECT_CLOCK.try_with(|c| c.clone()).ok();
        Box::pin(async move {
            let t = std::time::Instant::now();
            let r = fut.await;
            let elapsed = t.elapsed();
            if let Some(c) = &clock {
                c.store(
                    elapsed.as_nanos() as u64,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
            mark_origin_known_key(&format!(
                "{}://{}:{}",
                uri.scheme_str().unwrap_or("https"),
                uri.host().unwrap_or("").to_ascii_lowercase(),
                uri.port_u16()
                    .unwrap_or(if uri.scheme_str() == Some("http") {
                        80
                    } else {
                        443
                    })
            ));
            if nettrace::enabled() {
                nettrace::emit(
                    "connect",
                    &format!("{}\t{}", uri.host().unwrap_or(""), elapsed.as_micros()),
                );
            }
            r.map(TimedIo)
        })
    }
}

/// The process-global pooled client. Cheap to clone; reuses idle connections
/// (default 90s keep-alive), so sequential same-origin fetches skip the TLS
/// handshake.
/// The process-global HTTPS connector, shared by the pooled [`client`] and the
/// [`Preconnector`]. Cloning it shares the same `Arc<rustls::ClientConfig>` — so a
/// preconnect's TLS handshake populates the **same session cache** the real
/// navigation resumes from (a warm preconnect saves the TLS round-trips even though
/// the raw socket itself is not adopted by the pool).
fn connector() -> NetConnector {
    static CONN: OnceLock<NetConnector> = OnceLock::new();
    CONN.get_or_init(|| build_connector(true)).clone()
}

/// The embedder's own connector (LLM endpoint etc.): same TLS config, no egress guard.
fn trusted_connector() -> NetConnector {
    static CONN: OnceLock<NetConnector> = OnceLock::new();
    CONN.get_or_init(|| build_connector(false)).clone()
}

fn build_connector(guarded: bool) -> NetConnector {
    // Install a rustls crypto provider once (idempotent).
    pq::install_default();
    let mut http = HttpConnector::new_with_resolver(egress::GuardResolver { guarded });
    http.enforce_http(false);
    hyper_rustls::HttpsConnectorBuilder::new()
        .with_tls_config(aia::client_config())
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .wrap_connector(http)
}

/// **THE async runtime. Singular. (METHODOLOGY Part 25.1.)**
///
/// There should be exactly one Tokio runtime, one Rayon pool, for the life of the process — created
/// once at startup and reused. The shell was building **two** multi-threaded runtimes: one in `main`
/// and one in `App`. On a 32-thread machine that is 64 worker threads, two schedulers and ~128MB of
/// stacks, for a browser that needs one of each.
///
/// The canonical failure this guards against is worse and is the reason for the gate rather than a
/// one-off fix: a runtime created *per navigation* or *per search*. That is invisible at idle,
/// invisible in a profile of a single action, and lethal after an hour of browsing — precisely the
/// shape of the wheel-event clone regression, one layer up the stack. `G_RUNTIME_COUNT` asserts the
/// instantiation count stays FLAT across a scripted session, so "one runtime" is a measured fact and
/// not an architectural intention.
pub static RUNTIME_INSTANTIATIONS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        RUNTIME_INSTANTIATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("the process-wide async runtime")
    })
}

/// **`SETTINGS_MAX_HEADER_LIST_SIZE` — the largest response header block we will accept.**
///
/// `h2`'s default is **16 KiB**, and a response whose headers exceed it is not truncated or
/// downgraded: the client sends `RST_STREAM(PROTOCOL_ERROR)` and the request fails. The page does not
/// load slowly or partially. It does not load.
///
/// **That is a whole class of sites, and it presented as somebody else's problem.** `playhop.com` — a
/// HEAD site of `corpus-v2.tsv` — booked `unreachable` in the tick-657 sweep, which the instrument
/// then attributed out loud to *"a corpus or network problem, not a rendering one"*. `curl` fetched
/// it in 2.5s and 978 KB. The trace says exactly where it went:
///
/// ```text
///   connected to [2a02:6b8::549]:443 · TLS ok · h2 ok · request sent
///   h2::proto::streams::recv: stream error REQUEST_HEADER_FIELDS_TOO_LARGE
///                             -- recv_headers: frame is over size; stream=StreamId(1)
///   send_reset(reason=PROTOCOL_ERROR, initiator=Library)
/// ```
///
/// `initiator=Library` is the confession: **we** reset the stream. Any origin that answers with a
/// large header block — a long `Set-Cookie` ladder, a fat CSP, a `Link:` preload list, the ordinary
/// output of a session-heavy portal — is unreachable to this browser and reads as a dead host.
///
/// 256 KiB is **Chrome's announced value**, and the North Star's rule applies unchanged: on
/// capability, Chromium is the ceiling to MATCH. This is not a tuning knob picked to make one site
/// work; it is the number the web is built against.
pub const HTTP2_MAX_HEADER_LIST_SIZE: u32 = 256 * 1024;

fn client() -> &'static NetClient {
    static CLIENT: OnceLock<NetClient> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder(ProbeExec(TokioExecutor::new()))
            .http2_max_header_list_size(HTTP2_MAX_HEADER_LIST_SIZE)
            .build(TimedConnector(connector()))
    })
}

fn trusted_client() -> &'static NetClient {
    static CLIENT: OnceLock<NetClient> = OnceLock::new();
    CLIENT.get_or_init(|| {
        Client::builder(ProbeExec(TokioExecutor::new()))
            .http2_max_header_list_size(HTTP2_MAX_HEADER_LIST_SIZE)
            .build(TimedConnector(trusted_connector()))
    })
}

tokio::task_local! {
    /// Set around embedder-originated requests (no page initiator): exempt from the egress guard.
    static TRUSTED: ();
    /// FL.P1.4.a.a: set around one hyper request so `TimedConnector` can hand back the time its NEW
    /// connection took (0 when the request rode a pooled connection). Read by `send_raw_timed`.
    static CONNECT_CLOCK: std::sync::Arc<std::sync::atomic::AtomicU64>;
    /// FL.P1.4.a.a.a: as `CONNECT_CLOCK`, for the DNS resolve inside the connect (`GuardResolver`).
    pub(crate) static RESOLVE_CLOCK: std::sync::Arc<std::sync::atomic::AtomicU64>;
}

/// FL.P1.4.a.a: the stage clocks of ONE document fetch (`fetch_document_or_download`, the document
/// path), read by the agent's phase log. The stages partition the fetch wall exactly: `pre_send +
/// connect + ttfb + body + post` equals the time spent inside `fetch_document_or_download`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DocStages {
    /// Everything before the bytes of the header exchange: cache/replay lookups, redirect joins, the
    /// cookie read and store, and `send_raw`'s own pre-send checks (scope, taint, ledger, headers,
    /// Web Bot Auth signing).
    pub pre_send: std::time::Duration,
    /// The DNS, TCP and TLS of a NEW connection, summed over redirect hops; zero when pooled.
    pub connect: std::time::Duration,
    /// FL.P1.4.a.a.a: the DNS resolve inside `connect` (`GuardResolver`, lookup + egress filter).
    pub resolve: std::time::Duration,
    /// Request handed to hyper until the response head arrives, excluding the connect.
    pub ttfb: std::time::Duration,
    /// FL.P1.4.a.a.b.a: `ttfb` = `ttfb_write + ttfb_server + ttfb_read` (summed over hops). Write: request
    /// handed to hyper until the last request byte left the socket (connect excluded). Server: that
    /// moment until the first response byte was read. Read: first response byte until the head reached
    /// the caller (parse + task handoff).
    pub ttfb_write: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a: `ttfb_write` = `ttfb_handoff + ttfb_sock`. Handoff: request given to hyper until the
    /// first request byte write (connect excluded). Sock: first write until the last.
    pub ttfb_handoff: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a: `ttfb_handoff` = `ttfb_wake + ttfb_dispatch`. Wake: request submitted until the connection task's
    /// first IO poll. Dispatch: that poll until the first request byte write.
    pub ttfb_wake: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a: `ttfb_wake` = `ttfb_wake_call + ttfb_wake_sched`. Call: submitted -> first `Waker::wake` on the
    /// spawned task. Sched: that call -> the task's first IO poll (runtime scheduling + thread wake-up).
    pub ttfb_wake_call: std::time::Duration,
    pub ttfb_wake_sched: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a.a.a.a: `ttfb_wake_sched` = park + runq + task. Park: wake() -> the worker's first unpark (IO-driver
    /// return); runq: that unpark -> the spawned task's poll entry (other ready work first); task: poll entry -> first IO poll.
    pub ttfb_sched_park: std::time::Duration,
    pub ttfb_sched_busy: std::time::Duration,
    pub ttfb_sched_idle: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a: `ttfb_sched_busy` = `ttfb_busy_caller` (wake() -> the request future's poll returns) + `ttfb_busy_rest`.
    pub ttfb_busy_caller: std::time::Duration,
    pub ttfb_busy_rest: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a: `ttfb_busy_rest` = `ttfb_rest_root` (caller poll returns -> root future poll returns) + `ttfb_rest_post`.
    pub ttfb_rest_root: std::time::Duration,
    pub ttfb_rest_post: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a: `ttfb_rest_root` = `ttfb_root_prewarm` (the join's prewarm_js arm) + `ttfb_root_other`.
    pub ttfb_root_prewarm: std::time::Duration,
    pub ttfb_root_other: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a: `ttfb_root_prewarm` = engine_handle + global_eval + precompile + other.
    pub ttfb_pw_engine: std::time::Duration,
    pub ttfb_pw_global: std::time::Duration,
    /// FL.P1.4.a.a.b.a.a.a.a.a.a.a.a.a.a.a.a.a: `ttfb_pw_global` = JS_NewGlobalObject (`gnew`) + evaluate_script("0") (`geval`).
    pub ttfb_pw_gnew: std::time::Duration,
    pub ttfb_pw_geval: std::time::Duration,
    pub ttfb_pw_precompile: std::time::Duration,
    pub ttfb_pw_other: std::time::Duration,
    pub ttfb_sched_runq: std::time::Duration,
    pub ttfb_sched_task: std::time::Duration,
    pub ttfb_dispatch: std::time::Duration,
    pub ttfb_sock: std::time::Duration,
    pub ttfb_server: std::time::Duration,
    pub ttfb_read: std::time::Duration,
    /// Response head to the last body byte (decode included).
    pub body: std::time::Duration,
    /// Head-to-body glue (status, headers, download check) and the post-body bookkeeping (cache put,
    /// replay record).
    pub post: std::time::Duration,
}

/// The stage clocks of the most recent document fetch, or `None` if it did not reach the wire (a cache
/// or replay hit, a download, a `file:` URL). Written at the document return of
/// `fetch_document_or_download`; the agent reads it right after that fetch completes.
static LAST_DOC_STAGES: std::sync::Mutex<Option<DocStages>> = std::sync::Mutex::new(None);

pub fn last_document_stages() -> Option<DocStages> {
    LAST_DOC_STAGES.lock().ok().and_then(|g| *g)
}

/// The clocks of one `send_raw` call, returned to its caller.
#[derive(Debug, Clone, Copy, Default)]
struct SendClock {
    connect: std::time::Duration,
    resolve: std::time::Duration,
    req: std::time::Duration,
    io_write: std::time::Duration,
    io_handoff: std::time::Duration,
    io_wake: std::time::Duration,
    io_wake_call: std::time::Duration,
    io_wake_sched: std::time::Duration,
    io_sched_park: std::time::Duration,
    io_sched_busy: std::time::Duration,
    io_sched_idle: std::time::Duration,
    io_busy_caller: std::time::Duration,
    io_busy_rest: std::time::Duration,
    io_rest_root: std::time::Duration,
    io_rest_post: std::time::Duration,
    io_root_prewarm: std::time::Duration,
    io_root_other: std::time::Duration,
    io_pw_engine: std::time::Duration,
    io_pw_global: std::time::Duration,
    io_pw_gnew: std::time::Duration,
    io_pw_geval: std::time::Duration,
    io_pw_precompile: std::time::Duration,
    io_pw_other: std::time::Duration,
    io_sched_runq: std::time::Duration,
    io_sched_task: std::time::Duration,
    io_dispatch: std::time::Duration,
    io_sock: std::time::Duration,
    io_server: std::time::Duration,
    io_read: std::time::Duration,
}

/// The negotiated HTTP version of a response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpVersion {
    Http09,
    Http10,
    Http11,
    Http2,
    Http3,
    Other,
}

impl From<hyper::Version> for HttpVersion {
    fn from(v: hyper::Version) -> Self {
        match v {
            hyper::Version::HTTP_09 => HttpVersion::Http09,
            hyper::Version::HTTP_10 => HttpVersion::Http10,
            hyper::Version::HTTP_11 => HttpVersion::Http11,
            hyper::Version::HTTP_2 => HttpVersion::Http2,
            hyper::Version::HTTP_3 => HttpVersion::Http3,
            _ => HttpVersion::Other,
        }
    }
}

/// A fetched HTTP response. `body` is already `Content-Encoding`-decoded.
#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    /// The URL the body came from (after any redirects).
    pub final_url: Url,
    pub http_version: HttpVersion,
}

impl Response {
    /// Value of a response header, case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Body decoded as UTF-8 (lossy), for JSON/text where the charset is known-UTF-8.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Body decoded to a `String` using the **WHATWG charset sniff** (D4):
    /// BOM → HTTP `Content-Type` charset → `<meta>` prescan (first 1024 bytes) →
    /// `chardetng` detector → UTF-8 default. Use this for HTML documents.
    pub fn decoded_text(&self) -> String {
        self.decoded_text_named().0
    }

    /// The decoded body **and the canonical name of the encoding it came from** — see
    /// [`charset::decode_html_named`].
    pub fn decoded_text_named(&self) -> (String, &'static str) {
        let ct = self.header("content-type");
        charset::decode_html_named(&self.body, ct)
    }
}

/// Charset detection + decoding per the WHATWG Encoding Standard (reuses
/// `encoding_rs` for decode and `chardetng` for the legacy fallback detector).
pub mod charset {
    use encoding_rs::{Encoding, UTF_8};

    /// Decode HTML `bytes` to a `String` following the WHATWG sniff order.
    pub fn decode_html(bytes: &[u8], content_type: Option<&str>) -> String {
        decode_html_named(bytes, content_type).0
    }

    /// The same decode, **and the canonical name of the encoding it decoded FROM**.
    ///
    /// `sniff` computed this every time and every caller threw it away, which is why
    /// `document.characterSet` was a hardcoded `"UTF-8"`: the question is not what we decoded *to*
    /// (always UTF-8 internally) but what the bytes *were*, and that is a different string on every
    /// legacy page. `Encoding::name()` is the Encoding Standard's canonical spelling — `IBM866`,
    /// `ISO-8859-5`, `windows-1252` — which is exactly what the DOM is specified to report, case and
    /// all.
    pub fn decode_html_named(bytes: &[u8], content_type: Option<&str>) -> (String, &'static str) {
        let enc = sniff(bytes, content_type);
        let (text, _, _) = enc.decode(bytes);
        (text.into_owned(), enc.name())
    }

    /// Pick the encoding: BOM → Content-Type charset → `<meta>` prescan → detector.
    pub fn sniff(bytes: &[u8], content_type: Option<&str>) -> &'static Encoding {
        // 1. BOM.
        if let Some((enc, _)) = Encoding::for_bom(bytes) {
            return enc;
        }
        // 2. HTTP Content-Type charset.
        if let Some(label) = content_type.and_then(charset_from_content_type) {
            if let Some(enc) = Encoding::for_label(label.as_bytes()) {
                return enc;
            }
        }
        // 3. <meta> prescan of the first 1024 bytes.
        if let Some(enc) = meta_prescan(&bytes[..bytes.len().min(1024)]) {
            return enc;
        }
        // 4. chardetng detector fallback.
        let mut det = chardetng::EncodingDetector::new();
        det.feed(bytes, true);
        let guess = det.guess(None, true);
        if guess != UTF_8 {
            return guess;
        }
        // 5. Default.
        UTF_8
    }

    fn charset_from_content_type(ct: &str) -> Option<String> {
        ct.split(';').find_map(|part| {
            let part = part.trim();
            let rest = part.strip_prefix("charset=").or_else(|| {
                part.to_ascii_lowercase()
                    .starts_with("charset=")
                    .then(|| &part[8..])
            })?;
            Some(rest.trim().trim_matches('"').to_string())
        })
    }

    /// Minimal `<meta charset>` / `<meta http-equiv=content-type>` prescan.
    fn meta_prescan(head: &[u8]) -> Option<&'static Encoding> {
        let text = String::from_utf8_lossy(head).to_ascii_lowercase();
        let mut search = text.as_str();
        while let Some(pos) = search.find("<meta") {
            let tag_end = search[pos..]
                .find('>')
                .map(|e| pos + e)
                .unwrap_or(search.len());
            let tag = &search[pos..tag_end];
            // <meta charset="...">
            if let Some(cs) = attr_value(tag, "charset") {
                if let Some(enc) = Encoding::for_label(cs.as_bytes()) {
                    return Some(enc);
                }
            }
            // <meta http-equiv="content-type" content="...; charset=...">
            if tag.contains("http-equiv") {
                if let Some(content) = attr_value(tag, "content") {
                    if let Some(label) = charset_from_content_type(&content) {
                        if let Some(enc) = Encoding::for_label(label.as_bytes()) {
                            return Some(enc);
                        }
                    }
                }
            }
            search = &search[tag_end.min(search.len())..];
        }
        None
    }

    fn attr_value(tag: &str, attr: &str) -> Option<String> {
        let idx = tag.find(&format!("{attr}="))? + attr.len() + 1;
        let rest = tag[idx..].trim_start();
        let val = if let Some(q) = rest.strip_prefix('"') {
            q.split('"').next()?
        } else if let Some(q) = rest.strip_prefix('\'') {
            q.split('\'').next()?
        } else {
            rest.split([' ', '/', '>']).next()?
        };
        Some(val.trim().to_string())
    }
}

/// A minimal in-memory HTTP cache (a subset of RFC 9111): fresh `GET` `200` responses
/// with an explicit freshness lifetime (`Cache-Control: max-age` / `s-maxage`) are stored
/// and served without a network round-trip until they go stale. Responses with no explicit lifetime
/// but a `Last-Modified` get a heuristic one (10% of its age, W4.E3.b). Deliberately omitted for now
/// (documented, not faked): `Vary`.
mod http_cache {
    use super::Response;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    struct Entry {
        response: Response,
        stored: Instant,
        fresh_for: Duration,
        /// The `ETag` the response carried, if any — echoed back as `If-None-Match` once the
        /// entry goes stale, so the server can answer `304` instead of resending the body.
        etag: Option<String>,
        /// The `Last-Modified` date, echoed back as `If-Modified-Since` — the weaker validator,
        /// used only when there is no `ETag`, exactly as a real browser prefers.
        last_modified: Option<String>,
    }

    /// The cache is **partitioned by top-level site** (W4.E3): the key is `(partition, url)`, so a
    /// resource one site fetched is invisible to another site asking for the same URL (a cross-site
    /// timing/history probe stays a miss). `partition` is `storage::site_of` of the initiating
    /// top-level page, or of the URL itself for a top-level navigation.
    fn key(part: &str, url: &str) -> String {
        format!("{part}\u{0}{url}")
    }

    fn store() -> &'static Mutex<HashMap<String, Entry>> {
        static S: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// A still-fresh cached response for `url`, if any. Freshness only — a stale-but-revalidatable
    /// entry is deliberately declined here so the caller goes to the wire; [`revalidation_headers`]
    /// is what turns that trip into a conditional request.
    pub fn get(part: &str, url: &str) -> Option<Response> {
        if crate::replay::is_replay() {
            return None; // replay answers from the recording, never from a (possibly different) cache
        }
        ensure_loaded(part, url);
        let map = store().lock().ok()?;
        let e = map.get(&key(part, url))?;
        (e.stored.elapsed() < e.fresh_for).then(|| e.response.clone())
    }

    /// The `ETag` / `Last-Modified` validators carried by a response, trimmed and de-blanked.
    fn validators(response: &Response) -> (Option<String>, Option<String>) {
        let pick = |name| {
            response
                .header(name)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        (pick("etag"), pick("last-modified"))
    }

    /// Cache `response` for `url` when it is storable — a `GET`-implied `200` that is not
    /// `no-store`/`private`. An entry is kept in **two** cases, and this is the change that makes
    /// revalidation possible: (1) it is *fresh* (a positive `max-age`), served directly by [`get`];
    /// or (2) it is immediately stale (`no-cache`, `max-age=0`, or no lifetime at all) **but carries
    /// a validator** — kept not to serve blind, but so the next request can ask "still current?" with
    /// an `If-None-Match`/`If-Modified-Since` and take a `304` instead of re-downloading the body.
    /// A response with neither a lifetime nor a validator is still dropped, exactly as before.
    pub fn put(part: &str, url: &str, response: &Response) {
        if response.status != 200 {
            return;
        }
        let cc = response
            .header("cache-control")
            .unwrap_or("")
            .to_ascii_lowercase();
        if cc.contains("no-store") || cc.contains("private") {
            return;
        }
        let (etag, last_modified) = validators(response);
        // Freshness lifetime, in precedence order (RFC 7234 §5.3): `no-cache` forces revalidation (a
        // zero lifetime, not a refusal to store — `get` declines it, `revalidation_headers` uses it);
        // then `Cache-Control` `max-age`/`s-maxage`; then the `Expires` header, the older absolute-date
        // freshness signal a great many CDNs and static-asset servers still send *instead of* a
        // `max-age`. `Expires` is converted to a lifetime-from-now here, so a past or unparseable date
        // is simply a zero lifetime — stale, and revalidatable iff it carried a validator.
        // Then, with neither, a *heuristic* lifetime (RFC 9111 §4.2.2): 10% of the time since `Last-Modified`,
        // so a long-unchanged static asset (a stylesheet, a script, an image) is served without a round-trip.
        // A response carrying an `Expires` header is never heuristic: an unparseable `Expires` is already expired.
        let lifetime = if cc.contains("no-cache") {
            0
        } else if let Some(secs) = max_age(&cc) {
            secs
        } else if response.header("expires").is_some() {
            expires_secs(response)
        } else {
            heuristic_secs(response)
        };
        // The `Age` header is how long the response has ALREADY sat in a shared cache (a CDN) before
        // reaching us, so its remaining freshness is `lifetime - age`, not the whole lifetime (RFC 7234
        // §4.2.3). Without this, a `max-age=300` object a CDN reports as `Age: 290` would be treated as
        // fresh for a full 5 minutes here when the origin considers it good for only 10 more seconds —
        // serving content the origin already thinks is stale. An `Age` >= the lifetime lands at 0
        // (stale), still revalidatable iff it carried a validator.
        let fresh_secs = lifetime.saturating_sub(age_secs(response));
        if fresh_secs == 0 && etag.is_none() && last_modified.is_none() {
            return;
        }
        let entry = Entry {
            response: response.clone(),
            stored: Instant::now(),
            fresh_for: Duration::from_secs(fresh_secs),
            etag,
            last_modified,
        };
        if let Some(dir) = disk_dir() {
            disk_write(&dir, part, url, &entry);
        }
        if let Ok(mut map) = store().lock() {
            map.insert(key(part, url), entry);
        }
    }

    /// Conditional-request headers for a **stale-but-revalidatable** stored entry, or empty when
    /// there is nothing to revalidate. Empty in three cases: no entry, the entry is still *fresh*
    /// (the caller already short-circuited through [`get`], so revalidating would be wasted), or the
    /// entry carries no validator. `ETag` wins over `Last-Modified` when both are present, but both
    /// are sent — a server keyed on either can then answer `304`.
    pub fn revalidation_headers(part: &str, url: &str) -> Vec<(String, String)> {
        ensure_loaded(part, url);
        let Ok(map) = store().lock() else {
            return Vec::new();
        };
        let Some(e) = map.get(&key(part, url)) else {
            return Vec::new();
        };
        if e.stored.elapsed() < e.fresh_for {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Some(tag) = &e.etag {
            out.push(("if-none-match".to_string(), tag.clone()));
        }
        if let Some(lm) = &e.last_modified {
            out.push(("if-modified-since".to_string(), lm.clone()));
        }
        out
    }

    /// A `304 Not Modified` says the stored body is still current. Refresh the entry's freshness
    /// (from the `304`'s own `Cache-Control` if it carries one, else keep the prior lifetime), adopt
    /// any validator the `304` restated, and hand back the **stored** body as a normal response — the
    /// whole point being that no body crossed the wire. `None` when there is nothing stored to
    /// revalidate against (a `304` we cannot honour, which should not happen but must not panic).
    pub fn note_revalidated(part: &str, url: &str, not_modified: &Response) -> Option<Response> {
        ensure_loaded(part, url);
        let mut map = store().lock().ok()?;
        let e = map.get_mut(&key(part, url))?;
        e.stored = Instant::now();
        let cc = not_modified
            .header("cache-control")
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(secs) = max_age(&cc) {
            e.fresh_for = Duration::from_secs(secs);
        }
        let (etag, last_modified) = validators(not_modified);
        if etag.is_some() {
            e.etag = etag;
        }
        if last_modified.is_some() {
            e.last_modified = last_modified;
        }
        if let Some(dir) = disk_dir() {
            disk_write(&dir, part, url, e);
        }
        Some(e.response.clone())
    }

    /// The `Expires` header expressed as a freshness lifetime in seconds *from now* — 0 when the
    /// header is absent, unparseable, or already in the past. Converting the absolute deadline to a
    /// relative lifetime at store time (the entry was just stored, so now ≈ stored) lets `Expires`
    /// slot into the same `stored + fresh_for` model `max-age` uses, with no second clock.
    fn expires_secs(response: &Response) -> u64 {
        let Some(raw) = response.header("expires") else {
            return 0;
        };
        let Some(when) = crate::cookies::parse_http_date(raw) else {
            return 0;
        };
        when.duration_since(std::time::SystemTime::now())
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// The heuristic freshness lifetime: 10% of (`Date` - `Last-Modified`), in seconds. `Date` defaults to
    /// now when absent. 0 when there is no parseable `Last-Modified`, or it is not in the past of `Date`.
    fn heuristic_secs(response: &Response) -> u64 {
        let Some(lm) = response
            .header("last-modified")
            .and_then(crate::cookies::parse_http_date)
        else {
            return 0;
        };
        let date = response
            .header("date")
            .and_then(crate::cookies::parse_http_date)
            .unwrap_or_else(std::time::SystemTime::now);
        date.duration_since(lm)
            .map(|d| d.as_secs() / 10)
            .unwrap_or(0)
    }

    /// The `Age` header — seconds the response has already spent in an upstream shared cache — as a
    /// plain integer, 0 when absent or unparseable. Subtracted from the freshness lifetime so a
    /// CDN-aged response is not treated as newer than the origin considers it.
    fn age_secs(response: &Response) -> u64 {
        response
            .header("age")
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0)
    }

    /// Parse `max-age`/`s-maxage` (seconds) from a lowercased `Cache-Control` value.
    fn max_age(cc: &str) -> Option<u64> {
        for directive in ["s-maxage=", "max-age="] {
            if let Some(i) = cc.find(directive) {
                let rest = &cc[i + directive.len()..];
                let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = n.parse::<u64>() {
                    return Some(v);
                }
            }
        }
        None
    }

    // ---- on-disk store (W4.E3) -------------------------------------------------------------
    // Opt-in: `$MANUK_HTTP_CACHE_DIR`. One file per (partition, url): a 4-byte big-endian header
    // length, a JSON header, then the body. The header repeats the partition and URL and a load
    // verifies both, so a filename-hash collision (or a file moved between partitions) is a miss,
    // never a cross-site hit. Freshness is stored as wall-clock seconds since the epoch because an
    // `Instant` does not survive the process.

    pub fn disk_dir() -> Option<std::path::PathBuf> {
        std::env::var_os("MANUK_HTTP_CACHE_DIR")
            .filter(|d| !d.is_empty())
            .map(std::path::PathBuf::from)
    }

    fn unix_now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn fnv64(seed: u64, bytes: &[u8]) -> u64 {
        bytes
            .iter()
            .fold(seed, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
    }

    fn disk_path(dir: &std::path::Path, part: &str, url: &str) -> std::path::PathBuf {
        let k = key(part, url);
        let h1 = fnv64(0xcbf29ce484222325, k.as_bytes());
        let h2 = fnv64(0x9e3779b97f4a7c15, k.as_bytes());
        dir.join(format!("{h1:016x}{h2:016x}"))
    }

    fn version_name(v: crate::HttpVersion) -> &'static str {
        use crate::HttpVersion::*;
        match v {
            Http09 => "0.9",
            Http10 => "1.0",
            Http11 => "1.1",
            Http2 => "2",
            Http3 => "3",
            Other => "other",
        }
    }

    fn version_of(s: &str) -> crate::HttpVersion {
        use crate::HttpVersion::*;
        match s {
            "0.9" => Http09,
            "1.0" => Http10,
            "1.1" => Http11,
            "2" => Http2,
            "3" => Http3,
            _ => Other,
        }
    }

    fn disk_write(dir: &std::path::Path, part: &str, url: &str, e: &Entry) {
        let elapsed = e.stored.elapsed().as_secs();
        let head = serde_json::json!({
            "part": part,
            "url": url,
            "status": e.response.status,
            "headers": e.response.headers,
            "final_url": e.response.final_url.as_str(),
            "version": version_name(e.response.http_version),
            "stored_unix": unix_now().saturating_sub(elapsed),
            "fresh_secs": e.fresh_for.as_secs(),
            "etag": e.etag,
            "last_modified": e.last_modified,
        })
        .to_string();
        let mut buf = Vec::with_capacity(4 + head.len() + e.response.body.len());
        buf.extend_from_slice(&(head.len() as u32).to_be_bytes());
        buf.extend_from_slice(head.as_bytes());
        buf.extend_from_slice(&e.response.body);
        let path = disk_path(dir, part, url);
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        // Write-then-rename so a concurrent reader never sees a torn file.
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, &buf).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    fn disk_read(dir: &std::path::Path, part: &str, url: &str) -> Option<Entry> {
        let buf = std::fs::read(disk_path(dir, part, url)).ok()?;
        let n = u32::from_be_bytes(buf.get(..4)?.try_into().ok()?) as usize;
        let head: serde_json::Value = serde_json::from_slice(buf.get(4..4 + n)?).ok()?;
        if head["part"].as_str()? != part || head["url"].as_str()? != url {
            return None;
        }
        let headers: Vec<(String, String)> =
            serde_json::from_value(head["headers"].clone()).ok()?;
        let age = unix_now().saturating_sub(head["stored_unix"].as_u64()?);
        let stored = Instant::now()
            .checked_sub(Duration::from_secs(age))
            .unwrap_or_else(Instant::now);
        Some(Entry {
            response: Response {
                status: head["status"].as_u64()? as u16,
                headers,
                body: bytes::Bytes::copy_from_slice(buf.get(4 + n..)?),
                final_url: url::Url::parse(head["final_url"].as_str()?).ok()?,
                http_version: version_of(head["version"].as_str()?),
            },
            stored,
            fresh_for: Duration::from_secs(head["fresh_secs"].as_u64()?),
            etag: head["etag"].as_str().map(str::to_string),
            last_modified: head["last_modified"].as_str().map(str::to_string),
        })
    }

    /// Pull a disk entry into memory when memory has none (a previous process wrote it).
    fn ensure_loaded(part: &str, url: &str) {
        let Some(dir) = disk_dir() else { return };
        let k = key(part, url);
        if store().lock().map(|m| m.contains_key(&k)).unwrap_or(true) {
            return;
        }
        if let Some(e) = disk_read(&dir, part, url) {
            if let Ok(mut m) = store().lock() {
                m.entry(k).or_insert(e);
            }
        }
    }

    /// Test/probe seam: the disk read with an explicit directory and no memory layer.
    #[cfg(test)]
    pub fn disk_get(dir: &std::path::Path, part: &str, url: &str) -> Option<Response> {
        disk_read(dir, part, url)
            .filter(|e| e.stored.elapsed() < e.fresh_for)
            .map(|e| e.response)
    }

    #[cfg(test)]
    pub fn disk_put(dir: &std::path::Path, part: &str, url: &str, r: &Response) {
        let e = Entry {
            response: r.clone(),
            stored: Instant::now(),
            fresh_for: Duration::from_secs(300),
            etag: None,
            last_modified: None,
        };
        disk_write(dir, part, url, &e);
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        const P: &str = "e.test";
        use crate::HttpVersion;
        use bytes::Bytes;
        use url::Url;

        fn resp(cc: &str) -> Response {
            Response {
                status: 200,
                headers: vec![("cache-control".into(), cc.into())],
                body: Bytes::from_static(b"x"),
                final_url: Url::parse("https://e.test/a.css").unwrap(),
                http_version: HttpVersion::Http11,
            }
        }

        #[test]
        fn a_cross_site_probe_is_a_miss_in_memory_and_on_disk() {
            let u = "https://cdn.test/lib.js";
            put("a.test", u, &resp("max-age=300"));
            assert!(get("a.test", u).is_some(), "same partition hits");
            assert!(
                get("b.test", u).is_none(),
                "another top-level site must miss"
            );
            let dir = std::env::temp_dir().join(format!("manuk-hc-{}", std::process::id()));
            disk_put(&dir, "a.test", u, &resp("max-age=300"));
            assert!(
                disk_get(&dir, "a.test", u).is_some(),
                "disk: same partition hits"
            );
            assert!(
                disk_get(&dir, "b.test", u).is_none(),
                "disk: cross-site probe misses"
            );
            // A file copied into another partition's slot is rejected by the identity check.
            std::fs::copy(disk_path(&dir, "a.test", u), disk_path(&dir, "b.test", u)).unwrap();
            assert!(
                disk_get(&dir, "b.test", u).is_none(),
                "disk: a moved file is not trusted"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn disk_entry_round_trips_and_expires() {
            let dir = std::env::temp_dir().join(format!("manuk-hc2-{}", std::process::id()));
            let u = "https://e.test/rt.css";
            let mut r = resp("max-age=300");
            r.body = Bytes::from_static(b"BODY\x00\xff");
            disk_put(&dir, "e.test", u, &r);
            let got = disk_get(&dir, "e.test", u).unwrap();
            assert_eq!(got.body.as_ref(), b"BODY\x00\xff");
            assert_eq!(got.header("cache-control"), Some("max-age=300"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn caches_fresh_and_skips_uncacheable() {
            let u = "https://e.test/max-age";
            put(P, u, &resp("max-age=300"));
            assert!(
                get(P, u).is_some(),
                "fresh max-age response is served from cache"
            );

            put(P, "https://e.test/nostore", &resp("no-store, max-age=300"));
            assert!(
                get(P, "https://e.test/nostore").is_none(),
                "no-store is not cached"
            );

            put(P, "https://e.test/zero", &resp("max-age=0"));
            assert!(
                get(P, "https://e.test/zero").is_none(),
                "max-age=0 is not cached"
            );
        }

        /// A `200` with no `Cache-Control`, a `Date` and a `Last-Modified` `years_before` the `Date` (a fixed
        /// anchor, so the test does not depend on the wall clock).
        fn dated(url: &str, extra: &[(&str, &str)], last_modified: &str) -> Response {
            let mut headers = vec![
                (
                    "date".to_string(),
                    "Wed, 01 Nov 2026 00:00:00 GMT".to_string(),
                ),
                ("last-modified".to_string(), last_modified.to_string()),
            ];
            headers.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
            Response {
                status: 200,
                headers,
                body: Bytes::from_static(b"x"),
                final_url: Url::parse(url).unwrap(),
                http_version: HttpVersion::Http11,
            }
        }

        #[test]
        fn heuristic_freshness_is_ten_percent_of_age_since_last_modified() {
            // Last-Modified 1000 days before Date: heuristic lifetime 100 days, so a fresh hit.
            let u = "https://h.test/static.css";
            put(P, u, &dated(u, &[], "Thu, 10 Feb 2024 00:00:00 GMT"));
            assert!(get(P, u).is_some(), "10% heuristic lifetime serves a hit");
            // Last-Modified only just before Date: 10% of seconds is 0 — stale, not cached blind.
            let v = "https://h.test/fresh.css";
            put(P, v, &dated(v, &[], "Wed, 01 Nov 2026 00:00:00 GMT"));
            assert!(get(P, v).is_none(), "a zero heuristic lifetime is stale");
        }

        #[test]
        fn heuristic_never_overrides_an_explicit_lifetime_or_expires() {
            let a = "https://h.test/zero-max-age";
            put(
                P,
                a,
                &dated(
                    a,
                    &[("cache-control", "max-age=0")],
                    "Thu, 10 Feb 2024 00:00:00 GMT",
                ),
            );
            assert!(
                get(P, a).is_none(),
                "explicit max-age=0 beats the heuristic"
            );
            let b = "https://h.test/past-expires";
            put(
                P,
                b,
                &dated(
                    b,
                    &[("expires", "Sun, 06 Nov 1994 08:49:37 GMT")],
                    "Thu, 10 Feb 2024 00:00:00 GMT",
                ),
            );
            assert!(get(P, b).is_none(), "a past Expires beats the heuristic");
            let c = "https://h.test/no-validator";
            let mut r = dated(c, &[], "");
            r.headers.retain(|(k, _)| k != "last-modified");
            put(P, c, &r);
            assert!(
                get(P, c).is_none(),
                "no Last-Modified means no heuristic lifetime"
            );
        }

        #[test]
        fn revalidates_stale_entry_with_etag_and_serves_304() {
            // A response that is immediately stale (`max-age=0`) but carries an `ETag` is STORED for
            // revalidation — not discarded — even though the fresh-only `get` declines it.
            let u = "https://e.test/revalidate";
            let mut r = resp("max-age=0");
            r.headers.push(("etag".into(), "\"v1\"".into()));
            r.body = Bytes::from_static(b"ORIGINAL");
            put(P, u, &r);

            assert!(
                get(P, u).is_none(),
                "a max-age=0 entry is never served fresh"
            );

            // ...but it is revalidatable: the next request must carry the stored ETag.
            let cond = revalidation_headers(P, u);
            assert!(
                cond.iter()
                    .any(|(k, v)| k == "if-none-match" && v == "\"v1\""),
                "a stale ETag entry yields an If-None-Match conditional header, got {cond:?}"
            );

            // The server answers `304 Not Modified` (no body); the stored body is reused, and the
            // 304's own `max-age=60` refreshes the entry back to fresh.
            let not_modified = Response {
                status: 304,
                headers: vec![("cache-control".into(), "max-age=60".into())],
                body: Bytes::new(),
                final_url: Url::parse(u).unwrap(),
                http_version: HttpVersion::Http11,
            };
            let served = note_revalidated(P, u, &not_modified).expect("304 reuses the stored body");
            assert_eq!(
                served.body.as_ref(),
                b"ORIGINAL",
                "the cached body is served, not re-downloaded"
            );
            assert!(
                get(P, u).is_some(),
                "the 304's max-age refreshed the entry to fresh"
            );
        }

        #[test]
        fn no_cache_with_last_modified_revalidates_via_if_modified_since() {
            // `no-cache` = store-but-always-revalidate. With a `Last-Modified` and no `ETag`, the
            // conditional falls back to `If-Modified-Since`, exactly as a real browser prefers.
            let u = "https://e.test/lastmod";
            let mut r = resp("no-cache");
            r.headers.push((
                "last-modified".into(),
                "Wed, 21 Oct 2099 07:28:00 GMT".into(),
            ));
            put(P, u, &r);
            assert!(
                get(P, u).is_none(),
                "no-cache is never served without revalidating"
            );
            let cond = revalidation_headers(P, u);
            assert!(
                cond.iter().any(|(k, v)| k == "if-modified-since"
                    && v == "Wed, 21 Oct 2099 07:28:00 GMT"),
                "a no-cache entry with Last-Modified revalidates via If-Modified-Since, got {cond:?}"
            );
        }

        #[test]
        fn expires_header_provides_freshness_when_no_max_age() {
            // A response with only an `Expires` far in the future (no Cache-Control) is fresh — the
            // older freshness signal a great many static-asset servers still send.
            let u = "https://e.test/expires-future";
            let mut r = resp("");
            r.headers = vec![("expires".into(), "Sun, 06 Nov 2099 08:49:37 GMT".into())];
            put(P, u, &r);
            assert!(
                get(P, u).is_some(),
                "a future Expires makes the entry fresh"
            );

            // `Cache-Control: max-age` OUTRANKS `Expires` (RFC 7234 §5.3): a past Expires next to a
            // positive max-age is still fresh.
            let u2 = "https://e.test/maxage-wins";
            let mut r2 = resp("max-age=300");
            r2.headers
                .push(("expires".into(), "Sun, 06 Nov 1994 08:49:37 GMT".into()));
            put(P, u2, &r2);
            assert!(get(P, u2).is_some(), "max-age wins over a past Expires");
        }

        #[test]
        fn past_expires_is_stale_but_revalidatable_with_a_validator() {
            // A past `Expires` is a zero lifetime — stale — but if the response carried a validator it
            // is still kept for revalidation, composing with the ETag path.
            let u = "https://e.test/expires-past";
            let mut r = resp("");
            r.headers = vec![
                ("expires".into(), "Sun, 06 Nov 1994 08:49:37 GMT".into()),
                ("etag".into(), "\"e9\"".into()),
            ];
            put(P, u, &r);
            assert!(get(P, u).is_none(), "a past Expires is not fresh");
            assert!(
                revalidation_headers(P, u)
                    .iter()
                    .any(|(k, v)| k == "if-none-match" && v == "\"e9\""),
                "a stale-by-Expires entry with an ETag is still revalidatable"
            );

            // A past Expires with NO validator is dropped entirely — nothing to serve, nothing to
            // revalidate.
            let u2 = "https://e.test/expires-past-novalidator";
            let mut r2 = resp("");
            r2.headers = vec![("expires".into(), "Sun, 06 Nov 1994 08:49:37 GMT".into())];
            put(P, u2, &r2);
            assert!(get(P, u2).is_none());
            assert!(revalidation_headers(P, u2).is_empty());
        }

        #[test]
        fn age_header_reduces_remaining_freshness() {
            // A CDN-aged response is fresh only for `max-age - Age`. max-age=100, Age=90 → ~10s left,
            // so it is still fresh right now (the test runs in well under 10s).
            let u = "https://e.test/age-partial";
            let mut r = resp("max-age=100");
            r.headers.push(("age".into(), "90".into()));
            put(P, u, &r);
            assert!(
                get(P, u).is_some(),
                "max-age=100 with Age=90 is still fresh (~10s left)"
            );

            // max-age=100, Age=200 → the object is already older than its lifetime → stale on arrival.
            // With no validator it is not even stored.
            let u2 = "https://e.test/age-expired";
            let mut r2 = resp("max-age=100");
            r2.headers.push(("age".into(), "200".into()));
            put(P, u2, &r2);
            assert!(
                get(P, u2).is_none(),
                "an Age past the max-age lifetime is stale on arrival, not served fresh"
            );

            // ...and an over-aged response WITH a validator is kept for revalidation, composing with
            // the ETag path.
            let u3 = "https://e.test/age-expired-etag";
            let mut r3 = resp("max-age=100");
            r3.headers.push(("age".into(), "200".into()));
            r3.headers.push(("etag".into(), "\"a1\"".into()));
            put(P, u3, &r3);
            assert!(get(P, u3).is_none(), "over-aged is not fresh");
            assert!(
                revalidation_headers(P, u3)
                    .iter()
                    .any(|(k, v)| k == "if-none-match" && v == "\"a1\""),
                "an over-aged entry with an ETag is still revalidatable"
            );
        }

        #[test]
        fn stale_entry_without_a_validator_is_not_stored() {
            // The original guarantee holds: an uncacheable response with no validator is neither
            // served fresh nor revalidatable — there is nothing to condition a request on.
            let u = "https://e.test/novalidator";
            put(P, u, &resp("max-age=0"));
            assert!(get(P, u).is_none());
            assert!(
                revalidation_headers(P, u).is_empty(),
                "nothing to revalidate without a validator"
            );
        }
    }
}

/// Fetch `url` with GET, following redirects. `url` must be an absolute
/// `http`/`https` URL. A still-fresh in-memory cache entry (see [`http_cache`]) short-
/// circuits the network round-trip.
/// **Every request has a deadline.** There was none — not a connect timeout, not a read timeout,
/// nothing — and the consequence is not subtle: one subresource that completes its TCP handshake and
/// then never answers stalls the `join_all` that fetches the page's stylesheets or images until the
/// *kernel* gives up, which is minutes. The tab is frozen for the whole of it.
///
/// This is not an exotic failure. It is the ordinary condition of the real web: ad hosts, trackers,
/// analytics beacons and geoblocked CDNs blackhole connections constantly, and a browser that waits
/// for them is a browser that cannot open the pages people actually visit. Measured on
/// w3schools.com: **37.8s** for us against Chromium's 12.5s on the identical page, with the whole
/// difference sitting in subresource fetches nobody was ever going to get an answer from.
///
/// A browser's contract is that the page renders. A subresource is an *enhancement* — if it does not
/// arrive in time, the page renders without it, exactly as Chromium does. It is never allowed to
/// hold the document hostage.
///
/// `MANUK_NET_TIMEOUT_MS` overrides; the default is deliberately well under human patience.
pub fn request_timeout() -> std::time::Duration {
    static T: OnceLock<std::time::Duration> = OnceLock::new();
    *T.get_or_init(|| {
        let ms = std::env::var("MANUK_NET_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(8_000);
        std::time::Duration::from_millis(ms)
    })
}

/// **Part 22.3: no URL is fetched twice for one navigation.** A duplicate fetch is both a
/// performance bug and a correctness risk (two copies of a resource can disagree). Counted here so
/// the claim is a measurement rather than an assertion.
pub static FETCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static FETCH_DUPES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Requests that actually reached the **network** — past the HTTP cache. `FETCHES` counts calls;
/// this counts bandwidth. They are different numbers and only one of them is a browser's problem.
pub static NET_REQUESTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The same URL put on the wire **twice** in one navigation. This is the one that must be zero.
pub static NET_DUPES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// W3.5.a: a process-wide, monotonically increasing id for every request that reaches the wire, and
/// the ids issued since the last [`take_request_ids`]. Ids are never reused and never reset, so a
/// caller can attribute requests to the call that issued them by draining before and after it.
static REQ_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static REQ_ISSUED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
/// A caller that never drains must not grow this without bound: past the cap the oldest half goes.
const REQ_ISSUED_CAP: usize = 65_536;
fn issue_request_id() {
    let id = REQ_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    let mut v = REQ_ISSUED.lock().unwrap();
    if v.len() >= REQ_ISSUED_CAP {
        v.drain(..REQ_ISSUED_CAP / 2);
    }
    v.push(id);
}
/// The wire request ids issued since the last call, oldest first. Draining is the take-since API:
/// `take_request_ids()` before a call discards strangers, `take_request_ids()` after it is the call's
/// own requests. Ids are process-global, so two calls running at once can see each other's requests.
pub fn take_request_ids() -> Vec<u64> {
    std::mem::take(&mut *REQ_ISSUED.lock().unwrap())
}
static NETWORKED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();
/// Per-URL locks, so two concurrent callers for one URL make ONE request. See `fetch`.
#[allow(clippy::type_complexity)]
static INFLIGHT: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
> = std::sync::OnceLock::new();
static SEEN: OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = OnceLock::new();
/// URLs that FAILED during this navigation. A failure remembered is a fetch not repeated; see
/// `fetch`. Cleared per navigation, so a reload really does retry.
static FAILED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();

/// **Per-host connection permits — the thing that makes a page's images ARRIVE.**
///
/// Every subresource phase in `manuk-page` is an unbounded `join_all` over its whole worklist, and
/// nothing below it bounded them either: N images meant N simultaneous sockets. On a real page that
/// is not a tuning detail, it is a **loss of content**, and the number is not close. Measured on
/// `mangago.me` (a corpus-v2 HEAD site): 173 images issued at once, **26 arrived**. The other 147
/// did not fail slowly or partially — all of them ran out the 8s subresource deadline *while queued
/// behind our own stampede*, and `FAILED` then remembered each one, so within that navigation they
/// were never asked for again. The page rendered 85% imageless.
///
/// The server was never the problem, which is what makes this ours: the same host answers a single
/// request for one of those images in **0.52s with a 200**, and 27 of them fetched concurrently by
/// `curl` all succeed in 3.2s. We were the only thing failing.
///
/// So the deadline was measuring the wrong interval. A request's clock is meant to bound *the
/// server's* slowness; it was instead being consumed by our own queue, which converts a healthy
/// origin into a dead one. The permit is what puts the clock back on the server: a request waits
/// here without a deadline running, and `fetch_with_deadline` starts only once it actually goes to
/// the wire. Total waiting is bounded a level up, by `manuk-page`'s load budget — which is the right
/// place for it, because "how long may this PAGE take" is a page question, not a socket question.
///
/// Six per host is Chromium's HTTP/1.1 limit, and it is deliberately not larger. This is a case
/// where doing *less* concurrently gets *more* content, sooner, so there is no capability being
/// traded for speed here — both move the same way. HTTP/2 multiplexes over one pooled connection, so
/// an h2 origin is bounded by its own stream limits well before it reaches this number.
///
/// `MANUK_MAX_CONNS_PER_HOST` overrides. The document is NOT subject to this: `fetch_document` does
/// not route through `fetch_scoped`, so the thing the user came for never waits behind a tracker.
#[allow(clippy::type_complexity)]
static HOST_PERMITS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Semaphore>>>,
> = std::sync::OnceLock::new();

/// Concurrent connections allowed per origin. `MANUK_MAX_CONNS_PER_HOST` overrides; 0 disables the
/// cap entirely, which exists so the gate can prove the cap is what changes the outcome.
///
/// **Deliberately NOT memoised**, unlike `request_timeout` — `document_timeout` is not either, and
/// for the same reason: a gate has to be able to run the capped and uncapped arms in one process to
/// show that the cap is what moves the number. A `OnceLock` here would let whichever arm ran first
/// decide for both, which is precisely the defect `g_load_document.rs` documents at its head. The
/// read is a process-env lookup against a network round-trip; it does not show up.
pub fn max_conns_per_host() -> usize {
    std::env::var("MANUK_MAX_CONNS_PER_HOST")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6)
}

/// The permit-holder for one origin, or `None` when the cap is disabled or the URL has no host
/// (`file:`, `data:` — neither touches a socket, so neither should hold a socket permit).
///
/// **Keyed by (scheme, host, port), not by host.** That is what a connection limit is actually
/// about — a socket to `:443` is not a socket to `:8080`, and two origins that merely share a
/// hostname must not queue behind one another.
fn host_permit_for(url: &str) -> Option<std::sync::Arc<tokio::sync::Semaphore>> {
    let n = max_conns_per_host();
    if n == 0 {
        return None;
    }
    let key = permit_origin_key(url)?;
    let map = HOST_PERMITS.get_or_init(Default::default);
    let mut g = map.lock().unwrap();
    Some(
        g.entry(key)
            .or_insert_with(|| std::sync::Arc::new(tokio::sync::Semaphore::new(n)))
            .clone(),
    )
}

fn permit_origin_key(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    Some(format!(
        "{}://{host}:{}",
        u.scheme(),
        u.port_or_known_default().unwrap_or(0)
    ))
}

/// Longest a request waits for its origin's first request to answer before going out regardless.
const PROBE_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

/// Per origin: (has a connection been established or the first request answered, leader taken,
/// waiters' wake-up).
#[allow(clippy::type_complexity)]
static ORIGIN_PROBES: std::sync::OnceLock<
    std::sync::Mutex<
        std::collections::HashMap<String, (bool, bool, std::sync::Arc<tokio::sync::Notify>)>,
    >,
> = std::sync::OnceLock::new();

/// Returns once this request may go out: immediately for the origin's first request (the leader) or
/// a known origin; otherwise when the leader's connection is up, capped at [`PROBE_WAIT`].
async fn origin_probe(url: &str) {
    if max_conns_per_host() == 0 {
        return;
    }
    let Some(key) = permit_origin_key(url) else {
        return;
    };
    let notify = {
        let mut g = ORIGIN_PROBES.get_or_init(Default::default).lock().unwrap();
        let e = g
            .entry(key)
            .or_insert_with(|| (false, false, Default::default()));
        if e.0 {
            return;
        }
        if !e.1 {
            e.1 = true; // this request is the leader
            return;
        }
        e.2.clone()
    };
    let waiting = notify.notified();
    tokio::pin!(waiting);
    // Enable before the re-check so a wake-up between the check and the await is not lost.
    waiting.as_mut().enable();
    let known = ORIGIN_PROBES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .get(&permit_origin_key(url).unwrap_or_default())
        .map(|e| e.0)
        .unwrap_or(true);
    if !known {
        let _ = tokio::time::timeout(PROBE_WAIT, waiting).await;
    }
}

fn mark_origin_known_key(key: &str) {
    if let Some(e) = ORIGIN_PROBES
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .get_mut(key)
    {
        e.0 = true;
        e.2.notify_waiters();
    }
}

fn mark_origin_known(url: &str) {
    if let Some(key) = permit_origin_key(url) {
        mark_origin_known_key(&key);
    }
}

/// Concurrent streams allowed on an origin once it has answered over HTTP/2.
const H2_STREAMS_PER_HOST: usize = 64;

/// **An origin that spoke HTTP/2 is not an HTTP/1.1 origin, and the 6-connection cap was written for
/// the latter.** Six is Chromium's HTTP/1.1 socket limit; h2 multiplexes every request over one
/// connection, so holding an h2 origin to six in-flight streams serialised a page's fonts and images
/// into waves for no benefit. The first response that comes back `HTTP/2.0` widens that origin's
/// semaphore (once) to [`H2_STREAMS_PER_HOST`]; an origin never seen to speak h2 keeps the cap.
fn note_http_version(url: &str, v: HttpVersion) {
    // An explicit cap below the default (`MANUK_MAX_CONNS_PER_HOST=1`, the serialising mutant the gate
    // uses) is an instruction, not a default to widen.
    if v != HttpVersion::Http2 || max_conns_per_host() < 6 {
        return;
    }
    static WIDENED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    let Some(key) = permit_origin_key(url) else {
        return;
    };
    if !WIDENED
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .insert(key)
    {
        return;
    }
    if let Some(sem) = host_permit_for(url) {
        sem.add_permits(H2_STREAMS_PER_HOST.saturating_sub(max_conns_per_host()));
    }
}

/// How long after a successful fetch a repeat request in the same navigation reuses it unconditionally.
const NAV_REUSE_WINDOW: std::time::Duration = std::time::Duration::from_secs(10);

type NavRecent =
    std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Response)>>;
static NAV_RECENT: std::sync::OnceLock<NavRecent> = std::sync::OnceLock::new();

/// Only document SUBRESOURCES are remembered — styles, scripts, fonts, images. A `fetch()` of a JSON
/// or text endpoint is data the page may be polling, and must always reach the wire.
fn nav_reusable(r: &Response) -> bool {
    // A dead subresource answers 404 every time; asking again within the navigation only repeats it.
    if r.status == 404 || r.status == 410 {
        return true;
    }
    if r.status != 200 {
        return false;
    }
    let ct = r.header("content-type").unwrap_or("").to_ascii_lowercase();
    ct.contains("css")
        || ct.contains("javascript")
        || ct.contains("ecmascript")
        || ct.starts_with("font/")
        || ct.contains("font")
        || ct.starts_with("image/")
}

fn nav_recent_put(url: &str, r: &Response) {
    if nav_reusable(r) {
        let m = NAV_RECENT.get_or_init(Default::default);
        m.lock()
            .unwrap()
            .insert(url.to_string(), (std::time::Instant::now(), r.clone()));
    }
}

fn nav_recent_get(url: &str) -> Option<Response> {
    let m = NAV_RECENT.get_or_init(Default::default).lock().unwrap();
    let (at, r) = m.get(url)?;
    (at.elapsed() < NAV_REUSE_WINDOW).then(|| r.clone())
}

pub fn fetch_stats() -> (usize, usize) {
    (
        FETCHES.load(std::sync::atomic::Ordering::Relaxed),
        FETCH_DUPES.load(std::sync::atomic::Ordering::Relaxed),
    )
}
/// **START A NAVIGATION: forget what the LAST one could not fetch.**
///
/// The per-navigation state here is `FAILED` (the negative cache), `NETWORKED` and `SEEN` (wire
/// accounting) and `INFLIGHT` (the single-flight locks). `FAILED`'s own doc comment has said
/// *"Cleared per navigation, so a reload really does retry"* since it was written — and **nothing on
/// the navigation path ever cleared it.** The only callers of `reset_fetch_stats` were one gate and
/// one unrelated `manuk-wpt` subcommand, so in the shell, in `Page::load_async` and in the fidelity
/// sweep the negative cache was effectively **per-PROCESS**.
///
/// **What that costs, measured on `www.agoda.com` (tick 683).** Three consecutive navigations in one
/// process, same document, and the pattern is 100% reproducible:
///
/// ```text
///   draw 1   external scripts ms=1072   ->  65 paths shared with Chrome   SHAPE 50.8%
///   draw 2   external scripts ms=   9   ->  10 paths shared               SHAPE 10.0%
///   draw 3   external scripts ms=   4   ->  10 paths shared               SHAPE 10.0%
/// ```
///
/// The first load exhausts its budget on some script fetches, those URLs land in `FAILED`, and **every
/// later navigation in that process refuses to retry them** — 9ms instead of 1072ms, the app never
/// boots, and 55 of 65 shared elements vanish. Silently: not one warning is logged, because from the
/// fetch layer's point of view this is the feature working.
///
/// Beyond the sweep it is worse: **pressing reload on a page that half-loaded gives you the same half
/// load, for the life of the process.** That is precisely what the doc comment promised would not
/// happen.
///
/// Separate from [`reset_fetch_stats`] on purpose: the COUNTERS are what `G_DEDUP` reads, and a
/// navigation that zeroed them would erase the measurement of itself. This clears caches, not
/// accounting. The POSITIVE HTTP cache is deliberately untouched — a navigation should still be served
/// what it already has; only the record of failure is per-navigation.
pub fn begin_navigation() {
    if let Some(m) = NETWORKED.get() {
        m.lock().unwrap().clear();
    }
    if let Some(m) = INFLIGHT.get() {
        m.lock().unwrap().clear();
    }
    if let Some(m) = SEEN.get() {
        m.lock().unwrap().clear();
    }
    if let Some(m) = FAILED.get() {
        m.lock().unwrap().clear();
    }
}

pub fn reset_fetch_stats() {
    FETCHES.store(0, std::sync::atomic::Ordering::Relaxed);
    FETCH_DUPES.store(0, std::sync::atomic::Ordering::Relaxed);
    NET_REQUESTS.store(0, std::sync::atomic::Ordering::Relaxed);
    NET_DUPES.store(0, std::sync::atomic::Ordering::Relaxed);
    lean::reset_stats();
    if let Some(m) = NETWORKED.get() {
        m.lock().unwrap().clear();
    }
    if let Some(m) = INFLIGHT.get() {
        m.lock().unwrap().clear();
    }
    if let Some(m) = SEEN.get() {
        m.lock().unwrap().clear();
    }
    if let Some(m) = NAV_RECENT.get() {
        m.lock().unwrap().clear();
    }
    // The negative cache is per-NAVIGATION. Pressing reload must genuinely retry a dead subresource —
    // that is what the user is asking for when they press it.
    if let Some(m) = FAILED.get() {
        m.lock().unwrap().clear();
    }
}

pub async fn fetch(url: &str) -> Result<Response> {
    fetch_from(url, None).await
}

/// As [`fetch`], but the request is a **subresource / script-initiated** GET made by the page at
/// `initiator` (its document URL). Carries the same HTTP cache, single-flight coalescer and
/// per-navigation negative cache, and additionally applies `SameSite` at the cookie step: a
/// cross-site `fetch()` withholds `Lax`/`Strict` cookies. `initiator` that fails to parse falls
/// back to the un-scoped [`fetch`] behaviour rather than dropping the request.
pub async fn fetch_from(url: &str, initiator: Option<&str>) -> Result<Response> {
    if let Some(t) = transport::active_for("fetch_from") {
        let req = transport::NetReq::FetchFrom {
            url: url.to_string(),
            initiator: initiator.map(str::to_string),
        };
        return transport::response_of(t.start(req).await);
    }
    let init = initiator.and_then(|s| Url::parse(s).ok());
    fetch_scoped(url, init.as_ref()).await
}

/// The HTTP-cache partition for a request: the registrable site of the initiating top-level page,
/// or of the URL itself for a top-level navigation (no initiator).
fn partition_of(url: &str, initiator: Option<&Url>) -> String {
    match initiator {
        Some(i) => storage::site_of(i),
        None => Url::parse(url)
            .map(|u| storage::site_of(&u))
            .unwrap_or_default(),
    }
}

/// A `data:` URL (RFC 2397) as a response: the bytes are in the string, so no socket is opened.
/// FL.H1.3: without this every `<script src="data:…">` failed as "external script fetch failed"
/// (instagram.com ships 42 of them), where Chrome runs it.
fn data_url_response(url: &str) -> Result<Response> {
    let parsed = Url::parse(url).context("bad data: URL")?;
    let rest = &parsed.as_str()["data:".len()..];
    let (meta, data) = rest
        .split_once(',')
        .context("malformed data: URL (no comma)")?;
    let data = data.split('#').next().unwrap_or(data);
    let mut bytes = Vec::with_capacity(data.len());
    let b = data.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = |j: usize| b.get(j).and_then(|&c| (c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                bytes.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    let mut mime = meta.trim();
    let is_base64 = mime.to_ascii_lowercase().ends_with(";base64");
    if is_base64 {
        use base64::Engine as _;
        mime = &mime[..mime.len() - ";base64".len()];
        bytes.retain(|c| !c.is_ascii_whitespace());
        bytes = base64::engine::general_purpose::STANDARD
            .decode(&bytes)
            .context("bad base64 in data: URL")?;
    }
    let mime = if mime.is_empty() {
        "text/plain;charset=US-ASCII"
    } else {
        mime
    };
    Ok(Response {
        status: 200,
        headers: vec![("content-type".into(), mime.into())],
        body: bytes.into(),
        final_url: parsed,
        http_version: HttpVersion::Other,
    })
}

async fn fetch_scoped(url: &str, initiator: Option<&Url>) -> Result<Response> {
    if url.starts_with("data:") {
        return data_url_response(url);
    }
    if humanblock::blocks(url, initiator.map(|u| u.as_str())) {
        bail!("content blocker: {url}");
    }
    if lean::is_tracker(url) {
        lean::note_refused(url);
        bail!("lean profile: tracker host not fetched: {url}");
    }
    FETCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let repeat = {
        let seen = SEEN.get_or_init(Default::default);
        let mut g = seen.lock().unwrap();
        !g.insert(url.to_string())
    };

    // **A subresource that FAILED is not retried within the same navigation.**
    //
    // A successful response is remembered by `http_cache`, so a second `fetch()` of it costs nothing.
    // A *failure* was remembered by nothing — so a dead URL went to the wire again for every caller
    // that asked, and on a page whose preload scanner warms a URL the loader then fetches anyway, that
    // is two network attempts for one dead resource. Multiply by a news front page's several hundred
    // blocked trackers and six render rounds and you get the storm G_DEDUP was written to kill
    // (nytimes: 813 fetches, 507 duplicate).
    //
    // Remembering the "no" is exactly what a browser does: it will not re-resolve a DNS failure six
    // times while loading one page. The set is cleared per navigation (`reset_fetch_stats`), so a
    // reload genuinely retries — which is the behaviour a user expects from pressing reload.
    if repeat {
        FETCH_DUPES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tracing::debug!(%url, "DUPLICATE FETCH for one navigation");
        let failed = FAILED.get_or_init(Default::default);
        let known_bad = failed.lock().unwrap().contains(url);
        if known_bad {
            bail!("already failed this navigation (not retried): {url}");
        }
    }

    // **Single-flight: the same URL never goes to the wire twice CONCURRENTLY.**
    //
    // The negative cache above stops a *sequential* retry of a dead URL, but it cannot stop a race —
    // and a race is exactly what we have. The preload scanner fires a fetch for a stylesheet, the
    // loader fires its own moments later, and both pass every "have we already got this?" check
    // because neither has finished yet. Two connections, one resource. The HTTP cache does not save
    // you here: it is only populated *after* the first response lands.
    //
    // So the second caller takes the URL's lock and waits. By the time it wakes, the first has either
    // populated `http_cache` (success) or `FAILED` (failure), and the re-check below turns the second
    // request into a cache read. One resource, one connection — which is what "no duplicate loads"
    // has to mean if it means anything.
    let gate = {
        let map = INFLIGHT.get_or_init(Default::default);
        let mut g = map.lock().unwrap();
        g.entry(url.to_string()).or_default().clone()
    };
    let _held = gate.lock().await;

    // Re-check now that any in-flight request for this URL has completed.
    if let Some(cached) = http_cache::get(&partition_of(url, initiator), url) {
        return Ok(cached);
    }
    // **A resource this navigation has JUST fetched is not asked for again, fresh or not.** A
    // stylesheet served `no-cache` + `ETag` is stale the instant it lands, so the preload pass and
    // the loader 90 ms later each paid a conditional round trip (`books.toscrape.com`: the same two
    // CSS files, twice, the second pair a `304`). Chromium's per-document memory cache serves the
    // second user from the first fetch; this is that, bounded to a few seconds so a page polling
    // an endpoint with `fetch()` still revalidates.
    if repeat {
        if let Some(recent) = nav_recent_get(url) {
            return Ok(recent);
        }
    }
    if FAILED
        .get_or_init(Default::default)
        .lock()
        .unwrap()
        .contains(url)
    {
        bail!("already failed this navigation (not retried): {url}");
    }

    // **Take a connection permit for this host, and take it AFTER the single-flight gate.**
    //
    // The order is load-bearing in both directions. Taking it after the gate means a caller parked on
    // the URL lock is holding no permit, so it cannot starve the very request it is waiting for —
    // that is the deadlock this arrangement avoids by construction rather than by argument. And
    // taking it *before* `fetch_with_deadline` means the 8s clock starts when the request reaches the
    // wire, not when it joined the queue. Those two are the same line of code and the second is the
    // whole point: a deadline that runs while queued is a deadline on our own backlog, and it was
    // failing 147 of 173 images that the origin was answering in half a second.
    let _conn = match host_permit_for(url) {
        Some(sem) => {
            // Trace-only: stamp when this request starts waiting for a slot (`req` start is after it).
            if nettrace::enabled() {
                nettrace::emit("q", url);
            }
            sem.acquire_owned().await.ok()
        }
        None => None,
    };

    // **The first request to an origin goes alone, so the burst behind it rides its connection.**
    // The pooled client opens one connection per request that arrives before any connection exists,
    // and an h2 origin then has N connections where one would do (`en.wikipedia.org`: 10 opened,
    // Chrome opens 2) — each costing a TCP+TLS handshake. Requests that arrive while the origin is
    // still unknown wait for the first one's response head, for at most [`PROBE_WAIT`] (a dead host
    // must not serialise the page behind its timeout), then go out in parallel as before.
    origin_probe(url).await;

    let out = fetch_with_deadline(url, request_timeout(), initiator).await;
    mark_origin_known(url);
    if let Ok(r) = &out {
        // Wire bytes are counted where the body is read off the network (`send_once`, and the
        // document path in `fetch_document_or_download`), not here: this point also sees a stored
        // body served by a `304` or a cache hit, which crossed no wire (W4.E3.b.a).
        note_http_version(url, r.http_version);
        nav_recent_put(url, r);
    }
    if out.is_err() {
        FAILED
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(url.to_string());
    }
    out
}

/// **The document is not an enhancement, and must not share the enhancement's deadline.**
///
/// The subresource timeout exists so a dead tracker cannot hold the page hostage. Applying the same
/// 8s to the *main document* inverts that: a slow-but-alive server — a big page on a bad link, an
/// origin behind a cold cache — would now fail to open at all, and we would have traded "some sites
/// hang" for "some sites are unreachable", which is not a trade, it is a different bug.
///
/// So the document gets a human-patience deadline and the subresources get a machine one. Nothing
/// is unbounded either way; that was the actual defect.
/// The document's deadline. **Public, and the ONLY derivation of it** — because the gate that asserts
/// `document_timeout() > request_timeout()` used to carry its own copy of the `30`, which meant it was
/// asserting a relationship between two constants it had written down itself. Change the real default
/// to 5s and that test would still have passed, cheerfully, against its own private copy.
///
/// A test that re-derives the value it is checking is not checking anything. One function, one truth.
pub fn document_timeout() -> std::time::Duration {
    std::env::var("MANUK_DOC_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(std::time::Duration::from_millis)
        .unwrap_or(std::time::Duration::from_secs(30))
}

pub async fn fetch_document(url: &str) -> Result<Response> {
    if let Some(t) = transport::active_for("fetch_document") {
        let req = transport::NetReq::FetchDocument {
            url: url.to_string(),
        };
        return transport::response_of(t.start(req).await);
    }
    fetch_with_deadline(url, document_timeout(), None).await
}

/// A **top-level `POST` navigation** — a classic `<form method=post>` submission (login, signup,
/// checkout). Sends `body` with `Content-Type: content_type` under the document deadline, and
/// follows the **POST→redirect→GET** pattern that server-side login flows almost universally use: a
/// `3xx` response is followed as a GET of its `Location` (the redirected document is what the user
/// sees). A non-redirect response's body is returned directly (an inline "invalid password" page).
///
/// `initiator` is the document URL of the page that hosted the form. It applies **`SameSite`**: a
/// form POST is an *unsafe* method, so a **cross-site** POST navigation withholds both
/// `SameSite=Strict` **and** `SameSite=Lax` cookies (only `SameSite=None` crosses) — the CSRF
/// defence a real browser applies, which stops an `evil.example` page auto-submitting a form POST to
/// `bank.example` with the bank's session cookie attached. A **same-site** POST (the ordinary login)
/// sends everything, so the cookie the login sets still flows and the user lands logged in.
/// `initiator = None` falls back to the flat jar (a test/shell-less caller, or no initiating page).
///
/// The redirect the login returns is followed as a **top-level GET navigation** with the flat jar
/// (`None`): a `Lax` cookie is sent on a safe top-level GET, so the dashboard the user lands on is
/// logged in even when the action host differs from the form host.
///
/// Redirects are followed as GET for every `3xx` (the historical `301/302` behaviour every browser
/// still applies to a POST). `307`/`308` POST-preserving redirects are followed as GET too — rare
/// in login flows, and named here rather than silently mishandled.
pub async fn post_document(
    url: &str,
    content_type: &str,
    body: Bytes,
    initiator: Option<&str>,
) -> Result<Response> {
    if let Some(t) = transport::active_for("post_document") {
        return transport::response_of(t.call(transport::NetReq::PostDocument {
            url: url.to_string(),
            content_type: content_type.to_string(),
            body: body.to_vec(),
            initiator: initiator.map(str::to_string),
        }));
    }
    let deadline = document_timeout();
    let u = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    let init = initiator.and_then(|s| Url::parse(s).ok());
    let headers = [("content-type", content_type)];
    let resp = if let Some(r) = replay::replay("POST", url, &body) {
        r?
    } else {
        let rec_body = body.clone();
        let resp = match tokio::time::timeout(
            deadline,
            send_once("POST", &u, &headers, body, init.as_ref()),
        )
        .await
        {
            Ok(r) => r?,
            Err(_) => bail!(
                "POST to {url} exceeded the {:.0}s document deadline",
                deadline.as_secs_f32()
            ),
        };
        replay::record("POST", url, &rec_body, &resp);
        resp
    };
    // POST→redirect→GET: follow a redirect as a GET of its Location, reusing the GET redirect chain
    // (which carries its own cookie attach + further-redirect handling).
    if (300..400).contains(&resp.status) {
        if let Some(loc) = resp.header("location") {
            let next = resp
                .final_url
                .join(loc)
                .with_context(|| format!("bad redirect Location {loc:?} from POST {url}"))?;
            // A network response never gets to redirect into the local disk (W3.1).
            if next.scheme() == "file" {
                bail!("blocked: redirect from {url} into a local file: {next}");
            }
            return fetch_with_deadline(next.as_str(), deadline, None).await;
        }
    }
    Ok(resp)
}

/// The outcome of [`fetch_document_or_download`]: a **document** to render (its body buffered — a
/// document is bounded, so buffering is correct) or a **download** that was streamed **straight to
/// disk** because the response headers said `attachment` (or a non-renderable binary type).
pub enum DocOrDownload {
    Document(Response),
    /// A file that is **already fully written to disk** at `path`. `bytes` is the on-disk size.
    Download {
        path: std::path::PathBuf,
        filename: String,
        bytes: u64,
        final_url: Url,
    },
}

/// Fetch `url` (following redirects) and decide, **from the response headers**, whether it is a
/// document or a download — *without* first pulling the whole body into memory.
///
/// **Why this exists (the defect it closes).** The old path buffered the entire response into a
/// `Vec<u8>` under the 30s [`document_timeout`] and only *then* asked "was this an attachment?". A
/// multi-GB file (model weights, an installer, a dataset) therefore either exhausted RAM or was
/// killed mid-transfer at 30s and reported as a network fault — the browser could not save a large
/// file at all. Here the **header/connect phase keeps the document deadline** (a dead server must
/// not hang the click), but a download's **body transfer has no deadline** and is streamed decoded,
/// chunk-by-chunk, into a `.part` sibling file that is atomically renamed on completion. The file
/// never exists whole in RAM, and a slow-but-alive transfer is allowed to finish.
pub async fn fetch_document_or_download(url: &str, dir: &std::path::Path) -> Result<DocOrDownload> {
    // FL.P1.4.a.a: the stage clocks start at entry and are contiguous (see `DocStages`).
    let t_entry = std::time::Instant::now();
    *LAST_DOC_STAGES.lock().unwrap() = None;
    if let Some(t) = transport::active_for("fetch_document_or_download") {
        // A sandboxed renderer cannot write files: the broker downloads into ITS directory, not `dir`.
        return match t.call(transport::NetReq::DocumentOrDownload { url: url.into() }) {
            transport::NetReply::Download {
                path,
                filename,
                bytes,
                final_url,
            } => Ok(DocOrDownload::Download {
                path: path.into(),
                filename,
                bytes,
                final_url: Url::parse(&final_url)?,
            }),
            other => transport::response_of(other).map(DocOrDownload::Document),
        };
    }
    if let Some(r) = replay::replay("GET", url, &[]) {
        return r.map(DocOrDownload::Document);
    }
    // A cached response is, by construction, a document: downloads are never put in the HTTP cache
    // (they go to disk, below). So a cache hit skips the wire exactly as the document path did.
    if let Some(cached) = http_cache::get(&partition_of(url, None), url) {
        tracing::debug!(%url, "served from HTTP cache");
        return Ok(DocOrDownload::Document(cached));
    }
    // Wire accounting — identical to `fetch_inner`, so G_DEDUP and the request counters see this
    // navigation exactly as they did before the split.
    NET_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    issue_request_id();
    {
        let netted = NETWORKED.get_or_init(Default::default);
        let mut g = netted.lock().unwrap();
        if !g.insert(url.to_string()) {
            NET_DUPES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tracing::warn!(%url, "DUPLICATE NETWORK REQUEST — the same URL went to the wire twice");
        }
    }

    // A DOCUMENT keeps the old whole-fetch budget (headers **and** body under one deadline — a
    // slow-but-alive server must not hold the tab hostage, the Bar-0 reason `document_timeout`
    // exists). A DOWNLOAD's body, in contrast, is deliberately let out from under it below: a
    // multi-GB transfer taking minutes is correct, not a hang. So one shared deadline covers the
    // header phase here and the document-body read further down; only the download stream escapes it.
    let deadline = tokio::time::Instant::now() + document_timeout();
    // FL.P1.4.a.a: `mark` opens each segment that is NOT inside a send; the send's own wall is split by
    // its `SendClock`. Every instant below belongs to exactly one stage.
    let mut stages = DocStages::default();
    let mut mark = t_entry;
    let (final_url, resp) = match tokio::time::timeout_at(deadline, async {
        let mut current = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
        for _ in 0..=MAX_REDIRECTS {
            stages.pre_send += mark.elapsed();
            let t_send = std::time::Instant::now();
            let (resp, clock) = send_raw_with_cookies("GET", &current).await?;
            let send_wall = t_send.elapsed();
            stages.pre_send += send_wall.saturating_sub(clock.req);
            stages.connect += clock.connect;
            stages.resolve += clock.resolve;
            stages.ttfb += clock.req.saturating_sub(clock.connect);
            stages.ttfb_write += clock.io_write;
            stages.ttfb_handoff += clock.io_handoff;
            stages.ttfb_wake += clock.io_wake;
            stages.ttfb_wake_call += clock.io_wake_call;
            stages.ttfb_wake_sched += clock.io_wake_sched;
            stages.ttfb_sched_park += clock.io_sched_park;
            stages.ttfb_sched_busy += clock.io_sched_busy;
            stages.ttfb_sched_idle += clock.io_sched_idle;
            stages.ttfb_busy_caller += clock.io_busy_caller;
            stages.ttfb_busy_rest += clock.io_busy_rest;
            stages.ttfb_rest_root += clock.io_rest_root;
            stages.ttfb_rest_post += clock.io_rest_post;
            stages.ttfb_root_prewarm += clock.io_root_prewarm;
            stages.ttfb_root_other += clock.io_root_other;
            stages.ttfb_pw_engine += clock.io_pw_engine;
            stages.ttfb_pw_global += clock.io_pw_global;
            stages.ttfb_pw_gnew += clock.io_pw_gnew;
            stages.ttfb_pw_geval += clock.io_pw_geval;
            stages.ttfb_pw_precompile += clock.io_pw_precompile;
            stages.ttfb_pw_other += clock.io_pw_other;
            stages.ttfb_sched_runq += clock.io_sched_runq;
            stages.ttfb_sched_task += clock.io_sched_task;
            stages.ttfb_dispatch += clock.io_dispatch;
            stages.ttfb_sock += clock.io_sock;
            stages.ttfb_server += clock.io_server;
            stages.ttfb_read += clock.io_read;
            mark = std::time::Instant::now();
            let status = resp.status().as_u16();
            if (300..400).contains(&status) {
                if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                    current = current
                        .join(loc)
                        .with_context(|| format!("bad redirect target: {loc}"))?;
                    continue;
                }
            }
            return Ok::<_, anyhow::Error>((current, resp));
        }
        bail!("too many redirects (>{MAX_REDIRECTS}) starting at {url}")
    })
    .await
    {
        Ok(r) => r?,
        Err(_) => bail!("timed out reading headers for {url}"),
    };
    stages.post += mark.elapsed();
    let mut mark = std::time::Instant::now();

    let status = resp.status().as_u16();
    // **An HTTP error status is a DOCUMENT, not a network failure.** This used to `bail!`, which is
    // the one thing no browser does: a `404`, a `403` bot-wall challenge, a `429` rate-limit notice
    // and a `500` stack trace all arrive with a real HTML body, and the body is *the whole point* —
    // it is what the site chose to say. Refusing it turns "the server answered" into "the network
    // broke", and the user gets a blank tab where every other browser shows the page.
    //
    // It is also the repo disagreeing with itself: `page::prefetch_document_post` already carries
    // the correct rule in a comment ("a 4xx/5xx still has a body worth showing … matching a real
    // browser"), so the POST navigation rendered error pages while the GET navigation refused them.
    // Two paths, one question, two answers — and the wrong one was on the path 99% of navigations
    // take.
    //
    // MEASURED, and it is not an edge case: of the 20 HEAD sites in the certification pilot (t606),
    // **5 answer `403`** with a ~5.5KB challenge page (tamildhool, mangago, supjav, fdown, quora).
    // Those were the bulk of the pilot's "fetch failed" column — sites the certificate could not
    // score not because we render them badly but because we declined to look.
    //
    // The status is not swallowed: it rides on `Response::status` for every caller that cares, and
    // is logged here so a page that *is* an error is never silently indistinguishable from one that
    // is not. A genuinely dead origin (refused connection, DNS failure, timeout) still fails loudly
    // above — that is a different fact and it keeps its own answer.
    if status >= 400 {
        tracing::info!(%status, %final_url, "server returned an error status — rendering its body, as a browser does");
    }
    let http_version = resp.version().into();
    let headers = collect_headers(&resp);
    let encoding = content_encoding(&resp);
    let cd = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-disposition"))
        .map(|(_, v)| v.as_str());
    let ct = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.as_str());

    if downloads::is_attachment(cd, ct) {
        if !downloads::gesture_permits() {
            bail!("download of {final_url} blocked: no user gesture");
        }
        let decoded = wrap_decoder(body_reader(resp.into_body()), encoding.as_deref());
        let (path, filename, bytes) =
            stream_attachment_to_disk(cd, &final_url, dir, decoded).await?;
        return Ok(DocOrDownload::Download {
            path,
            filename,
            bytes,
            final_url,
        });
    }

    // Document: buffer the (bounded) body under the SAME deadline that covered the header phase, so
    // the total budget matches the old whole-fetch timeout, then cache it exactly as before.
    stages.post += mark.elapsed();
    let t_body = std::time::Instant::now();
    let body = match tokio::time::timeout_at(
        deadline,
        read_body_decoded(resp.into_body(), encoding.as_deref()),
    )
    .await
    {
        Ok(b) => b?,
        Err(_) => bail!("timed out reading document body for {final_url}"),
    };
    stages.body = t_body.elapsed();
    mark = std::time::Instant::now();
    // The top-level document is wire traffic too. It was never counted, so `wire_bytes` understated
    // every navigation by the size of its HTML (W4.E3.b.a). A cache hit returned above, uncounted.
    lean::WIRE_BYTES.fetch_add(body.len() as u64, std::sync::atomic::Ordering::Relaxed);
    if nettrace::enabled() {
        nettrace::emit("body", &format!("{url}\t{}\t{status}", body.len()));
    }
    let resp = Response {
        status,
        headers,
        body,
        final_url,
        http_version,
    };
    http_cache::put(&partition_of(url, None), url, &resp);
    replay::record("GET", url, &[], &resp);
    stages.post += mark.elapsed();
    *LAST_DOC_STAGES.lock().unwrap() = Some(stages);
    Ok(DocOrDownload::Document(resp))
}

/// Stream a `Content-Encoding`-decoded body `decoded` straight to a file under `dir`, named from the
/// `Content-Disposition` / URL (deduped). Returns `(path, filename, bytes)`. The body is written into
/// a sibling `<name>.part` file and atomically renamed on completion, and only a fixed 64 KiB buffer
/// is held at a time — the file **never exists whole in memory**, which is the entire point of the
/// download path. `decoded` is read asynchronously (yielding between reads); the disk write is
/// `std::fs` (a page-cache write is fast, and going async there would only pull in `tokio/fs` and its
/// threadpool for no gain — the same reasoning [`fetch_file`] records).
async fn stream_attachment_to_disk<R: tokio::io::AsyncRead + Unpin>(
    content_disposition: Option<&str>,
    final_url: &Url,
    dir: &std::path::Path,
    mut decoded: R,
) -> Result<(std::path::PathBuf, String, u64)> {
    use std::io::Write;
    let filename = downloads::suggested_filename(content_disposition, final_url.as_str());
    std::fs::create_dir_all(dir)
        .with_context(|| format!("creating download dir {}", dir.display()))?;
    let dest = downloads::dedupe_path(dir, &filename);
    let part = match dest.extension().and_then(|e| e.to_str()) {
        Some(e) => dest.with_extension(format!("{e}.part")),
        None => dest.with_extension("part"),
    };
    let mut file =
        std::fs::File::create(&part).with_context(|| format!("creating {}", part.display()))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut bytes: u64 = 0;
    loop {
        let n = decoded
            .read(&mut buf)
            .await
            .with_context(|| format!("reading download body for {final_url}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .with_context(|| format!("writing download to {}", part.display()))?;
        bytes += n as u64;
    }
    file.flush().ok();
    drop(file);
    std::fs::rename(&part, &dest)
        .with_context(|| format!("finalizing download {}", dest.display()))?;
    Ok((dest, filename, bytes))
}

/// Is the top-level document a **web** document (anything but a `file:` URL or a bare local path)?
/// Set at every top-level navigation by [`set_top_level_document`]; read by every local-file loader.
static WEB_DOCUMENT_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// `true` for a URL that names the local disk: `file:` or a bare path with no scheme at all.
/// `data:`/`about:`/`blob:` are NOT local — they are opaque origins and get no disk access.
pub fn is_local_url(url: &str) -> bool {
    let u = url.trim_start();
    // `get` not `[..5]`: byte 5 may fall inside a multibyte char (e.g. "ws//ң"), and a slice there panics.
    if u.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("file:")) {
        return true;
    }
    // A scheme is `alpha *( alpha / digit / "+" / "-" / "." ) ":"`; a Windows drive letter is a path.
    match u.find(':') {
        Some(i) if i > 1 => !u[..i]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')),
        _ => true,
    }
}

/// **Record the document a top-level navigation is committing to.** A local document may read local
/// files; a web document may not. One page per process (the agent, the MCP server, the CLIs) makes
/// this exact; in the multi-tab GUI it names the most recent navigation, which is why the frame
/// loader and `contentDocument` ALSO check the embedding document directly rather than trusting it.
pub fn set_top_level_document(url: &str) {
    egress::note_top_level(url);
    WEB_DOCUMENT_ACTIVE.store(!is_local_url(url), std::sync::atomic::Ordering::SeqCst);
}

/// May a loader that carries no initiator read the local disk right now? See [`set_top_level_document`].
pub fn local_reads_allowed() -> bool {
    !WEB_DOCUMENT_ACTIVE.load(std::sync::atomic::Ordering::SeqCst)
}

/// **`file://` — reading a local file, which is a thing a browser does.**
///
/// This scheme was rejected outright (`unsupported URL scheme: file`), and the consequence was much
/// larger than "you cannot open a local page": *every subresource of every local fixture failed to
/// load*. The SPA suite has been running framework apps **whose bundles were never fetched** — so the
/// "React mounts and renders nothing" finding, which sat in the ledger for several ticks as a React
/// problem, was this. Not one line of React had ever executed.
///
/// Two independent bugs conspired to make that invisible, which is why it survived so long: the URL
/// was also being built as `file://relative/path` (parsing `relative` as a *hostname*), so even a
/// `file` branch here would have missed. Fixing either alone would have changed nothing, and each one
/// made the other's symptom look like somebody else's fault.
///
/// No deadline is applied: a local read is not a network request, and a timeout on it would only ever
/// fire spuriously.
///
/// ⚠⚠⚠ **A WEB PAGE MAY NOT READ THE DISK (W3.1, the same-origin floor).** This function used to serve
/// `file:` to anyone who asked, so `<iframe src="file:///home/u/.ssh/id_ed25519">` on any website loaded
/// the key into a document the page could read. A `file:` read is now refused when the request was made
/// on behalf of a web document — named by `initiator`, or, for the loaders that carry none, by the
/// top-level document [`set_top_level_document`] last committed. A local page still reads its own
/// fixtures, which is the case the paragraphs above were written for.
async fn fetch_file(url: &Url, initiator: Option<&Url>) -> Result<Response> {
    if initiator.is_some_and(|i| i.scheme() != "file") || !local_reads_allowed() {
        tracing::warn!(%url, "file: read refused — the requesting document is not a local file (SOP floor)");
        bail!("blocked: a web document may not read local files: {url}");
    }
    let path = url
        .to_file_path()
        .map_err(|_| anyhow::anyhow!("not a readable file path: {url}"))?;
    // std::fs, not tokio::fs — the `fs` feature is not enabled, and a local read is fast enough that
    // making it async would buy nothing but a dependency.
    let body =
        std::fs::read(&path).map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))?;
    Ok(Response {
        status: 200,
        headers: Vec::new(),
        body: Bytes::from(body),
        final_url: url.clone(),
        http_version: HttpVersion::Http11,
    })
}

async fn fetch_with_deadline(
    url: &str,
    d: std::time::Duration,
    initiator: Option<&Url>,
) -> Result<Response> {
    if let Ok(u) = Url::parse(url) {
        if u.scheme() == "file" {
            return fetch_file(&u, initiator).await;
        }
    }
    if let Some(r) = replay::replay("GET", url, &[]) {
        return r;
    }
    match tokio::time::timeout(d, fetch_inner(url, initiator)).await {
        Ok(r) => {
            if let Ok(resp) = &r {
                replay::record("GET", url, &[], resp);
            }
            r
        }
        Err(_) => {
            let secs = d.as_secs_f32();
            tracing::warn!(%url, "timed out after {secs:.1}s");
            bail!("timed out after {secs:.1}s: {url}")
        }
    }
}

async fn fetch_inner(url: &str, initiator: Option<&Url>) -> Result<Response> {
    if let Some(cached) = http_cache::get(&partition_of(url, initiator), url) {
        tracing::debug!(%url, "served from HTTP cache");
        return Ok(cached);
    }
    // **NET_REQUESTS is the number that matters, and it is not the same as FETCHES.**
    //
    // `FETCHES` counts calls; a call served from the HTTP cache (or from the per-navigation negative
    // cache) costs no bandwidth and no latency, and counting it as "duplicate work" conflates a cheap
    // repeat with an expensive one. What a browser must never do is put the SAME URL on the WIRE twice
    // for one navigation — that is bandwidth, that is latency, and on a metered connection it is money.
    //
    // So the wire is counted here, past the cache, and G_DEDUP asserts on THIS.
    NET_REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    issue_request_id();
    {
        let netted = NETWORKED.get_or_init(Default::default);
        let mut g = netted.lock().unwrap();
        if !g.insert(url.to_string()) {
            NET_DUPES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tracing::warn!(%url, "DUPLICATE NETWORK REQUEST — the same URL went to the wire twice");
        }
    }
    let mut current = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    // A stale cache entry with a validator turns this GET into a *conditional* one: we ask the
    // server "still `<etag>`?" and it can answer `304` with no body. The headers ride only the FIRST
    // hop (the origin URL); a redirect target is a different resource and revalidates on its own.
    let conditional = http_cache::revalidation_headers(&partition_of(url, initiator), url);
    let mut first_hop = true;
    for _ in 0..=MAX_REDIRECTS {
        let cond_headers: Vec<(&str, &str)> = if first_hop {
            conditional
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect()
        } else {
            Vec::new()
        };
        let resp = send_once("GET", &current, &cond_headers, Bytes::new(), initiator).await?;
        first_hop = false;
        // `304 Not Modified` confirms our stored copy — serve it, no re-download.
        if resp.status == 304 {
            if let Some(revalidated) =
                http_cache::note_revalidated(&partition_of(url, initiator), url, &resp)
            {
                tracing::debug!(%url, "304 Not Modified — served revalidated cache");
                return Ok(revalidated);
            }
            // A 304 with nothing to revalidate against: fall through and hand it back as-is
            // rather than fabricate a body.
        }
        if (300..400).contains(&resp.status) {
            if let Some(loc) = resp.header("location") {
                let next = current
                    .join(loc)
                    .with_context(|| format!("bad redirect target: {loc}"))?;
                tracing::debug!(%current, %next, status = resp.status, "following redirect");
                current = next;
                continue;
            }
        }
        http_cache::put(&partition_of(url, initiator), url, &resp);
        return Ok(resp);
    }
    bail!("too many redirects (>{MAX_REDIRECTS}) starting at {url}")
}

/// Metadata for a [`fetch_streaming`] response (everything but the body, which was
/// delivered chunk-by-chunk to the sink).
#[derive(Clone, Debug)]
pub struct ResponseMeta {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub final_url: Url,
    pub http_version: HttpVersion,
}

impl ResponseMeta {
    /// Case-insensitive response header lookup.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// **Streaming fetch** (the B-latency enabler): GET `url`, follow redirects, and
/// deliver the `Content-Encoding`-decoded body to `on_chunk` **as chunks arrive** off
/// the socket — never buffering the whole body. Feed each chunk to a
/// [`manuk_html::StreamParser`](../manuk_html/struct.StreamParser.html) for a
/// first-paint checkpoint before the tail lands. Returns the response metadata once
/// the body completes.
pub async fn fetch_streaming<F: FnMut(&[u8])>(url: &str, mut on_chunk: F) -> Result<ResponseMeta> {
    if let Some(t) = transport::active_for("fetch_streaming") {
        let open = transport::NetReq::StreamOpen {
            kind: transport::StreamKind::Document,
            method: "GET".into(),
            url: url.into(),
            headers: Vec::new(),
            body: Vec::new(),
            initiator: String::new(),
        };
        return transport::stream(t, open, &mut |_| {}, &mut on_chunk);
    }
    if let Some(r) = replay::replay("GET", url, &[]) {
        let r = r?;
        on_chunk(&r.body);
        return Ok(ResponseMeta {
            status: r.status,
            headers: r.headers,
            final_url: r.final_url,
            http_version: r.http_version,
        });
    }
    let mut rec: Vec<u8> = Vec::new();
    let recording = replay::is_record();
    let mut on_chunk = |c: &[u8]| {
        if recording {
            rec.extend_from_slice(c);
        }
        on_chunk(c)
    };
    let meta = fetch_streaming_wire(url, &mut on_chunk).await?;
    if recording {
        replay::record(
            "GET",
            url,
            &[],
            &Response {
                status: meta.status,
                headers: meta.headers.clone(),
                body: Bytes::from(rec),
                final_url: meta.final_url.clone(),
                http_version: meta.http_version,
            },
        );
    }
    Ok(meta)
}

async fn fetch_streaming_wire<F: FnMut(&[u8])>(
    url: &str,
    on_chunk: &mut F,
) -> Result<ResponseMeta> {
    let mut current = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    for _ in 0..=MAX_REDIRECTS {
        let resp = send_raw("GET", &current, &[], Bytes::new()).await?;
        let status = resp.status().as_u16();

        // Follow 3xx (its body is dropped unconsumed when `resp` goes out of scope).
        if (300..400).contains(&status) {
            if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                let next = current
                    .join(loc)
                    .with_context(|| format!("bad redirect target: {loc}"))?;
                tracing::debug!(%current, %next, status, "following redirect (streaming)");
                current = next;
                continue;
            }
        }

        // Final response: stream its decoded body to the sink.
        let http_version = resp.version().into();
        let headers = collect_headers(&resp);
        let encoding = content_encoding(&resp);
        let mut streamed = 0usize;
        stream_body_decoded(resp.into_body(), encoding.as_deref(), &mut |c: &[u8]| {
            streamed += c.len();
            on_chunk(c)
        })
        .await?;
        // Streamed document bytes are wire traffic too (W4.E3.b.a.a); the trace line carries the same
        // number and the status, so trace and counter agree by construction.
        lean::WIRE_BYTES.fetch_add(streamed as u64, std::sync::atomic::Ordering::Relaxed);
        if nettrace::enabled() {
            nettrace::emit("body", &format!("{current}\t{streamed}\t{status}"));
        }
        return Ok(ResponseMeta {
            status,
            headers,
            final_url: current,
            http_version,
        });
    }
    bail!("too many redirects (>{MAX_REDIRECTS}) starting at {url}")
}

/// **Fetch only the first `max` bytes of `url`'s (decoded) body** — a `Range: bytes=0-(max-1)` request
/// that also stops reading at `max` if the server ignores the range and answers `200` in full, then
/// drops the body (RST_STREAM on h2, close on h1). For reading an image's dimensions from its header
/// without paying for the pixels (W4.E2). Returns `(status, prefix)`; redirects are followed. Carries
/// the cookie jar's `Cookie` header but does not store `Set-Cookie`.
pub async fn fetch_prefix(url: &str, max: usize) -> Result<(u16, Vec<u8>)> {
    fetch_prefix_until(url, max, |_| false).await
}

/// **One request, read only as far as `done` needs.** `fetch_prefix` with an early stop: the body is
/// read in 2 KB steps and `done(&bytes_so_far)` is asked after each; the first `true` ends the read.
/// The lean image-size probe used to issue a 2 KB range, and when the header did not fit, a second
/// request for 16 KB (and a third for the whole body on SVG): the same URL up to three times. Asking
/// for the larger range once and stopping early costs one request and about the same bytes.
pub async fn fetch_prefix_until(
    url: &str,
    max: usize,
    done: impl Fn(&[u8]) -> bool,
) -> Result<(u16, Vec<u8>)> {
    let r = fetch_prefix_response(url, max, done).await?;
    Ok((r.status, r.body.to_vec()))
}

/// [`fetch_prefix_until`] with the response headers kept (the isolation broker's ORB check needs `Content-Type`).
/// A replayed probe carries none.
pub(crate) async fn fetch_prefix_response(
    url: &str,
    max: usize,
    done: impl Fn(&[u8]) -> bool,
) -> Result<Response> {
    if lean::is_tracker(url) {
        lean::note_refused(url);
        bail!("lean profile: tracker host not fetched: {url}");
    }
    if let Some(t) = transport::active_for("fetch_prefix") {
        // The early stop (`done`) cannot cross the seam; `max` is small, so the broker reads all of it.
        let req = transport::NetReq::Prefix {
            url: url.into(),
            max: max.min(u32::MAX as usize) as u32,
            initiator: String::new(),
        };
        let mut r = transport::response_of(t.start(req).await)?;
        r.body.truncate(max);
        return Ok(r);
    }
    let pm = format!("GETPREFIX{max}");
    if let Some(r) = replay::replay(&pm, url, &[]) {
        let mut r = r?;
        r.body.truncate(max);
        return Ok(r);
    }
    let mut current = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    let range = format!("bytes=0-{}", max.saturating_sub(1));
    // W7.P3.a: the ranged probe takes the same per-origin gate every other subresource does. Without it an
    // image page's N size probes each opened their own TCP+TLS connection at once (w3c: 11 probes all done at
    // ~850 ms vs ~150 ms alone); the first now goes alone and the rest ride its h2 connection.
    // `MANUK_PREFIX_GATE=0` is the old ungated path (A/B arm).
    let gated = std::env::var("MANUK_PREFIX_GATE").as_deref() != Ok("0");
    let _conn = if gated {
        match host_permit_for(url) {
            Some(sem) => sem.acquire_owned().await.ok(),
            None => None,
        }
    } else {
        None
    };
    if gated {
        origin_probe(url).await;
    }
    let r = fetch_prefix_loop(url, max, &done, &mut current, &range, &pm).await;
    if gated {
        mark_origin_known(url);
    }
    r
}

async fn fetch_prefix_loop(
    url: &str,
    max: usize,
    done: &impl Fn(&[u8]) -> bool,
    current: &mut Url,
    range: &str,
    pm: &str,
) -> Result<Response> {
    for _ in 0..=MAX_REDIRECTS {
        let cookie = cookie_jar()
            .lock()
            .ok()
            .and_then(|j| j.cookie_header(current));
        let mut hdrs: Vec<(&str, &str)> = vec![("range", range)];
        if let Some(c) = &cookie {
            hdrs.push(("cookie", c.as_str()));
        }
        let resp = send_raw("GET", current, &hdrs, Bytes::new()).await?;
        let status = resp.status().as_u16();
        if resp.version() == hyper::Version::HTTP_2 {
            note_http_version(url, HttpVersion::Http2);
        }
        if (300..400).contains(&status) {
            if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                *current = current
                    .join(loc)
                    .with_context(|| format!("bad redirect target: {loc}"))?;
                continue;
            }
        }
        let encoding = content_encoding(&resp);
        let headers = collect_headers(&resp);
        let mut decoded = wrap_decoder(body_reader(resp.into_body()), encoding.as_deref());
        let mut out = Vec::with_capacity(max);
        let mut buf = vec![0u8; 2048];
        while out.len() < max {
            let n = decoded.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
            if done(&out) {
                break;
            }
        }
        out.truncate(max);
        replay::record(
            pm,
            url,
            &[],
            &Response {
                status,
                headers: Vec::new(),
                body: Bytes::from(out.clone()),
                final_url: (*current).clone(),
                http_version: HttpVersion::Http11,
            },
        );
        lean::WIRE_BYTES.fetch_add(out.len() as u64, std::sync::atomic::Ordering::Relaxed);
        if nettrace::enabled() {
            // Bytes actually READ: the `req` line's content_length is what the server declared for the range.
            nettrace::emit("prefix", &format!("{current}\t{}", out.len()));
        }
        return Ok(Response {
            status,
            headers,
            body: Bytes::from(out),
            final_url: (*current).clone(),
            http_version: HttpVersion::Http11,
        });
    }
    bail!("too many redirects (>{MAX_REDIRECTS}) starting at {url}")
}

/// **Streaming fetch for page-issued `fetch()`/XHR** — what [`fetch_streaming`] is for the document.
///
/// Three things the document-loader version cannot do, each of which a page request needs: an
/// arbitrary `method`, request `headers` (an API call without its `Authorization` is a 401), and a
/// request `body`. And one it does not do: **`on_head` fires with the response metadata BEFORE the
/// body starts arriving**, because that is when a page's `fetch()` promise resolves. Waiting until
/// the body completed — which is all a returned `ResponseMeta` can express — would hand the page a
/// stream that is already finished, which is buffering wearing a stream's costume.
///
/// Redirects follow the same rule browsers use: 301/302/303 rewrite to `GET` and drop the body,
/// 307/308 replay the method and body as-is.
pub async fn request_streaming<H, F>(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Bytes,
    mut on_head: H,
    mut on_chunk: F,
) -> Result<ResponseMeta>
where
    H: FnMut(&ResponseMeta),
    F: FnMut(&[u8]),
{
    if let Some(t) = transport::active_for("request_streaming") {
        let open = transport::NetReq::StreamOpen {
            kind: transport::StreamKind::Page,
            method: method.to_string(),
            url: url.to_string(),
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body: body.to_vec(),
            initiator: String::new(),
        };
        return transport::stream(t, open, &mut on_head, &mut on_chunk);
    }
    let mut current = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    let mut method = if method.is_empty() {
        "GET".to_string()
    } else {
        method.to_ascii_uppercase()
    };
    let mut body = body;

    for _ in 0..=MAX_REDIRECTS {
        let resp = send_raw(&method, &current, headers, body.clone()).await?;
        let status = resp.status().as_u16();

        // Follow 3xx (its body is dropped unconsumed when `resp` goes out of scope).
        if (300..400).contains(&status) {
            if let Some(loc) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) {
                let next = current
                    .join(loc)
                    .with_context(|| format!("bad redirect target: {loc}"))?;
                tracing::debug!(%current, %next, status, method, "following redirect (streaming request)");
                // 303 always, and 301/302 by universal practice, become a bodiless GET.
                if matches!(status, 301 | 302 | 303) {
                    method = "GET".to_string();
                    body = Bytes::new();
                }
                current = next;
                continue;
            }
        }

        let http_version = resp.version().into();
        let headers = collect_headers(&resp);
        let encoding = content_encoding(&resp);
        let meta = ResponseMeta {
            status,
            headers,
            final_url: current,
            http_version,
        };
        // Headers first — the page's promise resolves here, with the body still on the wire.
        on_head(&meta);
        stream_body_decoded(resp.into_body(), encoding.as_deref(), &mut on_chunk).await?;
        return Ok(meta);
    }
    bail!("too many redirects (>{MAX_REDIRECTS}) starting at {url}")
}

/// Outcome of a speculative preconnect attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preconnect {
    /// TCP + TLS handshake warmed (DNS resolved, TLS session cached for resumption).
    Warmed,
    /// The origin was warmed within the idle window — nothing to do.
    SkippedRecent,
    /// The in-flight preconnect budget is full.
    SkippedBusy,
    /// **Privacy policy:** cross-origin preconnects are never done speculatively.
    DeclinedCrossOrigin,
    /// The target is not an `http(s)` URL.
    DeclinedScheme,
    /// The connection attempt failed (host down, TLS error, …).
    Failed,
}

/// **Speculative preconnect** (B-latency): on a user gesture (link hover / pointer-
/// down) warm the connection to the link's origin so the click reuses it. Warming is a
/// TCP + TLS handshake only — **no HTTP request** — and populates the shared connector's
/// TLS session cache (so the real navigation resumes the handshake).
///
/// Privacy (CLAUDE.md Axis F): **user-initiated + same-origin only**. Speculative
/// cross-origin preconnect is refused ([`Preconnect::DeclinedCrossOrigin`]) so hover
/// intent never leaks to a third-party origin. (Page-*declared* `<link rel=preconnect>`
/// to a subresource origin is a separate, solicited path handled by the D4 scheduler.)
/// Bounded by an in-flight cap and a per-origin idle window.
pub struct Preconnector {
    warmed: std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
    in_flight: std::sync::atomic::AtomicUsize,
    max_in_flight: usize,
    idle: std::time::Duration,
}

impl Default for Preconnector {
    fn default() -> Self {
        Self::new()
    }
}

impl Preconnector {
    pub fn new() -> Self {
        Preconnector {
            warmed: std::sync::Mutex::new(std::collections::HashMap::new()),
            in_flight: std::sync::atomic::AtomicUsize::new(0),
            max_in_flight: 6,
            idle: std::time::Duration::from_secs(10),
        }
    }

    /// Pure policy: may we speculatively preconnect from `current_page` to `target`?
    /// `Ok(origin)` if allowed (same-origin `http(s)`), else the declining outcome.
    pub fn classify(current_page: &str, target: &str) -> Result<String, Preconnect> {
        let tgt = Url::parse(target).map_err(|_| Preconnect::DeclinedScheme)?;
        if !matches!(tgt.scheme(), "http" | "https") {
            return Err(Preconnect::DeclinedScheme);
        }
        let cur = Url::parse(current_page).map_err(|_| Preconnect::DeclinedCrossOrigin)?;
        // Same-origin only (scheme + host + port must match).
        if cur.origin() != tgt.origin() {
            return Err(Preconnect::DeclinedCrossOrigin);
        }
        Ok(origin_key(&tgt))
    }

    /// Warm the connection to `target`'s origin if policy + budget allow. `current_page`
    /// is the page the gesture happened on (for the same-origin check).
    pub async fn preconnect(&self, current_page: &str, target: &str) -> Preconnect {
        let origin = match Self::classify(current_page, target) {
            Ok(o) => o,
            Err(decline) => return decline,
        };

        // Per-origin idle window.
        {
            let map = self.warmed.lock().unwrap();
            if let Some(&at) = map.get(&origin) {
                if at.elapsed() < self.idle {
                    return Preconnect::SkippedRecent;
                }
            }
        }

        // In-flight budget.
        use std::sync::atomic::Ordering;
        if self.in_flight.load(Ordering::Relaxed) >= self.max_in_flight {
            return Preconnect::SkippedBusy;
        }
        self.in_flight.fetch_add(1, Ordering::Relaxed);
        self.warmed
            .lock()
            .unwrap()
            .insert(origin, std::time::Instant::now());

        let result = warm_origin(target).await;
        self.in_flight.fetch_sub(1, Ordering::Relaxed);
        if result {
            Preconnect::Warmed
        } else {
            Preconnect::Failed
        }
    }
}

/// R4 — speculatively warm the connection to `target`'s origin (same-origin policy + recency
/// + budget enforced by the process-global [`Preconnector`]). Fire-and-forget from a link
/// hover or the omnibox: the subsequent real request reuses the warm TLS connection.
pub async fn preconnect(current_page: &str, target: &str) -> Preconnect {
    static P: std::sync::OnceLock<Preconnector> = std::sync::OnceLock::new();
    P.get_or_init(Preconnector::new)
        .preconnect(current_page, target)
        .await
}

/// Origin key `scheme://host:port` for the warmed-origins map.
fn origin_key(u: &Url) -> String {
    format!(
        "{}://{}:{}",
        u.scheme(),
        u.host_str().unwrap_or(""),
        u.port_or_known_default().unwrap_or(0)
    )
}

/// Establish (and immediately drop) a TCP + TLS connection to `target`'s origin — a
/// request-free preconnect that warms DNS + the TLS session cache.
async fn warm_origin(target: &str) -> bool {
    use tower_service::Service;
    let Ok(uri) = target.parse::<hyper::Uri>() else {
        return false;
    };
    let mut conn = connector();
    // Drive the connector's `Service<Uri>` to a connection, then drop it.
    let ready = std::future::poll_fn(|cx| conn.poll_ready(cx)).await;
    if ready.is_err() {
        return false;
    }
    conn.call(uri).await.is_ok()
}

/// **CORS preflight.** For a cross-origin request that needs one ([`cors::needs_preflight`]), send
/// the `OPTIONS` and return whether the server allowed the real request. `Ok(true)` also when no
/// preflight is needed. The real request must not be sent on `Ok(false)`/`Err`.
pub async fn cors_preflight(
    page_origin: &str,
    url: &str,
    method: &str,
    headers: &[(String, String)],
) -> Result<bool> {
    if !cors::needs_preflight(method, headers) {
        return Ok(true);
    }
    if let Some(t) = transport::active_for("cors_preflight") {
        return match t
            .start(transport::NetReq::CorsPreflight {
                page_origin: page_origin.to_string(),
                url: url.to_string(),
                method: method.to_string(),
                headers: headers.to_vec(),
            })
            .await
        {
            transport::NetReply::Preflight(b) => Ok(b),
            transport::NetReply::Err(e) => bail!("{e}"),
            other => bail!("broker: {other:?}"),
        };
    }
    let m = if method.is_empty() { "GET" } else { method };
    let announced = cors::preflight_request_headers(headers);
    let mut h: Vec<(&str, &str)> = vec![
        ("origin", page_origin),
        ("access-control-request-method", m),
    ];
    if !announced.is_empty() {
        h.push(("access-control-request-headers", &announced));
    }
    let u = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    // No cookies, no redirects: a preflight is anonymous and a redirected one fails.
    let resp = send_raw("OPTIONS", &u, &h, Bytes::new()).await?;
    let status = resp.status().as_u16();
    let rh = collect_headers(&resp);
    Ok(cors::preflight_response_allows(
        page_origin,
        status,
        &rh,
        m,
        headers,
    ))
}

/// A general single request (no redirect following): any method, extra headers, and
/// a request body. Used for API calls (e.g. `POST` JSON to an LLM endpoint).
pub async fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Bytes,
) -> Result<Response> {
    request_from(method, url, headers, body, None).await
}

/// As [`request`], but the request is a **script-initiated** one (a bodied `fetch`/XHR) made by
/// the page at `initiator` (its document URL), so `SameSite` is applied: a cross-site request
/// withholds `Lax`/`Strict` cookies. An `initiator` that fails to parse falls back to the
/// un-scoped behaviour rather than dropping the request.
pub async fn request_from(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Bytes,
    initiator: Option<&str>,
) -> Result<Response> {
    if let Some(t) = transport::active_for("request") {
        return transport::response_of(
            t.start(transport::NetReq::Request {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                body: body.to_vec(),
                initiator: initiator.map(str::to_string),
            })
            .await,
        );
    }
    let u = Url::parse(url).with_context(|| format!("invalid URL: {url}"))?;
    let init = initiator.and_then(|s| Url::parse(s).ok());
    if let Some(r) = replay::replay(method, url, &body) {
        return r;
    }
    let rec_body = body.clone();
    let out = if init.is_none() && initiator.is_none() {
        // No page behind this call: the embedder's own API request (e.g. a local LLM on loopback).
        TRUSTED
            .scope((), send_once(method, &u, headers, body, None))
            .await
    } else {
        send_once(method, &u, headers, body, init.as_ref()).await
    };
    if let Ok(r) = &out {
        replay::record(method, url, &rec_body, r);
    }
    out
}

/// Process-global RFC-6265 cookie jar shared by every request (U6). Single-profile for now;
/// per-container/site partitioning (via `storage.rs`) and disk persistence are follow-ons.
/// Where persistent cookies live: `$MANUK_STATE` / `$XDG_STATE_HOME/manuk` / `~/.local/state/manuk`
/// (mirrors the shell's session store), file `cookies.json`.
pub fn cookie_store_path() -> std::path::PathBuf {
    let dir = if let Some(d) = std::env::var_os("MANUK_STATE") {
        std::path::PathBuf::from(d)
    } else if let Some(d) = std::env::var_os("XDG_STATE_HOME") {
        std::path::PathBuf::from(d).join("manuk")
    } else if let Some(home) = std::env::var_os("HOME") {
        std::path::PathBuf::from(home).join(".local/state/manuk")
    } else {
        std::path::PathBuf::from(".manuk")
    };
    dir.join("cookies.json")
}

static COOKIES_LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static EPHEMERAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ephemeral mode (W3.4): cookies and `localStorage` live only in this process's memory. Nothing is
/// read from or written to the profile directory, so an agent session neither inherits the
/// human's logins nor leaves any behind. Idempotent; clears whatever was already loaded.
pub fn set_ephemeral(on: bool) {
    EPHEMERAL.store(on, std::sync::atomic::Ordering::SeqCst);
    if on {
        if let Ok(mut j) = cookie_jar().lock() {
            j.clear();
        }
        webstorage::reset_in_memory();
    }
}

pub fn is_ephemeral() -> bool {
    EPHEMERAL.load(std::sync::atomic::Ordering::SeqCst)
}

pub(crate) fn cookie_jar() -> &'static std::sync::Mutex<cookies::CookieJar> {
    static JAR: std::sync::OnceLock<std::sync::Mutex<cookies::CookieJar>> =
        std::sync::OnceLock::new();
    // Load persistent cookies from disk on first use, so a prior session's logins survive —
    // unless the process is ephemeral.
    JAR.get_or_init(|| {
        std::sync::Mutex::new(if is_ephemeral() {
            cookies::CookieJar::new()
        } else {
            match seal::state_key()
                .map_err(std::io::Error::other)
                .and_then(|k| cookies::CookieJar::load_sealed(&cookie_store_path(), &k))
            {
                Ok(j) => j,
                Err(e) => {
                    // Fail closed: no/wrong key => start empty AND never overwrite the file we could not open.
                    COOKIES_LOCKED.store(true, std::sync::atomic::Ordering::SeqCst);
                    tracing::warn!(error = %e, "cookie store locked: cookies stay in memory only");
                    cookies::CookieJar::new()
                }
            }
        })
    })
}

/// `document.cookie` (getter) for `url` — the **same jar the network uses**, minus `HttpOnly`
/// cookies, which script must never see. That exclusion is the whole point of the flag: it is what
/// stops an XSS from reading a session token.
pub fn document_cookie(url: &str) -> String {
    if let Some(t) = transport::active_for("document_cookie") {
        return match t.call(transport::NetReq::CookieGet { url: url.into() }) {
            transport::NetReply::Text(Some(s)) => s,
            _ => String::new(),
        };
    }
    let Ok(u) = Url::parse(url) else {
        return String::new();
    };
    let Ok(jar) = cookie_jar().lock() else {
        return String::new();
    };
    jar.cookie_header_where(&u, std::time::SystemTime::now(), |c| !c.http_only)
        .unwrap_or_default()
}

/// `document.cookie = "..."` (setter) — one `Set-Cookie`-shaped assignment into the real jar, so a
/// cookie a script writes is a cookie the next request sends. Scripts cannot set `HttpOnly`.
pub fn set_document_cookie(url: &str, assignment: &str) -> bool {
    if let Some(t) = transport::active_for("document_cookie") {
        return matches!(
            t.call(transport::NetReq::CookieSet {
                url: url.into(),
                assignment: assignment.into()
            }),
            transport::NetReply::Bool(true)
        );
    }
    let Ok(u) = Url::parse(url) else {
        return false;
    };
    if assignment.to_ascii_lowercase().contains("httponly") {
        return false;
    }
    let Ok(mut jar) = cookie_jar().lock() else {
        return false;
    };
    jar.store(&u, assignment)
}

/// Flush persistent cookies to disk. Call on navigation-commit and on quit so logins with a
/// multi-week expiry survive a restart. Best-effort; a write failure is logged, not fatal.
pub fn save_cookies() {
    if is_ephemeral() {
        return;
    }
    if let Ok(jar) = cookie_jar().lock() {
        if COOKIES_LOCKED.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let Ok(key) = seal::state_key() else {
            return; // no key: nothing is persisted (never plaintext)
        };
        if let Err(e) = jar.save_sealed(&cookie_store_path(), &key) {
            tracing::warn!(error = %e, "failed to persist cookies");
        }
    }
}

async fn send_once(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    body: Bytes,
    initiator: Option<&Url>,
) -> Result<Response> {
    // Attach any stored cookies for this URL (so a logged-in session stays logged in). When the
    // request was initiated by a page (`initiator` = that page's document URL — a `fetch`/XHR,
    // never a top-level navigation), apply `SameSite`: a cross-site fetch withholds `Lax`/`Strict`
    // cookies. Without an initiator (a document navigation, a subresource load), the flat jar is
    // used unchanged.
    let cookie = cookie_jar().lock().ok().and_then(|j| match initiator {
        Some(top) => j.cookie_header_subresource(url, top, std::time::SystemTime::now()),
        None => j.cookie_header(url),
    });
    let mut hdrs: Vec<(&str, &str)> = headers.to_vec();
    if let Some(c) = &cookie {
        hdrs.push(("cookie", c.as_str()));
    }
    let resp = send_raw(method, url, &hdrs, body).await?;
    let status = resp.status().as_u16();
    let http_version = resp.version().into();
    let headers_vec = collect_headers(&resp);
    // Store any Set-Cookie the server sent, and flush to disk if we saw one (so a login
    // response's persistent cookies survive a restart without waiting for a clean quit).
    let mut saw_set_cookie = false;
    if let Ok(mut jar) = cookie_jar().lock() {
        for (k, v) in &headers_vec {
            if k.eq_ignore_ascii_case("set-cookie") {
                jar.store(url, v);
                saw_set_cookie = true;
            }
        }
    }
    if saw_set_cookie {
        save_cookies();
    }
    let encoding = content_encoding(&resp);

    let decoded = read_body_decoded(resp.into_body(), encoding.as_deref()).await?;
    // The one place a body is read off the network for a subresource, redirect hop, or POST, so the
    // one place wire bytes are counted. A `304` carries no body: its stored copy is substituted by the
    // caller, and counting that copy here would report traffic that never happened (W4.E3.b.a).
    if status != 304 {
        lean::WIRE_BYTES.fetch_add(decoded.len() as u64, std::sync::atomic::Ordering::Relaxed);
    }
    if nettrace::enabled() {
        nettrace::emit("body", &format!("{url}\t{}\t{status}", decoded.len()));
    }

    Ok(Response {
        status,
        headers: headers_vec,
        body: decoded,
        final_url: url.clone(),
        http_version,
    })
}

/// Like [`send_raw`] but with the cookie behaviour of [`send_once`] — attach the jar's `Cookie:`
/// header for `url`, and store any `Set-Cookie` the response carried (flushing to disk on a login
/// cookie) — while leaving the body **unconsumed** so a download can be streamed. `send_once`
/// buffers the whole body; the download path must not, which is the only reason this exists.
async fn send_raw_with_cookies(
    method: &str,
    url: &Url,
) -> Result<(hyper::Response<Incoming>, SendClock)> {
    let cookie = cookie_jar().lock().ok().and_then(|j| j.cookie_header(url));
    let mut hdrs: Vec<(&str, &str)> = Vec::new();
    if let Some(c) = &cookie {
        hdrs.push(("cookie", c.as_str()));
    }
    let (resp, clock) = send_raw_timed(method, url, &hdrs, Bytes::new()).await?;
    let mut saw_set_cookie = false;
    if let Ok(mut jar) = cookie_jar().lock() {
        for (k, v) in resp.headers().iter() {
            if k.as_str().eq_ignore_ascii_case("set-cookie") {
                if let Ok(sv) = v.to_str() {
                    jar.store(url, sv);
                    saw_set_cookie = true;
                }
            }
        }
    }
    if saw_set_cookie {
        save_cookies();
    }
    Ok((resp, clock))
}

/// Build and send one request, returning the raw hyper response with its body
/// **unconsumed** (so callers can either buffer it or stream it).
/// Extra attempts after a failed connect/TLS handshake on a GET/HEAD.
const CONNECT_RETRIES: usize = 8;
/// Extra attempts when a GET/HEAD connection is refused, or dies after the request went out but before
/// any response.
const DROPPED_RETRIES: usize = 2;

/// The connect itself was refused: a server restarting or a full accept queue refuses one dial and
/// takes the next. Same small budget as a hang-up, because a dead port stays dead. https connect
/// errors are already retried under [`CONNECT_RETRIES`].
fn refused(e: &hyper_util::client::legacy::Error) -> bool {
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        if cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == std::io::ErrorKind::ConnectionRefused)
        {
            return e.is_connect();
        }
        source = cause.source();
    }
    false
}

/// The peer hung up (EOF, reset, `IncompleteMessage`) before a response head, on a connection that did
/// open: search.yahoo.com does this to roughly one navigation in ten. Timeouts and protocol errors
/// are not this.
fn dropped_before_response(e: &hyper_util::client::legacy::Error) -> bool {
    use std::io::ErrorKind::*;
    let mut source = std::error::Error::source(e);
    while let Some(cause) = source {
        if cause
            .downcast_ref::<hyper::Error>()
            .is_some_and(hyper::Error::is_incomplete_message)
            || cause.downcast_ref::<std::io::Error>().is_some_and(|io| {
                matches!(
                    io.kind(),
                    UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe
                )
            })
        {
            return true;
        }
        source = cause.source();
    }
    false
}

async fn send_raw(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    body: Bytes,
) -> Result<hyper::Response<Incoming>> {
    Ok(send_raw_timed(method, url, headers, body).await?.0)
}

/// [`send_raw`] with its stage clocks (FL.P1.4.a.a): `connect` is the new connection's DNS+TCP+TLS time
/// (zero when pooled), `req` the hyper request wall (connect and retries included). The caller's wall
/// minus `req` is the pre-send checks.
async fn send_raw_timed(
    method: &str,
    url: &Url,
    headers: &[(&str, &str)],
    body: Bytes,
) -> Result<(hyper::Response<Incoming>, SendClock)> {
    match url.scheme() {
        "http" | "https" => {}
        other => bail!("unsupported URL scheme: {other}"),
    }
    scope::check(method, url.as_str()).map_err(|e| anyhow::anyhow!(e))?;
    if let Some(h) = url.host_str() {
        egress::check_offline_host(h)?; // PEAK.1.4.b: MANUK_OFFLINE refuses before DNS/connect
    }
    let trusted = TRUSTED.try_with(|_| ()).is_ok();
    if !trusted {
        egress::check_url_literal(url)?;
        // W4.D2.a: a value the agent read or typed on another origin may not leave in this request.
        let hdrs: String = headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect();
        let payload = format!("{}\n{hdrs}{}", url.as_str(), String::from_utf8_lossy(&body));
        taint::check_egress(&payload, url.as_str(), "page request")
            .map_err(|e| anyhow::anyhow!(e))?;
        // W3.13: the one place every page-initiated HTTP request passes; non-safe ones are
        // recorded, or held while a branch write-fence is up.
        ledger::gate(method, url.as_str(), headers, &body, true)?;
    }

    let mut builder = Request::builder()
        .method(method)
        .uri(url.as_str())
        .header(USER_AGENT, user_agent());
    let (mut has_accept, mut has_al, mut has_ae) = (false, false, false);
    for (k, v) in headers {
        has_accept |= k.eq_ignore_ascii_case("accept");
        has_al |= k.eq_ignore_ascii_case("accept-language");
        has_ae |= k.eq_ignore_ascii_case("accept-encoding");
        builder = builder.header(*k, *v);
    }
    // A complete, consistently-ordered default header set (F1) — Accept,
    // Accept-Language, Accept-Encoding — added only when the caller didn't set them.
    if !has_accept {
        builder = builder.header(ACCEPT, "text/html,application/xhtml+xml,*/*;q=0.8");
    }
    if !has_al {
        builder = builder.header(ACCEPT_LANGUAGE, ACCEPT_LANGUAGE_STR);
    }
    if !has_ae {
        builder = builder.header(ACCEPT_ENCODING, "gzip, deflate, br");
    }
    // W3.19: the operator's Web Bot Auth identity rides every page request (not our own trusted ones).
    if !trusted {
        for (k, v) in botauth::sign(url, &body) {
            builder = builder.header(k, v);
        }
    }
    let req = builder.body(Full::new(body)).context("building request")?;

    let c = if trusted { trusted_client() } else { client() };
    let t_start = nettrace::now_us();
    let connect_ns = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let resolve_ns = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    IO_WRITE_END.store(0, std::sync::atomic::Ordering::Relaxed);
    IO_READ_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    IO_WRITE_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    IO_POLL_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    TASK_WAKE_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    UNPARK_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    PARK_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    CALLER_EXIT_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    ROOT_EXIT_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    PREWARM_ENTER.store(0, std::sync::atomic::Ordering::Relaxed);
    PREWARM_EXIT.store(0, std::sync::atomic::Ordering::Relaxed);
    for a in &PREWARM_SUBS {
        a.store(0, std::sync::atomic::Ordering::Relaxed);
    }
    TASK_POLL_FIRST.store(0, std::sync::atomic::Ordering::Relaxed);
    let t_req_ns = io_now_ns();
    let t_req = std::time::Instant::now();
    // A TLS handshake the server drops (EOF/reset before any response) is retried for safe
    // methods, as Chrome does: ebanking.bdm-sa.com resets ~60% of handshakes from any client
    // (openssl, curl), so one attempt is a coin flip, not a verdict. So is a hang-up after the
    // request (RFC 9110 9.2.2: idempotent methods may be replayed), a few times only.
    let idempotent = matches!(method, "GET" | "HEAD");
    let mut spare = req.headers().clone();
    let mut resp = RESOLVE_CLOCK
        .scope(
            resolve_ns.clone(),
            CONNECT_CLOCK.scope(connect_ns.clone(), CallerProbe(c.request(req))),
        )
        .await;
    let (mut tries, mut dropped) = (0, 0);
    while idempotent && tries < CONNECT_RETRIES {
        match &resp {
            Err(e) if e.is_connect() && url.scheme() == "https" => {}
            Err(e) if dropped < DROPPED_RETRIES && (dropped_before_response(e) || refused(e)) => {
                dropped += 1
            }
            _ => break,
        }
        tries += 1;
        if let Err(e) = &resp {
            tracing::debug!(%url, tries, error = ?e, "retrying the request");
        }
        tokio::time::sleep(std::time::Duration::from_millis(300 * tries as u64)).await;
        let mut b = Request::builder().method(method).uri(url.as_str());
        if let Some(h) = b.headers_mut() {
            *h = std::mem::take(&mut spare);
            spare = h.clone();
        }
        resp = RESOLVE_CLOCK
            .scope(
                resolve_ns.clone(),
                CONNECT_CLOCK.scope(
                    connect_ns.clone(),
                    c.request(
                        b.body(Full::new(Bytes::new()))
                            .context("building request")?,
                    ),
                ),
            )
            .await;
    }
    let resp = resp.with_context(|| format!("request to {url} failed"))?;
    let clock = SendClock {
        connect: std::time::Duration::from_nanos(
            connect_ns.load(std::sync::atomic::Ordering::Relaxed),
        ),
        resolve: std::time::Duration::from_nanos(
            resolve_ns.load(std::sync::atomic::Ordering::Relaxed),
        ),
        req: t_req.elapsed(),
        ..Default::default()
    };
    // FL.P1.4.a.a.b.a: split (req - connect) at the two IO stamps; the three parts sum to it exactly.
    let clock = {
        let t_end_ns = t_req_ns + clock.req.as_nanos() as u64;
        let total = clock.req.saturating_sub(clock.connect);
        let w = IO_WRITE_END.load(std::sync::atomic::Ordering::Relaxed);
        let r = IO_READ_FIRST.load(std::sync::atomic::Ordering::Relaxed);
        if w == 0 || r == 0 {
            SendClock {
                io_write: total,
                io_handoff: total,
                io_wake: total,
                ..clock
            }
        } else {
            let w = w.clamp(t_req_ns, t_end_ns);
            let r = r.clamp(w, t_end_ns);
            let write = std::time::Duration::from_nanos(w - t_req_ns).saturating_sub(clock.connect);
            let server = std::time::Duration::from_nanos(r - w);
            let read = total.saturating_sub(write).saturating_sub(server);
            let f = IO_WRITE_FIRST
                .load(std::sync::atomic::Ordering::Relaxed)
                .clamp(t_req_ns, w);
            let handoff = std::time::Duration::from_nanos(f - t_req_ns)
                .saturating_sub(clock.connect)
                .min(write);
            // First task poll, clamped into [request submitted, first write]; connect shifts both ends like `handoff`.
            let pf = IO_POLL_FIRST
                .load(std::sync::atomic::Ordering::Relaxed)
                .clamp(t_req_ns, f);
            let wake = std::time::Duration::from_nanos(pf - t_req_ns)
                .saturating_sub(clock.connect)
                .min(handoff);
            // wake() call, clamped into [submit, first task poll]; no stamp (busy task, never woken) puts the whole wake in the sched half.
            let wc = TASK_WAKE_FIRST
                .load(std::sync::atomic::Ordering::Relaxed)
                .clamp(t_req_ns, pf);
            let wake_call = std::time::Duration::from_nanos(wc - t_req_ns)
                .saturating_sub(clock.connect)
                .min(wake);
            // Sched pieces, each boundary clamped into [wake(), first IO poll] and ordered; an unstamped boundary collapses its piece to 0.
            let at = |a: &std::sync::atomic::AtomicU64, lo: u64, hi: u64| {
                let v = a.load(std::sync::atomic::Ordering::Relaxed);
                if v == 0 {
                    hi
                } else {
                    v.clamp(lo, hi)
                }
            };
            let sched = wake.saturating_sub(wake_call);
            let abs = |d: std::time::Duration| t_req_ns + (clock.connect + d).as_nanos() as u64;
            let (w_ns, p_ns) = (abs(wake_call), abs(wake));
            let pe = at(&TASK_POLL_FIRST, w_ns, p_ns);
            let un = at(&UNPARK_FIRST, w_ns, pe);
            let park = std::time::Duration::from_nanos(un - w_ns);
            // Park entry between wake() and the unpark; unstamped (never parked) = the whole span is busy.
            let pk = at(&PARK_FIRST, w_ns, un);
            let busy = std::time::Duration::from_nanos(pk - w_ns);
            // Caller poll return inside the busy span; unstamped (never returned before park/task) = all busy is the caller.
            let ce = at(&CALLER_EXIT_FIRST, w_ns, pk);
            let busy_caller = std::time::Duration::from_nanos(ce - w_ns);
            // Root-future poll return inside the rest span; unstamped = the whole rest is post.
            let rx = if ROOT_EXIT_FIRST.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                ce
            } else {
                at(&ROOT_EXIT_FIRST, ce, pk)
            };
            let rest_root = std::time::Duration::from_nanos(rx - ce);
            // Prewarm arm inside the root span (unstamped = 0).
            let pw_in = at(&PREWARM_ENTER, ce, rx);
            let pw_out = at(&PREWARM_EXIT, pw_in, rx);
            let root_prewarm = if PREWARM_ENTER.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                std::time::Duration::ZERO
            } else {
                std::time::Duration::from_nanos(pw_out - pw_in)
            };
            let sub = |i: usize| {
                std::time::Duration::from_nanos(
                    PREWARM_SUBS[i].load(std::sync::atomic::Ordering::Relaxed),
                )
                .min(root_prewarm)
            };
            let (pw_e, pw_g, pw_p) = (sub(0), sub(1), sub(2));
            let pw_gn = sub(3).min(pw_g);
            let pw_other = root_prewarm.saturating_sub(pw_e + pw_g + pw_p);
            let rest_total = busy
                .min(park)
                .min(sched)
                .saturating_sub(busy_caller.min(busy));
            let runq = std::time::Duration::from_nanos(pe - un);
            SendClock {
                io_rest_root: rest_root.min(rest_total),
                io_root_prewarm: root_prewarm.min(rest_root),
                io_root_other: rest_root.saturating_sub(root_prewarm.min(rest_root)),
                io_pw_engine: pw_e,
                io_pw_global: pw_g,
                io_pw_gnew: pw_gn,
                io_pw_geval: pw_g - pw_gn,
                io_pw_precompile: pw_p,
                io_pw_other: pw_other,
                io_rest_post: rest_total.saturating_sub(rest_root.min(rest_total)),
                io_sched_park: park.min(sched),
                io_sched_busy: busy.min(park).min(sched),
                io_sched_idle: park.min(sched).saturating_sub(busy.min(park)),
                io_busy_caller: busy_caller.min(busy).min(park).min(sched),
                io_busy_rest: busy
                    .min(park)
                    .min(sched)
                    .saturating_sub(busy_caller.min(busy)),
                io_sched_runq: runq.min(sched.saturating_sub(park)),
                io_sched_task: sched.saturating_sub(park).saturating_sub(runq),
                io_wake_call: wake_call,
                io_wake_sched: sched,
                io_wake: wake,
                io_dispatch: handoff.saturating_sub(wake),
                io_handoff: handoff,
                io_sock: write.saturating_sub(handoff),
                io_write: write,
                io_server: server,
                io_read: read,
                ..clock
            }
        }
    };
    if nettrace::enabled() {
        let clen = resp
            .headers()
            .get(hyper::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("-");
        nettrace::emit(
            "req",
            &format!(
                "{url}\t{t_start}\t{}\t{}\t{:?}\t{clen}\t{method}",
                nettrace::now_us() - t_start,
                resp.status().as_u16(),
                resp.version()
            ),
        );
    }
    Ok((resp, clock))
}

fn collect_headers(resp: &hyper::Response<Incoming>) -> Vec<(String, String)> {
    resp.headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap_or("").to_owned()))
        .collect()
}

fn content_encoding(resp: &hyper::Response<Incoming>) -> Option<String> {
    resp.headers()
        .get(CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
}

/// Build an `AsyncBufRead` over a hyper body's data frames (dropping trailers).
/// `Box::pin` makes the async-`filter_map` stream `Unpin`, which the decoders need.
fn body_reader(body: Incoming) -> impl tokio::io::AsyncBufRead + Send {
    let data = Box::pin(BodyStream::new(body).filter_map(|frame| async move {
        match frame {
            Ok(f) => f.into_data().ok().map(Ok),
            Err(e) => Some(Err(std::io::Error::other(e))),
        }
    }));
    tokio::io::BufReader::new(StreamReader::new(data))
}

/// Wrap `reader` in the right `Content-Encoding` decoder (gzip/br/deflate/identity),
/// as a boxed `AsyncRead`.
fn wrap_decoder<R: tokio::io::AsyncBufRead + Unpin + Send + 'static>(
    reader: R,
    encoding: Option<&str>,
) -> std::pin::Pin<Box<dyn tokio::io::AsyncRead + Send>> {
    use async_compression::tokio::bufread as ac;
    match encoding {
        Some("gzip") | Some("x-gzip") => Box::pin(ac::GzipDecoder::new(reader)),
        Some("br") => Box::pin(ac::BrotliDecoder::new(reader)),
        Some("deflate") => Box::pin(ac::ZlibDecoder::new(reader)),
        _ => Box::pin(reader), // identity / unknown
    }
}

/// Stream the response body, decode `Content-Encoding` on the fly, and hand each
/// decoded chunk to `on_chunk` (never buffering the whole body).
async fn stream_body_decoded<F: FnMut(&[u8])>(
    body: Incoming,
    encoding: Option<&str>,
    on_chunk: &mut F,
) -> Result<()> {
    let mut decoded = wrap_decoder(body_reader(body), encoding);
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = decoded.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        on_chunk(&buf[..n]);
    }
    Ok(())
}

/// Buffer the whole response body, decoding `Content-Encoding` on the fly. (The
/// streaming counterpart is [`stream_body_decoded`]; both share [`body_reader`] +
/// [`wrap_decoder`].)
async fn read_body_decoded(body: Incoming, encoding: Option<&str>) -> Result<Bytes> {
    let mut decoded = wrap_decoder(body_reader(body), encoding);
    let mut out = Vec::new();
    decoded.read_to_end(&mut out).await?;
    Ok(Bytes::from(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn rejects_unknown_scheme() {
        let err = rt().block_on(fetch("ftp://example.com/")).unwrap_err();
        assert!(err.to_string().contains("scheme"), "got: {err}");
    }

    /// **The streaming-request gate.** `request_streaming` must do the three things
    /// `fetch_streaming` cannot — carry a method, request headers and a body — and, the part that
    /// matters most, hand the caller its **headers before the body**, then each chunk **as it comes
    /// off the socket**.
    ///
    /// The falsifiable claim is a TIMING one, because that is the only kind buffering cannot fake:
    /// the server holds the second half of the body back for 250ms, so an implementation that
    /// collected the whole body before calling back would deliver both chunks at the same instant.
    /// Here the first chunk must land well before the last.
    #[test]
    fn request_streaming_carries_the_request_and_delivers_the_body_as_it_arrives() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = rt();
        let (addr, req_seen) = rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap().to_string();
            let req_seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let r = req_seen.clone();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let r = r.clone();
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 8192];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        *r.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();

                        // Headers, then half the body, then a real pause, then the rest.
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                                  Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                        let _ = sock.flush().await;
                        let _ = sock
                            .write_all(b"18\r\ndata: {\"delta\":\"Hello\"}\n\r\n")
                            .await;
                        let _ = sock.flush().await;
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        let _ = sock
                            .write_all(b"19\r\ndata: {\"delta\":\" world\"}\n\r\n")
                            .await;
                        let _ = sock.flush().await;
                        let _ = sock.write_all(b"0\r\n\r\n").await;
                        let _ = sock.flush().await;
                    });
                }
            });
            (addr, req_seen)
        });

        let started = std::time::Instant::now();
        let head: std::sync::Arc<std::sync::Mutex<Option<(u16, u128)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        let chunks: std::sync::Arc<std::sync::Mutex<Vec<(String, u128)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (h, c) = (head.clone(), chunks.clone());

        let meta = rt
            .block_on(request_streaming(
                "POST",
                &format!("http://{addr}/v1/chat"),
                &[("authorization", "Bearer sk-test"), ("x-a", "1")],
                Bytes::from_static(b"{\"prompt\":\"hi\"}"),
                |m| *h.lock().unwrap() = Some((m.status, started.elapsed().as_millis())),
                |bytes| {
                    c.lock().unwrap().push((
                        String::from_utf8_lossy(bytes).to_string(),
                        started.elapsed().as_millis(),
                    ));
                },
            ))
            .expect("streaming request succeeded");

        // The request carried what a page's fetch() put on it.
        let req = req_seen.lock().unwrap().clone();
        assert!(req.starts_with("POST "), "method reached the wire: {req:?}");
        assert!(
            req.to_lowercase().contains("authorization: bearer sk-test"),
            "request headers reached the wire — an API call without its Authorization is a 401: {req:?}"
        );
        assert!(
            req.contains("{\"prompt\":\"hi\"}"),
            "the request body reached the wire: {req:?}"
        );

        // Headers arrived, and arrived FIRST.
        let (status, head_ms) = head.lock().unwrap().expect("on_head fired");
        assert_eq!(status, 200);
        assert_eq!(meta.status, 200);
        let got = chunks.lock().unwrap().clone();
        assert!(!got.is_empty(), "the body was delivered in chunks");
        assert!(
            head_ms <= got[0].1,
            "on_head must fire BEFORE the first body chunk — that is when a page's fetch() promise \
             resolves, and resolving later hands the page a stream that is already complete"
        );

        // THE claim: the body was delivered as it arrived, not collected and handed over at the end.
        let body: String = got.iter().map(|(s, _)| s.as_str()).collect();
        assert!(
            body.contains("Hello") && body.contains(" world"),
            "the whole body arrived across the chunks: {body:?}"
        );
        let (first_ms, last_ms) = (got[0].1, got[got.len() - 1].1);
        assert!(
            last_ms >= first_ms + 200,
            "G_STREAM: the first chunk must be delivered ~250ms before the last — the server held \
             the second half back that long. A buffered implementation delivers both at the same \
             instant. first={first_ms}ms last={last_ms}ms chunks={}",
            got.len()
        );
    }

    /// **The T4 form-POST gate.** A native `<form method=post>` login: `post_document` must send the
    /// body as a POST, and then follow the login flow's POST→redirect→GET — landing on (and
    /// returning the body of) the *redirected* page, not the bare 303. RED against a `post_document`
    /// that doesn't follow the redirect (returns the empty 303 body) or doesn't POST at all.
    #[test]
    fn post_document_posts_the_body_then_follows_the_redirect() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = rt();
        let (addr, method_seen, body_seen) = rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap().to_string();
            let method_seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let body_seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            let (m, b) = (method_seen.clone(), body_seen.clone());
            let base = addr.clone();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let (m, b, base) = (m.clone(), b.clone(), base.clone());
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let line0 = req.lines().next().unwrap_or("").to_string();
                        let resp = if line0.starts_with("POST") {
                            // Record what the POST carried, then redirect-as-GET (the PRG pattern).
                            *m.lock().unwrap() = "POST".into();
                            if let Some(body) = req.split("\r\n\r\n").nth(1) {
                                *b.lock().unwrap() = body.trim_end_matches('\0').to_string();
                            }
                            format!(
                                "HTTP/1.1 303 See Other\r\nLocation: http://{base}/landed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            )
                        } else {
                            // The followed GET lands here.
                            let page = "<!doctype html><title>Dashboard</title>welcome ada";
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                page.len(),
                                page
                            )
                        };
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.flush().await;
                    });
                }
            });
            (addr, method_seen, body_seen)
        });

        let resp = rt
            .block_on(post_document(
                &format!("http://{addr}/login"),
                "application/x-www-form-urlencoded",
                Bytes::from_static(b"user=ada&pw=hunter2"),
                None,
            ))
            .expect("post_document");

        assert_eq!(*method_seen.lock().unwrap(), "POST", "must POST, not GET");
        assert!(
            body_seen.lock().unwrap().contains("user=ada&pw=hunter2"),
            "the server must receive the urlencoded body, got: {:?}",
            body_seen.lock().unwrap()
        );
        assert_eq!(resp.status, 200, "must follow the 303 to the landing page");
        assert!(
            resp.decoded_text().contains("welcome ada"),
            "must return the REDIRECTED page's body, not the empty 303"
        );
        assert!(
            resp.final_url.as_str().ends_with("/landed"),
            "final_url must be the redirect target, got: {}",
            resp.final_url
        );
    }

    /// **The cross-site POST-navigation CSRF gate.** A `SameSite=Lax` session cookie must ride an
    /// ordinary **same-site** login POST (or the user lands logged out) but must be **withheld** on a
    /// **cross-site** form POST — the CSRF case where `evil.example` auto-submits a POST to the
    /// target with the victim's session cookie. RED against `post_document` ignoring the initiator
    /// (attaching the flat jar unconditionally, which shipped `Lax` cross-site).
    #[test]
    fn post_document_withholds_a_lax_cookie_on_a_cross_site_post() {
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = rt();
        let (addr, cookie_lines) = rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap().to_string();
            // The `Cookie:` header of each request the server receives, in arrival order.
            let cookie_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            let sink = cookie_lines.clone();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let sink = sink.clone();
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let cookie = req
                            .lines()
                            .find(|l| l.to_ascii_lowercase().starts_with("cookie:"))
                            .unwrap_or("")
                            .to_string();
                        sink.lock().unwrap().push(cookie);
                        let _ = sock
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                            .await;
                        let _ = sock.flush().await;
                    });
                }
            });
            (addr, cookie_lines)
        });

        // A Lax session cookie set by the target origin itself.
        let target = Url::parse(&format!("http://{addr}/")).unwrap();
        cookie_jar()
            .lock()
            .unwrap()
            .store(&target, "csrf_sid=secret; SameSite=Lax; Path=/");

        let post = |initiator: Option<&str>| {
            rt.block_on(post_document(
                &format!("http://{addr}/action"),
                "application/x-www-form-urlencoded",
                Bytes::from_static(b"x=1"),
                initiator,
            ))
            .expect("post_document")
        };

        // Cross-site initiator (a different registrable domain) → Lax is WITHHELD.
        post(Some("https://evil.example/"));
        // Same-site initiator (the target itself) → Lax IS sent.
        post(Some(&format!("http://{addr}/")));

        let lines = cookie_lines.lock().unwrap();
        assert_eq!(lines.len(), 2, "server should have seen two POSTs");
        assert!(
            !lines[0].contains("csrf_sid"),
            "cross-site POST must WITHHOLD the Lax cookie, got: {:?}",
            lines[0]
        );
        assert!(
            lines[1].contains("csrf_sid"),
            "same-site login POST must SEND the Lax cookie, got: {:?}",
            lines[1]
        );
    }

    #[test]
    fn user_agent_is_honest() {
        let ua = user_agent();
        // Truthful: names Manuk + the universal Mozilla/5.0 compat token.
        assert!(ua.starts_with("Mozilla/5.0 ("), "got: {ua}");
        assert!(ua.contains("Manuk/"), "must name Manuk: {ua}");
        // The no-mimicry guard: never impersonate a mainstream browser engine.
        for competitor in [
            "Chrome",
            "Safari",
            "Firefox",
            "Edg",
            "AppleWebKit",
            "Gecko/",
        ] {
            assert!(
                !ua.contains(competitor),
                "UA must not mimic {competitor}: {ua}"
            );
        }
    }

    #[test]
    fn preconnect_policy_is_same_origin_only() {
        let cur = "https://example.com/page";
        // Same origin (any path) → allowed.
        assert!(Preconnector::classify(cur, "https://example.com/other").is_ok());
        // Cross-origin (host/scheme/port differ) → refused for privacy.
        assert_eq!(
            Preconnector::classify(cur, "https://evil.test/track"),
            Err(Preconnect::DeclinedCrossOrigin)
        );
        assert_eq!(
            Preconnector::classify(cur, "http://example.com/"),
            Err(Preconnect::DeclinedCrossOrigin) // scheme differs → different origin
        );
        assert_eq!(
            Preconnector::classify(cur, "https://example.com:8443/"),
            Err(Preconnect::DeclinedCrossOrigin) // port differs
        );
        // Non-http(s) target → declined.
        assert_eq!(
            Preconnector::classify(cur, "ftp://example.com/"),
            Err(Preconnect::DeclinedScheme)
        );
    }

    #[tokio::test]
    #[ignore = "requires network access"]
    async fn preconnect_warms_then_skips_recent() {
        let pc = Preconnector::new();
        // Same-origin hover → warm the connection (TCP+TLS, no request).
        let first = pc
            .preconnect("https://example.com/", "https://example.com/path")
            .await;
        assert_eq!(first, Preconnect::Warmed);
        // A second hover within the idle window is skipped.
        let second = pc
            .preconnect("https://example.com/", "https://example.com/other")
            .await;
        assert_eq!(second, Preconnect::SkippedRecent);
        // Cross-origin is refused without touching the network.
        assert_eq!(
            pc.preconnect("https://example.com/", "https://other.test/")
                .await,
            Preconnect::DeclinedCrossOrigin
        );
    }

    // GATE (U-2): an attachment body is **streamed to disk** — larger than any single read buffer,
    // written via `.part`→rename, its exact bytes on disk — proving the download path no longer
    // depends on buffering the whole file in RAM. Falsifiable: before this tick there was no
    // stream-to-disk sink at all (the download was `resp.body.to_vec()`), so this could not pass.
    #[tokio::test]
    async fn attachment_streams_to_disk_without_buffering() {
        let dir = std::env::temp_dir().join(format!("manuk-dl-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // 200_000 bytes > the 64 KiB read buffer → the stream loop MUST run several iterations.
        let big: Vec<u8> = (0..200_000usize).map(|i| (i % 251) as u8).collect();
        let url = Url::parse("https://host.test/path/weights.bin").unwrap();
        let (path, filename, bytes) = stream_attachment_to_disk(
            Some("attachment; filename=\"model.bin\""),
            &url,
            &dir,
            &big[..], // an in-memory `AsyncRead`, standing in for the decoded socket body
        )
        .await
        .expect("stream to disk");
        assert_eq!(
            filename, "model.bin",
            "Content-Disposition filename honoured"
        );
        assert_eq!(bytes, big.len() as u64, "reported size is the full body");
        assert!(path.exists(), "the download landed at {}", path.display());
        assert!(
            !dir.join("model.bin.part").exists(),
            ".part file was renamed away on completion"
        );
        let on_disk = std::fs::read(&path).expect("read back");
        assert_eq!(on_disk, big, "every streamed byte reached disk, in order");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn charset_via_content_type() {
        // 0xE9 is `é` in windows-1252.
        let s = charset::decode_html(
            b"<html>caf\xe9</html>",
            Some("text/html; charset=windows-1252"),
        );
        assert!(s.contains("café"), "got: {s}");
    }

    #[test]
    fn charset_via_meta_prescan() {
        let s = charset::decode_html(b"<meta charset=\"windows-1252\"><p>caf\xe9</p>", None);
        assert!(s.contains("café"), "got: {s}");
    }

    #[test]
    fn charset_bom_wins_over_content_type() {
        // UTF-8 BOM must override a conflicting Content-Type charset.
        let s = charset::decode_html(
            "\u{feff}<p>über</p>".as_bytes(),
            Some("text/html; charset=windows-1252"),
        );
        assert!(s.contains("über"), "got: {s}");
    }

    // Live network tests — run with `cargo test -p manuk-net -- --ignored`.
    #[tokio::test]
    #[ignore = "requires network access"]
    async fn fetches_example_com_and_negotiates_h2() {
        let resp = fetch("https://example.com/").await.unwrap();
        assert_eq!(resp.status, 200);
        assert!(resp.text().to_lowercase().contains("example domain"));
        // example.com offers h2 via ALPN.
        assert_eq!(resp.http_version, HttpVersion::Http2, "expected HTTP/2");
    }

    #[tokio::test]
    #[ignore = "requires network access"]
    async fn streaming_fetch_reassembles_body() {
        // Stream example.com and reassemble the chunks; the result must equal the
        // buffered fetch's body (proves the chunked path decodes identically), and it
        // should arrive in one or more chunks.
        let mut chunks = 0usize;
        let mut assembled = Vec::new();
        let meta = fetch_streaming("https://example.com/", |c| {
            chunks += 1;
            assembled.extend_from_slice(c);
        })
        .await
        .unwrap();
        assert_eq!(meta.status, 200);
        assert!(chunks >= 1, "body delivered in at least one chunk");
        let text = String::from_utf8_lossy(&assembled);
        assert!(text.to_lowercase().contains("example domain"));

        let buffered = fetch("https://example.com/").await.unwrap();
        assert_eq!(
            assembled,
            buffered.body.as_ref(),
            "streamed body must match the buffered body"
        );
    }

    #[tokio::test]
    #[ignore = "requires network access"]
    async fn connection_pool_reused() {
        // Two sequential same-origin fetches through the shared pooled client; the
        // second reuses the idle connection (no new TLS handshake).
        let a = fetch("https://example.com/").await.unwrap();
        let b = fetch("https://example.com/").await.unwrap();
        assert_eq!(a.status, 200);
        assert_eq!(b.status, 200);
    }

    /// ⚠⚠⚠ **THE `Content-Encoding` DISPATCH HAD NO GATE THE WALL RUNS.** The only test that
    /// touched it was `decodes_gzip` below — `#[ignore]`d, because it fetches httpbin. So the one
    /// decision that stands between a compressed HTTP body and the HTML parser was executed by
    /// nothing, and the audit that found it (surface audit #80) was looking for exactly this shape:
    /// a rule whose only exercise needs an input the harness cannot build.
    ///
    /// It can be built. `async-compression` ships the ENCODERS under the same features as the
    /// decoders, so every row here is produced in-process with no network and no fixture file.
    ///
    /// ```text
    ///                                                       asserted
    ///   gzip                round-trips                        yes
    ///   br                  round-trips                        yes
    ///   deflate (zlib)      round-trips                        yes
    ///   None                passes through unchanged           yes
    ///   "identity"          passes through unchanged           yes
    ///   INVALID bytes labelled `gzip`   ERRORS, not garbage     yes   ← the row that matters
    ///   an UNKNOWN coding (`zstd`)      passes through          NO    ← see below
    /// ```
    ///
    /// ⭐ **THE INVALID-GZIP ROW IS THE ONE WITH A CONSEQUENCE.** A decoder that swallowed the
    /// error and yielded what it had would hand a truncated or corrupt document to the parser,
    /// which renders as a half-page with no error anywhere — the silent-fail class this project
    /// keeps catching. The `?` in `stream_body_decoded` is what makes it loud, and nothing asserted
    /// that.
    ///
    /// ⚠ **THE UNKNOWN-CODING ROW IS DELIBERATELY NOT ASSERTED, AND THAT IS A REFUSAL WITH A
    /// REASON.** `wrap_decoder`'s `_ =>` arm hands an unrecognised coding to the parser as
    /// IDENTITY. `Content-Encoding: zstd` became Baseline in 2026 while this engine's v1 scope
    /// defers zstd, so the arm is now reachable on the live web — and the two candidate behaviours
    /// (pass through, per the Fetch Standard's "unknown codings are not decoded", vs fail the load,
    /// which is what Chrome does for a coding it advertised) **could not be arbitrated here: this
    /// environment refuses to bind a listening socket, so no local server could serve the header to
    /// headless Chrome.** Asserting either answer would bank a guess. Recorded in
    /// `docs/loop/SURFACE-AUDIT.md` #80 with the exact line, and left for a tick that can measure it.
    ///
    /// ⚠ We advertise `gzip, deflate, br` and NOT `zstd`, so a conforming server never sends it —
    /// which is why this is an audit finding and not an outage.
    #[tokio::test]
    async fn content_encoding_decodes_what_it_claims_and_refuses_what_it_cannot() {
        use async_compression::tokio::bufread as ac;
        use tokio::io::AsyncReadExt;

        const PLAIN: &[u8] =
            b"<!doctype html><html><body><h1>hello, content-encoding</h1></body></html>";

        async fn through(bytes: Vec<u8>, encoding: Option<&str>) -> std::io::Result<Vec<u8>> {
            let reader = tokio::io::BufReader::new(std::io::Cursor::new(bytes));
            let mut decoded = wrap_decoder(reader, encoding);
            let mut out = Vec::new();
            decoded.read_to_end(&mut out).await?;
            Ok(out)
        }
        async fn encode<E, F>(make: F) -> Vec<u8>
        where
            E: tokio::io::AsyncRead + Unpin,
            F: FnOnce(tokio::io::BufReader<std::io::Cursor<&'static [u8]>>) -> E,
        {
            let mut e = make(tokio::io::BufReader::new(std::io::Cursor::new(PLAIN)));
            let mut out = Vec::new();
            e.read_to_end(&mut out)
                .await
                .expect("encoding must succeed");
            out
        }

        let gz = encode(ac::GzipEncoder::new).await;
        let br = encode(ac::BrotliEncoder::new).await;
        let zl = encode(ac::ZlibEncoder::new).await;

        // ── VACUITY. Every compressed body must actually DIFFER from the plain one, or a decoder
        //    that returned its input unchanged would pass all three round-trip rows.
        for (name, bytes) in [("gzip", &gz), ("br", &br), ("deflate", &zl)] {
            assert_ne!(
                bytes.as_slice(),
                PLAIN,
                "VACUOUS: the {name} encoder produced the plain bytes, so its round-trip row would                  pass against a decoder that does nothing"
            );
        }

        for (label, bytes) in [("gzip", gz), ("br", br), ("deflate", zl)] {
            let got = through(bytes, Some(label)).await.expect("must decode");
            assert_eq!(
                got, PLAIN,
                "G_CONTENT_ENCODING: a body labelled `{label}` must decode back to what was encoded"
            );
        }

        // Identity, both spellings — the body is handed on untouched.
        for enc in [None, Some("identity")] {
            let got = through(PLAIN.to_vec(), enc)
                .await
                .expect("must pass through");
            assert_eq!(
                got, PLAIN,
                "G_CONTENT_ENCODING: {enc:?} must pass the body through unchanged"
            );
        }

        // ⭐ THE ROW WITH A CONSEQUENCE: bytes that are NOT gzip, labelled `gzip`. This must be an
        //    ERROR and not a short read — a decoder that yielded what it had would hand a truncated
        //    document to the HTML parser, which renders as a half-page with no error anywhere.
        let err = through(PLAIN.to_vec(), Some("gzip")).await;
        assert!(
            err.is_err(),
            "G_CONTENT_ENCODING: a body labelled `gzip` that is not gzip must FAIL the read, not              yield {} bytes of whatever it had — that is how corrupt HTML reaches the parser with              no error anywhere",
            err.map(|v| v.len()).unwrap_or(0)
        );
    }

    // ── HOW THIS GOES RED ──────────────────────────────────────────────────────────────────
    //
    // N1  `wrap_decoder`'s `Some("gzip")` arm returns the reader unwrapped
    //       -> the gzip round-trip row fails (it reads back the compressed bytes), and the
    //          invalid-gzip row ALSO fails because nothing errors any more. One mutation, both
    //          halves, which is what says the decode and the refusal are the same decision.
    // N2  swap the `br` and `deflate` arms
    //       -> both of those rows fail and gzip stays green: the dispatch is by NAME, not by
    //          sniffing, so a mislabelled decoder is silently wrong on exactly two codings.
    // N3  make `read_to_end` errors into `Ok(partial)` at the call site
    //       -> only the invalid-gzip row fails. That is the silent-fail this gate exists to refuse.

    #[tokio::test]
    #[ignore = "requires network access"]
    async fn decodes_gzip() {
        // httpbin gzips the body; our async-compression path must decode it to JSON.
        let resp = fetch("https://httpbin.org/gzip").await.unwrap();
        assert_eq!(resp.status, 200);
        assert!(resp.text().contains("\"gzipped\""), "body: {}", resp.text());
    }
}
