//! W7.H1.a: a page whose window `load` CAPTURE listener re-registers a fresh closure on every firing
//! (web-vitals: `addEventListener('load', () => K(e), true)`, which also sees every script `load` in the
//! capture hop) doubles its listener set per script. duckduckgo.com did this and `manuk render
//! --gui-path` never finished (>90 s). Reduced case: 26 external scripts after the re-registering one.
//! Gate: the render finishes inside 20 s and the page's own content is painted (height > 0 text).
//! Can go red: with the window-listener cap removed this fixture exceeds the 30 s kill.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const N: usize = 26;

fn serve() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut st = st;
            let mut buf = [0u8; 4096];
            let n = st.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (ct, body) = if path.starts_with("/v.js") {
                ("application/javascript", "window.__K=function(e){document.readyState==='complete'?setTimeout(e):addEventListener('load',function(){__K(e)},true)};__K(function(){window.__done=1});".to_string())
            } else if path.starts_with("/a.js") {
                (
                    "application/javascript",
                    "window.__n=(window.__n||0)+1;".to_string(),
                )
            } else {
                let mut h = String::from("<html><body style='margin:0'><div style='height:200px'>hello</div><script src=/v.js></script>");
                for i in 0..N {
                    h.push_str(&format!("<script src=/a.js?{i}></script>"));
                }
                h.push_str("</body></html>");
                ("text/html", h)
            };
            let _ = write!(
                st,
                "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://127.0.0.1:{port}/")
}

#[test]
fn self_reregistering_capture_load_listener_cannot_hang_the_gui_path() {
    let dir = std::env::temp_dir().join(format!("w7h1a-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("out.png");
    let t0 = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_manuk"))
        .arg("render")
        .arg(serve())
        .arg("-o")
        .arg(&png)
        .arg("--gui-path")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn manuk");
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if t0.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let elapsed = t0.elapsed();
    let status =
        status.unwrap_or_else(|| panic!("render still running after 30 s (listener blow-up)"));
    assert!(status.success());
    assert!(elapsed < Duration::from_secs(20), "took {elapsed:?}");
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(
        out.contains("content height 200"),
        "page content missing:\n{out}"
    );
}
