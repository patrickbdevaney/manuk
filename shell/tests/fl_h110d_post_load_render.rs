//! FL.H1.10.d: `manuk render --gui-path` keeps pumping after `load`. bing.com sends its deferred scripts
//! by XHR from `onload`; without a post-load settle they were queued and never sent (8 visible words).

use std::io::{Read, Write};
use std::process::Command;

const PAGE: &str = "<html><body style='margin:0'><div id=app></div><script>\
onload = function () { var x = new XMLHttpRequest(); x.open('GET', '/data'); x.onload = function () {\
var d = document.createElement('div'); d.style.cssText = 'height:' + x.responseText + 'px';\
document.getElementById('app').appendChild(d); }; x.send(); };\
</script></body></html>";

fn serve() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut st = st;
            let mut buf = [0u8; 4096];
            let n = st.read(&mut buf).unwrap_or(0);
            let body = if buf[..n].starts_with(b"GET /data") {
                "1234"
            } else {
                PAGE
            };
            let _ = write!(
                st,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("http://127.0.0.1:{port}/")
}

#[test]
fn a_request_started_from_onload_reaches_the_paint() {
    let png = std::env::temp_dir().join(format!("fl-h110d-{}.png", std::process::id()));
    let o = Command::new(env!("CARGO_BIN_EXE_manuk"))
        .args(["render", &serve(), "--gui-path", "-o"])
        .arg(&png)
        .output()
        .expect("spawn manuk");
    let _ = std::fs::remove_file(&png);
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(
        out.contains("content height 1234px"),
        "the XHR sent from onload never landed:\n{out}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
}
