//! One renderer process: one site. Gets fd 3 (its only link to the broker), sandboxes itself, then serves requests.
//! `--no-sandbox` exists for the red control in the gate test only (a renderer started with it is unconfined).
use manuk_isolation::proto::{self, Down, ProbeReport, Up};
use manuk_isolation::sandbox;
use std::io::{BufReader, BufWriter};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixStream;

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
    let mut r = BufReader::new(sock.try_clone().expect("dup"));
    let mut w = BufWriter::new(sock);
    let fonts = manuk_text::FontContext::new();
    let mut page: Option<manuk_page::Page> = None;
    let _ = &mut page;
    while let Ok(Some(msg)) = proto::read::<_, Down>(&mut r) {
        match msg {
            Down::Ping => {
                let _ = proto::write(&mut w, &Up::Pong);
            }
            Down::Abort => std::process::abort(),
            Down::ProbeSyscall { nr } => {
                unsafe { libc::syscall(nr, 0usize, 0usize, 0usize) };
                let _ = proto::write(&mut w, &Up::Pong);
            }
            Down::FetchProbe { url } => {
                let _ = proto::write(
                    &mut w,
                    &Up::Fetch {
                        url,
                        initiator: format!("https://{site}/"),
                    },
                );
                let bytes = match proto::read::<_, Down>(&mut r) {
                    Ok(Some(Down::FetchOk { body, .. })) => Some(body.len()),
                    _ => None,
                };
                let _ = proto::write(&mut w, &Up::FetchResult { bytes });
            }
            Down::Probe { file, host } => {
                let rep = probe(&file, &host, true);
                let _ = proto::write(&mut w, &Up::Probed(rep));
            }
            Down::Navigate { url } => {
                if proto::write(
                    &mut w,
                    &Up::Fetch {
                        url: url.clone(),
                        initiator: url.clone(),
                    },
                )
                .is_err()
                {
                    break;
                }
                let up = match proto::read::<_, Down>(&mut r) {
                    Ok(Some(Down::FetchOk { status, body })) if status < 400 => {
                        let html = String::from_utf8_lossy(&body).into_owned();
                        let p = manuk_page::Page::load(&html, &url, &fonts, 800.0);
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
                    Ok(Some(Down::FetchOk { status, .. })) => Up::Failed {
                        error: format!("http {status}"),
                    },
                    Ok(Some(Down::FetchErr { error })) => Up::Failed { error },
                    Ok(Some(Down::FetchDenied)) => Up::Failed {
                        error: "broker denied the fetch".into(),
                    },
                    _ => break,
                };
                if proto::write(&mut w, &up).is_err() {
                    break;
                }
            }
            _ => {}
        }
    }
}
