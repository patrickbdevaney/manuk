//! One renderer process: one site. Gets fd 3 (its only link to the broker), sandboxes itself, then serves requests.
//! `--no-sandbox` exists for the red control in the gate test only (a renderer started with it is unconfined).
use manuk_isolation::proto::{self, AgentReply, AgentReq, Down, ProbeReport, TabReply, TabReq, Up};
use manuk_isolation::sandbox;
use manuk_net::transport::{NetReply, NetReq, Transport};
use std::io::{BufReader, BufWriter};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

/// The renderer's one socket. A single thread reads it ([`split`]) and routes each frame: `Down::Net` answers to the
/// seam caller, everything else to the main loop. The engine calls the seam from background tasks too (the WebSocket
/// pump, a streaming fetch), and a caller reading the socket itself could swallow the broker's next command.
struct Chan {
    w: Mutex<BufWriter<UnixStream>>,
    /// Held for one whole request/answer: at most one `Net` request is outstanding.
    net: Mutex<Receiver<NetReply>>,
}
impl Chan {
    fn send(&self, m: &Up) -> std::io::Result<()> {
        proto::write(&mut *self.w.lock().unwrap(), m)
    }
}

/// Start the reader thread. Both receivers disconnect when the broker's end closes.
fn split(sock: UnixStream) -> (Arc<Chan>, Receiver<Down>) {
    let mut r = BufReader::new(sock.try_clone().expect("dup"));
    let (down_tx, down_rx) = channel();
    let (net_tx, net_rx) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(m)) = proto::read::<_, Down>(&mut r) {
            let sent = match m {
                Down::Net(reply) => net_tx.send(reply).is_ok(),
                m => down_tx.send(m).is_ok(),
            };
            if !sent {
                break;
            }
        }
    });
    let chan = Chan {
        w: Mutex::new(BufWriter::new(sock)),
        net: Mutex::new(net_rx),
    };
    (Arc::new(chan), down_rx)
}

/// The renderer's only way to the network: the broker socket. One request, one reply, under one lock.
struct Seam {
    chan: Arc<Chan>,
    site: String,
}
impl Transport for Seam {
    fn call(&self, mut req: NetReq) -> NetReply {
        match &mut req {
            NetReq::StreamOpen { initiator, .. } | NetReq::Prefix { initiator, .. }
                if initiator.is_empty() =>
            {
                *initiator = format!("https://{}/", self.site);
            }
            // The engine loads scripts and stylesheets with no initiator. Here that means "this renderer's page";
            // without it the broker reads the TARGET as the initiator and refuses every cross-site (CDN) subresource.
            NetReq::FetchFrom { initiator, .. } if initiator.is_none() => {
                *initiator = Some(format!("https://{}/", self.site));
            }
            _ => {}
        }
        seam_call(&self.chan, req)
    }
}

fn seam_call(chan: &Chan, req: NetReq) -> NetReply {
    let replies = chan.net.lock().unwrap();
    if chan.send(&Up::Net(req)).is_err() {
        return NetReply::Err("broker socket closed".into());
    }
    replies
        .recv()
        .unwrap_or_else(|_| NetReply::Err("broker socket closed".into()))
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("VmRSS:")
                    .map(|v| v.trim().trim_end_matches("kB").trim().parse().unwrap_or(0))
            })
        })
        .unwrap_or(0)
}

