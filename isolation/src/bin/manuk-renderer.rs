//! One renderer process: one site. Gets fd 3 (its only link to the broker), sandboxes itself, then serves requests.
//! `--no-sandbox` exists for the red control in the gate test only (a renderer started with it is unconfined).
use manuk_isolation::proto::{self, AgentReply, AgentReq, Down, ProbeReport, Up};
use manuk_isolation::sandbox;
use manuk_net::transport::{NetReply, NetReq, Transport};
use std::io::{BufReader, BufWriter};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

type Chan = (BufReader<UnixStream>, BufWriter<UnixStream>);

/// The renderer's only way to the network: the broker socket. One request, one reply, under one lock.
struct Seam {
    chan: Arc<Mutex<Chan>>,
    site: String,
}
impl Transport for Seam {
    fn call(&self, mut req: NetReq) -> NetReply {
        if let NetReq::Streaming { initiator, .. } = &mut req {
            if initiator.is_empty() {
                *initiator = format!("https://{}/", self.site);
            }
        }
        let mut g = self.chan.lock().unwrap();
        if proto::write(&mut g.1, &Up::Net(req)).is_err() {
            return NetReply::Err("broker socket closed".into());
        }
        match proto::read::<_, Down>(&mut g.0) {
            Ok(Some(Down::Net(r))) => r,
            _ => NetReply::Err("broker socket closed".into()),
        }
    }
}

fn seam_call(chan: &Arc<Mutex<Chan>>, req: NetReq) -> NetReply {
    let mut g = chan.lock().unwrap();
    if proto::write(&mut g.1, &Up::Net(req)).is_err() {
        return NetReply::Err("broker socket closed".into());
    }
    match proto::read::<_, Down>(&mut g.0) {
        Ok(Some(Down::Net(r))) => r,
        _ => NetReply::Err("broker socket closed".into()),
    }
}

/// Writes one frame under the channel lock.
struct WriteHalf(Arc<Mutex<Chan>>);
impl std::io::Write for WriteHalf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().1.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap().1.flush()
    }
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
    match req {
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let site = args
        .iter()
        .position(|a| a == "--site")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default();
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
    manuk_js::hardening::enable_baseline_only();
    let sock = unsafe { UnixStream::from_raw_fd(3) };
    let chan: Arc<Mutex<Chan>> = Arc::new(Mutex::new((
        BufReader::new(sock.try_clone().expect("dup")),
        BufWriter::new(sock),
    )));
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
    let _ = &mut page;
    loop {
        let msg = match proto::read::<_, Down>(&mut chan.lock().unwrap().0) {
            Ok(Some(m)) => m,
            _ => break,
        };
        // Replies are written under a short lock; requests during a load take the same lock inside the seam.
        let mut wr = WriteHalf(chan.clone());
        let w = &mut wr;
        match msg {
            Down::Ping => {
                let _ = proto::write(w, &Up::Pong);
            }
            Down::Abort => std::process::abort(),
            Down::ProbeSyscall { nr } => {
                unsafe { libc::syscall(nr, 0usize, 0usize, 0usize) };
                let _ = proto::write(w, &Up::Pong);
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
                let _ = proto::write(w, &Up::FetchResult { bytes });
            }
            Down::NetProbe { req } => {
                let r = seam_call(&chan, req);
                let _ = proto::write(w, &Up::NetResult(r));
            }
            Down::Agent(req) => {
                let b = agent.get_or_insert_with(|| manuk_agent::AgentBrowser::new(800, 600));
                let reply = serve_agent(b, req);
                if proto::write(w, &Up::Agent(reply)).is_err() {
                    break;
                }
            }
            Down::Probe { file, host } => {
                let rep = probe(&file, &host, true);
                let _ = proto::write(w, &Up::Probed(rep));
            }
            Down::Navigate { url } => {
                let up = match manuk_net::runtime().block_on(manuk_net::fetch_document(&url)) {
                    Ok(resp) if resp.status < 400 => {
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
                    Ok(resp) => Up::Failed {
                        error: format!("http {}", resp.status),
                    },
                    Err(e) => Up::Failed {
                        error: format!("{e:#}"),
                    },
                };
                if proto::write(w, &up).is_err() {
                    break;
                }
            }
            _ => {}
        }
    }
}
