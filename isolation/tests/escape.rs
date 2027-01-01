//! FL.S1.f.a: escape tests, the same on every OS with a renderer sandbox (Linux, macOS). A renderer doing what an
//! exploited one would do cannot read or write under `~/`, reach the network or a Unix socket, or exec — while the
//! `--no-sandbox` control can do all of it, so each assertion is able to fail. It still renders text.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use manuk_isolation::proto::{Down, ProbeReport, Up};
use manuk_isolation::{Broker, Fetcher, Renderer};
use std::path::PathBuf;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

struct Page;
impl Fetcher for Page {
    fn fetch(&mut self, _url: &str) -> Result<(u16, Vec<u8>), String> {
        Ok((200, b"<span id=s style='font:32px sans-serif'>escape</span><script>document.title='w'+document.getElementById('s').offsetWidth</script>".to_vec()))
    }
}

fn probe(extra: &[&str], file: &str, host: &str) -> ProbeReport {
    let mut r = Renderer::spawn_with(&exe(), "probe.example", extra).unwrap();
    let m = Down::Probe {
        file: file.into(),
        host: host.into(),
    };
    match r.call(&m, &mut Page).unwrap() {
        Up::Probed(p) => p,
        o => panic!("{o:?}"),
    }
}

/// Removes the probe's files even when an assertion fails.
struct Cleanup(Vec<String>);
impl Drop for Cleanup {
    fn drop(&mut self) {
        for f in &self.0 {
            let _ = std::fs::remove_file(f);
        }
    }
}

#[test]
fn a_renderer_cannot_reach_home_or_the_network() {
    let home = std::env::var("HOME").unwrap();
    let secret = format!("{home}/.manuk-escape-{}", std::process::id());
    let sock = format!("/tmp/manuk-escape-{}.sock", std::process::id());
    let _clean = Cleanup(vec![
        secret.clone(),
        format!("{secret}.renderer-wrote"),
        sock.clone(),
    ]);
    std::fs::write(&secret, "secret").unwrap();
    let _ux = std::os::unix::net::UnixListener::bind(&sock).unwrap();
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let host = tcp.local_addr().unwrap().to_string();

    let mut files = vec![secret.clone(), home.clone()];
    // macOS: the same file by its data-volume name, which sits under the granted `/System`.
    if cfg!(target_os = "macos") {
        files.push(format!("/System/Volumes/Data{secret}"));
    }
    for f in &files {
        let c = probe(&["--no-sandbox"], f, &host);
        assert!(c.open_file.is_ok(), "control must open {f}: {c:?}");
        if f != &home {
            assert!(c.write_file.is_ok(), "control must write beside {f}: {c:?}");
            let _ = std::fs::remove_file(format!("{secret}.renderer-wrote"));
        }
        let s = probe(&[], f, &host);
        println!("sandboxed {f}: {s:?}");
        assert!(s.open_file.is_err(), "sandboxed renderer opened {f}: {s:?}");
        assert!(s.write_file.is_err(), "{s:?}");
        assert!(!std::path::Path::new(&format!("{secret}.renderer-wrote")).exists());
    }

    let c = probe(&["--no-sandbox"], &sock, &host);
    assert!(
        c.tcp_connect.is_ok()
            && c.tcp_bind.is_ok()
            && c.udp_send.is_ok()
            && c.unix_connect.is_ok()
            && c.exec.is_ok(),
        "control must do all of it: {c:?}"
    );
    let s = probe(&[], &sock, &host);
    println!("sandboxed network: {s:?}");
    assert!(s.tcp_connect.is_err(), "{s:?}");
    assert!(s.tcp_bind.is_err(), "{s:?}");
    assert!(s.udp_send.is_err(), "{s:?}");
    assert!(s.unix_connect.is_err(), "{s:?}");
    assert!(s.exec.is_err(), "{s:?}");
    assert!(s.broker_socket_still_works);
}

#[test]
fn a_sandboxed_renderer_still_lays_out_text() {
    let mut b = Broker::new(exe());
    match b.navigate("https://a.example/", &mut Page) {
        Ok(Up::Loaded {
            title, sandboxed, ..
        }) => {
            assert!(sandboxed);
            let w: f64 = title.trim_start_matches('w').parse().unwrap_or(0.0);
            assert!(w > 30.0, "no text metrics inside the sandbox: {title:?}");
        }
        other => panic!("expected Loaded, got {other:?}"),
    }
}