fn count(n: &manuk_a11y::A11yNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn errstr<T>(r: std::io::Result<T>) -> Result<(), String> {
    r.map(|_| ()).map_err(|e| {
        e.raw_os_error()
            .map(|c| format!("errno {c}"))
            .unwrap_or_else(|| e.to_string())
    })
}

fn raw_socket(domain: i32, ty: i32) -> Result<(), String> {
    let fd = unsafe { libc::socket(domain, ty, 0) };
    if fd < 0 {
        return Err(format!(
            "errno {}",
            std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
        ));
    }
    unsafe { libc::close(fd) };
    Ok(())
}

fn raw_connect(host: &str) -> Result<(), String> {
    let (ip, port) = host.rsplit_once(':').unwrap_or(("127.0.0.1", "9"));
    let a: std::net::SocketAddr = format!("{ip}:{port}")
        .parse()
        .map_err(|_| "bad addr".to_string())?;
    // std would call socket() first; a compromised renderer could equally call connect() on a socket it already had.
    errstr(std::net::TcpStream::connect_timeout(
        &a,
        std::time::Duration::from_millis(300),
    ))
}

fn probe(file: &str, host: &str, broker_ok: bool) -> ProbeReport {
    ProbeReport {
        open_file: errstr(std::fs::File::open(file)),
        write_file: errstr(std::fs::write(format!("{file}.renderer-wrote"), b"x")),
        tcp_socket: raw_socket(libc::AF_INET, libc::SOCK_STREAM),
        tcp_connect: raw_connect(host),
        udp_socket: raw_socket(libc::AF_INET, libc::SOCK_DGRAM),
        unix_socket: raw_socket(libc::AF_UNIX, libc::SOCK_STREAM),
        exec: errstr(std::process::Command::new("/bin/true").status()),
        broker_socket_still_works: broker_ok,
    }
}

fn serve_agent(b: &mut manuk_agent::AgentBrowser, req: AgentReq) -> AgentReply {
    use manuk_agent::BrowserAction;
    let rt = manuk_net::runtime();
    let err = |e: anyhow::Error| AgentReply::Err {
        error: format!("{e:#}"),
    };
    let act = |b: &mut manuk_agent::AgentBrowser, a: BrowserAction| match rt.block_on(b.perform(a))
    {
        Ok(o) => AgentReply::Done {
            outcome: format!("{o:?}"),
        },
        Err(e) => err(e),
    };
    let done = |r: anyhow::Result<()>| match r {
        Ok(()) => AgentReply::Done {
            outcome: String::new(),
        },
        Err(e) => err(e),
    };
    let activated = |r: anyhow::Result<manuk_agent::Activation>| match r {
        Ok(activation) => AgentReply::Activated { activation },
        Err(e) => err(e),
    };
    let role =
        |r: &str| manuk_a11y::Role::parse(r).ok_or_else(|| anyhow::anyhow!("unknown role {r}"));
    match req {
        AgentReq::Viewport { w, h } => {
            b.set_viewport(w, h);
            done(Ok(()))
        }
        AgentReq::Look => match b.observe() {
            Ok(o) => AgentReply::Look {
                url: o.url,
                title: o.title,
                text: o.text,
                links: o.links.into_iter().map(|l| (l.text, l.href)).collect(),
                semantics: o.semantics,
                scroll_y: o.scroll_y,
                content_height: o.content_height,
                viewport: o.viewport,
            },
            Err(e) => err(e),
        },
        AgentReq::Screenshot => {
            rt.block_on(b.load_visuals());
            AgentReply::Png {
                bytes: b.screenshot_png().ok(),
            }
        }
        AgentReq::ClickByName { role: r, name } => {
            activated(role(&r).and_then(|r| rt.block_on(b.click_by_name(&r, &name))))
        }
        AgentReq::ClickAt { x, y } => activated(rt.block_on(b.click_at(x, y))),
        AgentReq::SubmitForm { field } => activated(match field {
            Some((r, n)) => role(&r).and_then(|r| rt.block_on(b.submit(Some((&r, n.as_str()))))),
            None => rt.block_on(b.submit(None)),
        }),
        AgentReq::Back => done(rt.block_on(b.back())),
        AgentReq::Forward => done(rt.block_on(b.forward())),
        AgentReq::ScrollTo { role: r, name } => done(role(&r).and_then(|r| b.scroll_to(&r, &name))),
        AgentReq::Navigate { url } => act(b, BrowserAction::Navigate(url)),
        AgentReq::Click { role, name } => match manuk_a11y::Role::parse(&role) {
            Some(role) => act(b, BrowserAction::Click { role, name }),
            None => AgentReply::Err {
                error: format!("unknown role {role}"),
            },
        },
        AgentReq::Type { field, text } => act(b, BrowserAction::Type { field, text }),
        AgentReq::Submit => act(b, BrowserAction::Submit { near: None }),
        AgentReq::Scroll { dy } => act(b, BrowserAction::ScrollBy(dy)),
        AgentReq::Settle => {
            rt.block_on(b.settle());
            AgentReply::Done {
                outcome: "settled".into(),
            }
        }
        AgentReq::Eval { js } => match rt.block_on(b.eval_value(&js)) {
            Ok(value) => AgentReply::Value { value },
            Err(e) => err(e),
        },
        AgentReq::Observe => match b.a11y_tree() {
            Ok(t) => AgentReply::Snapshot {
                nodes: count(&t),
                text: proto::render_tree(&t),
            },
            Err(e) => err(e),
        },
        AgentReq::ObserveDiff => match b.observe_diff() {
            Ok(d) => {
                let f = |v: Vec<(manuk_a11y::Role, String)>| {
                    v.into_iter()
                        .map(|(r, n)| format!("{} {n:?}", r.as_str()))
                        .collect()
                };
                AgentReply::Diff {
                    added: f(d.added),
                    removed: f(d.removed),
                }
            }
            Err(e) => err(e),
        },
    }
}

/// A top-level navigation: a document, or an attachment the broker downloads (this process cannot write files).
fn navigate(url: &str) -> anyhow::Result<manuk_net::DocOrDownload> {
    manuk_net::runtime().block_on(manuk_net::fetch_document_or_download(
        url,
        &manuk_net::downloads::download_dir(),
    ))
}

/// Gate hook: both streaming entry points, run for real inside the sandbox.
fn stream_probe(url: &str, fonts: &manuk_text::FontContext) -> Up {
    let rt = manuk_net::runtime();
    let t0 = std::time::Instant::now();
    let mut first = None;
    let mut body = Vec::new();
    let meta = rt.block_on(manuk_net::request_streaming(
        "GET",
        url,
        &[],
        Default::default(),
        |_| {},
        |c| {
            first.get_or_insert_with(|| t0.elapsed().as_millis() as u64);
            body.extend_from_slice(c);
        },
    ));
    let total_ms = t0.elapsed().as_millis() as u64;
    let meta = match meta {
        Ok(m) => m,
        Err(e) => {
            return Up::Failed {
                error: format!("request_streaming: {e:#}"),
            }
        }
    };
    match rt.block_on(manuk_page::fetch_streaming_page(url, fonts, 800.0)) {
        Ok((p, _)) => Up::Streamed {
            status: meta.status,
            first_chunk_ms: first.unwrap_or(total_ms),
            total_ms,
            body,
            page_title: p
                .dom()
                .find_first("title")
                .map(|t| p.dom().text_content(t))
                .unwrap_or_default(),
        },
        Err(e) => Up::Failed {
            error: format!("fetch_streaming: {e:#}"),
        },
    }
}

/// Serve one GUI-tab request against this renderer's page. The renderer owns the scroll offset.
fn serve_tab(
    page: &mut Option<manuk_page::Page>,
    scroll: &mut f32,
    fonts: &manuk_text::FontContext,
    vw: &mut f32,
    req: TabReq,
) -> TabReply {
    let err = |e: &str| TabReply::Err { error: e.into() };
    match req {
        TabReq::Crash => std::process::abort(),
        TabReq::Load { url, w, .. } => match navigate(&url) {
            Ok(manuk_net::DocOrDownload::Download {
                path,
                filename,
                bytes,
                ..
            }) => TabReply::Downloaded {
                filename,
                path: path.to_string_lossy().into_owned(),
                bytes,
            },
            Ok(manuk_net::DocOrDownload::Document(resp)) if resp.status < 400 => {
                *vw = w as f32;
                *scroll = 0.0;
                let final_url = resp.final_url.to_string();
                let html = resp.decoded_text();
                let p = manuk_net::runtime()
                    .block_on(manuk_page::Page::load_async(&html, &final_url, fonts, *vw));
                let title = p
                    .dom()
                    .find_first("title")
                    .map(|t| p.dom().text_content(t))
                    .unwrap_or_default();
                let content_height = p.content_height;
                *page = Some(p);
                TabReply::Loaded {
                    url: final_url,
                    title,
                    content_height,
                }
            }
            Ok(manuk_net::DocOrDownload::Document(resp)) => err(&format!("http {}", resp.status)),
            Err(e) => err(&format!("{e:#}")),
        },
        TabReq::Frame { w, h } => match page.as_ref() {
            None => err("no page"),
            Some(p) => {
                let c = p.paint_scrolled(fonts, w, h, *scroll);
                TabReply::Frame {
                    w: c.width(),
                    h: c.height(),
                    rgba: c.rgba_bytes().to_vec(),
                }
            }
        },
        TabReq::ScrollBy { dy } => match page.as_ref() {
            None => err("no page"),
            Some(p) => {
                let max = (p.content_height - 1.0).max(0.0);
                *scroll = (*scroll + dy).clamp(0.0, max);
                TabReply::Scrolled { scroll_y: *scroll }
            }
        },
        TabReq::Click { x, y } => match page.as_mut() {
            None => err("no page"),
            Some(p) => {
                let (dx, dy) = (x, y + *scroll);
                let hit = p.a11y_tree().hit_test(dx, dy).map(|n| n.node);
                let Some(hit) = hit else {
                    return TabReply::Clicked { navigate: None };
                };
                let proceed = p.dispatch_click_at(dx, dy, fonts, *vw);
                // A link's default action is a navigation; the broker (which owns the address bar) performs it.
                let mut cur = Some(hit);
                let mut navigate = None;
                while let Some(n) = cur {
                    if p.dom().tag_name(n) == Some("a") {
                        if let Some(href) = p.dom().element(n).and_then(|e| e.attr("href")) {
                            if proceed && !href.starts_with('#') {
                                navigate = url::Url::parse(&p.final_url)
                                    .ok()
                                    .and_then(|b| b.join(href).ok())
                                    .map(|u| u.to_string());
                            }
                        }
                        break;
                    }
                    cur = p.dom().parent(n);
                }
                TabReply::Clicked { navigate }
            }
        },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let site = args
        .iter()
        .position(|a| a == "--site")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default();
    if args.iter().any(|a| a == "--lean") {
        // Gate hook: the lean agent profile (images deferred, sizes probed by `fetch_prefix`), set before any thread.
        std::env::set_var("MANUK_AGENT_PROFILE", "lean");
    }
    let partial = args
        .iter()
        .find_map(|a| a.strip_prefix("--only="))
        .map(str::to_string);
    let sandboxed = if let Some(h) = partial {
        // Gate-only mutation: install ONE half of the sandbox, to show each half is load-bearing.
        matches!(
            sandbox::enter_partial(h == "landlock", h == "seccomp"),
            sandbox::Outcome::Enforced { .. }
        )
    } else if args.iter().any(|a| a == "--no-sandbox") {
        false
    } else {
        match sandbox::enter() {
            sandbox::Outcome::Enforced { .. } => true,
            sandbox::Outcome::Unsupported(why) => {
                // Refuse: an unsandboxed per-site renderer would claim a boundary it does not have.
                eprintln!("manuk-renderer: sandbox unavailable ({why}); refusing to run");
                std::process::exit(78);
            }
        }
    };
    // W7.S6.a.b.a.a: the broker's `--jitless` must reach the process that actually runs the page's script.
    if args.iter().any(|a| a == "--jitless") {
        manuk_js::hardening::enable_jitless();
    } else {
        manuk_js::hardening::enable_baseline_only();
    }
    let sock = unsafe { UnixStream::from_raw_fd(3) };
    let (chan, down) = split(sock);
    if let Some(e) = args.iter().find_map(|a| a.strip_prefix("--bypass-seam=")) {
        // Gate-only mutation: one entry point goes around the seam, to show the sandboxed load goes red.
        manuk_net::transport::bypass_for_gate(e);
    }
    manuk_net::transport::install(Arc::new(Seam {
        chan: chan.clone(),
        site: site.clone(),
    }));
    // The runtime (threads, epoll) is created before any request, so the first load pays no surprise.
    let _ = manuk_net::runtime();
    let fonts = manuk_text::FontContext::new();
    let mut agent: Option<manuk_agent::AgentBrowser> = None;
    let mut page: Option<manuk_page::Page> = None;
    let mut tab_scroll = 0.0f32;
    let mut tab_vw = 800.0f32;
    loop {
        let Ok(msg) = down.recv() else { break };
        // Requests made during a load go out through the seam; only finished frames are written here.
        let send = |m: &Up| chan.send(m);
        match msg {
            Down::Ping => {
                let _ = send(&Up::Pong);
            }
            Down::Abort => std::process::abort(),
            Down::ProbeSyscall { nr } => {
                unsafe { libc::syscall(nr, 0usize, 0usize, 0usize) };
                let _ = send(&Up::Pong);
            }
            Down::FetchProbe { url } => {
                let reply = seam_call(
                    &chan,
                    NetReq::FetchFrom {
                        url,
                        initiator: Some(format!("https://{site}/")),
                    },
                );
                let bytes = match reply {
                    NetReply::Response(r) => Some(r.body.len()),
                    _ => None,
                };
                let _ = send(&Up::FetchResult { bytes });
            }
            Down::NetProbe { req } => {
                let r = seam_call(&chan, req);
                let _ = send(&Up::NetResult(r));
            }
            Down::Agent(req) => {
                let b = agent.get_or_insert_with(|| manuk_agent::AgentBrowser::new(800, 600));
                let reply = serve_agent(b, req);
                if send(&Up::Agent(reply)).is_err() {
                    break;
                }
            }
            Down::Tab(req) => {
                let reply = serve_tab(&mut page, &mut tab_scroll, &fonts, &mut tab_vw, req);
                if send(&Up::Tab(reply)).is_err() {
                    break;
                }
            }
            Down::Probe { file, host } => {
                let rep = probe(&file, &host, true);
                let _ = send(&Up::Probed(rep));
            }
            Down::StreamProbe { url } => {
                let up = stream_probe(&url, &fonts);
                let _ = send(&up);
            }
            Down::Navigate { url } => {
                let up = match navigate(&url) {
                    Ok(manuk_net::DocOrDownload::Download {
                        path,
                        filename,
                        bytes,
                        ..
                    }) => Up::Downloaded {
                        filename,
                        path: path.to_string_lossy().into_owned(),
                        bytes,
                    },
                    Ok(manuk_net::DocOrDownload::Document(resp)) if resp.status < 400 => {
                        let final_url = resp.final_url.to_string();
                        let html = resp.decoded_text();
                        let p = manuk_net::runtime().block_on(manuk_page::Page::load_async(
                            &html, &final_url, &fonts, 800.0,
                        ));
                        let title = p
                            .dom()
                            .find_first("title")
                            .map(|t| p.dom().text_content(t))
                            .unwrap_or_default();
                        let nodes = count(&p.a11y_tree());
                        page = Some(p);
                        Up::Loaded {
                            url,
                            title,
                            a11y_nodes: nodes,
                            rss_kb: rss_kb(),
                            sandboxed,
                        }
                    }
                    Ok(manuk_net::DocOrDownload::Document(resp)) => Up::Failed {
                        error: format!("http {}", resp.status),
                    },
                    Err(e) => Up::Failed {
                        error: format!("{e:#}"),
                    },
                };
                if send(&up).is_err() {
                    break;
                }
            }
            _ => {}
        }
    }
}
