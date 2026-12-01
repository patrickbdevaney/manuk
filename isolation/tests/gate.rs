//! W7.S6 gates. (1) abort one site's renderer, the others keep working; (2) a sandboxed renderer cannot open a file,
//! write a file, make a socket, connect, or exec — while the unsandboxed control CAN, so the assertions can go red;
//! (3) MB per renderer, 3 runs, band.
use manuk_isolation::proto::{Down, Up};
use manuk_isolation::{Broker, Fetcher, Renderer, RendererError};
use std::path::PathBuf;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

struct Fixtures;
impl Fetcher for Fixtures {
    fn fetch(&mut self, url: &str) -> Result<(u16, Vec<u8>), String> {
        let host = url.split('/').nth(2).unwrap_or("");
        Ok((200, format!("<html><head><title>page of {host}</title></head><body><h1>hi</h1><p>{host}</p><a href='/x'>link</a><div id=out></div><script>var o=document.getElementById('out');for(var i=0;i<3000;i++){{var d=document.createElement('div');d.className='row r'+i;d.textContent='row '+i+' of {host}';o.appendChild(d);}}</script></body></html>").into_bytes()))
    }
}

fn loaded(up: Result<Up, RendererError>) -> (String, bool) {
    match up {
        Ok(Up::Loaded {
            title, sandboxed, ..
        }) => (title, sandboxed),
        other => panic!("expected Loaded, got {other:?}"),
    }
}

#[test]
fn aborting_one_sites_renderer_leaves_the_other_tabs_working() {
    let mut b = Broker::new(exe());
    let mut f = Fixtures;
    let sites = [
        "https://a.example/",
        "https://b.example/",
        "https://c.example/",
    ];
    for s in sites {
        let (t, sb) = loaded(b.navigate(s, &mut f));
        assert!(t.starts_with("page of "));
        assert!(sb, "every renderer must report it is sandboxed");
    }
    assert_eq!(b.renderers.len(), 3);
    let pids: Vec<u32> = b.renderers.values().map(|r| r.pid()).collect();
    assert_eq!(
        pids.iter().collect::<std::collections::HashSet<_>>().len(),
        3,
        "one process per site"
    );

    // The b.example renderer faults (SIGABRT, what a SpiderMonkey memory fault looks like to the OS).
    let r = b.renderers.get_mut("b.example").unwrap();
    match r.call(&Down::Abort, &mut f) {
        Err(RendererError::Dead {
            signal: Some(6 | 11),
            ..
        }) => {} // SM's allocator turns abort() into SIGSEGV
        other => panic!("expected the renderer to die of SIGABRT/SIGSEGV, got {other:?}"),
    }
    // The others still answer, in the same processes.
    for s in ["a.example", "c.example"] {
        let r = b.renderers.get_mut(s).unwrap();
        assert_eq!(
            r.call(&Down::Ping, &mut f),
            Ok(Up::Pong),
            "{s} must survive b.example's crash"
        );
    }
    let after: Vec<u32> = ["a.example", "c.example"]
        .iter()
        .map(|s| b.renderers[*s].pid())
        .collect();
    assert_eq!(after, vec![pids[0], pids[2]]);
    // The crashed tab recovers by respawn (new pid), and its site's others were never touched.
    let (t, _) = loaded(b.navigate("https://b.example/again", &mut f));
    assert_eq!(t, "page of b.example");
    assert_ne!(b.renderers["b.example"].pid(), pids[1]);
}

#[test]
fn a_renderer_only_fetches_for_its_own_site() {
    // The broker re-validates the initiator. Drive the check directly through the public rule.
    assert_eq!(
        manuk_isolation::site_of("https://sub.a.example/x").as_deref(),
        Some("a.example")
    );
    assert_ne!(
        manuk_isolation::site_of("https://a.example/"),
        manuk_isolation::site_of("https://b.example/")
    );
}

fn probe(extra: &[&str], file: &str) -> manuk_isolation::proto::ProbeReport {
    let mut r = Renderer::spawn_with(&exe(), "probe.example", extra).unwrap();
    // A listener the renderer could reach if it had any network.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let host = l.local_addr().unwrap().to_string();
    match r
        .call(
            &Down::Probe {
                file: file.into(),
                host,
            },
            &mut Fixtures,
        )
        .unwrap()
    {
        Up::Probed(p) => p,
        o => panic!("{o:?}"),
    }
}

