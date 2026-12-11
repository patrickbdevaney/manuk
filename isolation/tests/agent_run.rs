//! W7.S6.a.b.a gate: the `agent-script` binary picks its backend through `AgentBackend::from_env`. Three fixture
//! tasks run with `MANUK_ISOLATE=1` (sandboxed renderer) and without; the transcripts and the final observation are
//! byte-identical. Mutation: if the seam is not honoured (`MANUK_ISOLATE` unset => in-process) the "isolated" backend
//! assertion goes red — `seam_is_load_bearing` proves the check can fail.
use std::io::{Read, Write};
use std::process::Command;

fn page(path: &str) -> &'static str {
    match path {
        "/p2" => "<html><head><title>second</title></head><body><h1>Second page</h1><a href=/>Back home</a></body></html>",
        _ => "<html><head><title>home</title></head><body><h1>Agent fixture</h1>\
              <label for=n>Name</label><input id=n type=text>\
              <button id=b onclick=\"var h=document.createElement('h2');h.textContent='Added by click';document.body.appendChild(h);document.title='clicked'\">Add</button>\
              <a href=/p2>Next page</a><p style='margin-top:2000px'>far below</p></body></html>",
    }
}

fn serve() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let Ok(n) = s.read(&mut buf) else { return };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = page(&path);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

/// (backend line, rest of stdout)
fn run(task: &str, url: &str, isolate: Option<&str>) -> (String, String) {
    let fx = format!("{}/tests/fixtures/{task}.json", env!("CARGO_MANIFEST_DIR"));
    let mut c = Command::new(env!("CARGO_BIN_EXE_agent-script"));
    c.args([&fx, url]).env_remove("MANUK_ISOLATE");
    if let Some(v) = isolate {
        c.env("MANUK_ISOLATE", v);
    }
    let o = c.output().unwrap();
    assert!(
        o.status.success(),
        "{task}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let out = String::from_utf8(o.stdout).unwrap();
    let (first, rest) = out.split_once('\n').unwrap();
    (first.to_string(), rest.to_string())
}

const TASKS: [(&str, &str); 3] = [
    ("task-click", "clicked"),
    ("task-link", "Second page"),
    ("task-type", "Agent fixture"),
];

#[test]
fn three_fixture_tasks_have_the_same_final_observation_isolated_and_not() {
    let url = format!("http://127.0.0.1:{}/", serve());
    for (t, needle) in TASKS {
        let (b0, plain) = run(t, &url, None);
        let (b1, iso) = run(t, &url, Some("1"));
        assert_eq!(b0, "backend: in-process");
        assert_eq!(b1, "backend: isolated", "{t}: MANUK_ISOLATE=1 not honoured");
        let fin = &plain[plain.find("final: ").unwrap()..];
        assert!(fin.contains(needle), "{t}: vacuous final: {fin}");
        assert_eq!(plain, iso, "{t}: transcript differs isolated vs in-process");
        println!("{t}: {} lines identical; {fin}", plain.lines().count());
    }
}

#[test]
fn seam_is_load_bearing() {
    // The mutant: a binary that ignores the seam reports in-process even when asked to isolate. The check the gate
    // makes (`backend: isolated` under MANUK_ISOLATE=1) must be able to fail — here it does, on MANUK_ISOLATE=0.
    let url = format!("http://127.0.0.1:{}/", serve());
    let (b, _) = run("task-link", &url, Some("0"));
    assert_ne!(b, "backend: isolated");
}