#[test]
fn a_sandboxed_renderer_cannot_open_files_or_sockets_but_the_control_can() {
    let home = std::env::var("HOME").unwrap();
    let secret = PathBuf::from(&home).join(format!(".manuk-iso-secret-{}", std::process::id()));
    std::fs::write(&secret, "secret").unwrap();
    let tmp = std::env::temp_dir().join(format!("manuk-iso-tmp-{}", std::process::id()));
    std::fs::write(&tmp, "secret").unwrap();

    for f in [&secret, &tmp] {
        let f = f.to_str().unwrap();
        // Control: the same renderer with --no-sandbox can do every forbidden thing (so the assertions below are able to fail).
        let c = probe(&["--no-sandbox"], f);
        assert!(c.open_file.is_ok(), "control must read {f}: {c:?}");
        assert!(
            c.write_file.is_ok()
                && c.tcp_socket.is_ok()
                && c.tcp_connect.is_ok()
                && c.udp_socket.is_ok()
                && c.exec.is_ok(),
            "{c:?}"
        );
        let _ = std::fs::remove_file(format!("{f}.renderer-wrote"));

        let s = probe(&[], f);
        assert!(s.open_file.is_err(), "sandboxed renderer opened {f}: {s:?}");
        assert!(s.write_file.is_err(), "{s:?}");
        assert!(
            s.tcp_socket.is_err() && s.udp_socket.is_err() && s.unix_socket.is_err(),
            "{s:?}"
        );
        assert!(s.tcp_connect.is_err(), "{s:?}");
        assert!(s.exec.is_err(), "{s:?}");
        assert!(!std::path::Path::new(&format!("{f}.renderer-wrote")).exists());
        assert!(
            s.broker_socket_still_works,
            "the broker socket is the one thing that must keep working"
        );
    }
    let _ = std::fs::remove_file(secret);
    let _ = std::fs::remove_file(tmp);
}

#[test]
fn each_half_of_the_sandbox_is_load_bearing() {
    let tmp = std::env::temp_dir().join(format!("manuk-iso-half-{}", std::process::id()));
    std::fs::write(&tmp, "x").unwrap();
    let f = tmp.to_str().unwrap();
    // seccomp alone: sockets/exec denied, but the file is still readable -> landlock is what closes files.
    let s = probe(&["--only=seccomp"], f);
    assert!(
        s.open_file.is_ok() && s.tcp_socket.is_err() && s.exec.is_err(),
        "{s:?}"
    );
    // landlock alone: file closed, but socket() still succeeds (connect is stopped by the ABI4 net rule) -> seccomp is what closes socket creation (exec is closed by both).
    let l = probe(&["--only=landlock"], f);
    assert!(
        l.open_file.is_err()
            && l.tcp_socket.is_ok()
            && l.udp_socket.is_ok()
            && l.unix_socket.is_ok(),
        "{l:?}"
    );
    let _ = std::fs::remove_file(tmp);
}

#[test]
fn mb_per_renderer_with_band() {
    // 3 runs x N sites; PSS of each renderer after it loaded a page. Printed as TSV rows (also appended to
    // MANUK_ISO_OUT when set, so the scoreboard row is a copy of a measurement, not a retelling).
    let mut rows = vec![];
    for n in [1usize, 3, 5] {
        let mut per_run = vec![];
        let mut spawn_ms = vec![];
        for _ in 0..3 {
            let mut b = Broker::new(exe());
            let mut f = Fixtures;
            let t0 = std::time::Instant::now();
            for i in 0..n {
                loaded(b.navigate(&format!("https://site{i}.example/"), &mut f));
            }
            spawn_ms.push(t0.elapsed().as_secs_f64() * 1000.0 / n as f64);
            let tot: u64 = b.renderers.values().map(|r| r.pss_kb().unwrap()).sum();
            per_run.push(tot as f64 / 1024.0 / n as f64);
        }
        let (lo, hi) = (
            per_run.iter().cloned().fold(f64::MAX, f64::min),
            per_run.iter().cloned().fold(0.0, f64::max),
        );
        let (tl, th) = (
            spawn_ms.iter().cloned().fold(f64::MAX, f64::min),
            spawn_ms.iter().cloned().fold(0.0, f64::max),
        );
        let row = format!(
            "{n}\t{lo:.1}\t{:.1}\t{hi:.1}\t{tl:.0}\t{th:.0}",
            per_run.iter().sum::<f64>() / 3.0
        );
        println!("ISO_ROW\t{row}");
        rows.push(row);
        assert!(hi < 1000.0);
    }
    if let Ok(p) = std::env::var("MANUK_ISO_OUT") {
        std::fs::write(p, rows.join("\n") + "\n").unwrap();
    }
}
