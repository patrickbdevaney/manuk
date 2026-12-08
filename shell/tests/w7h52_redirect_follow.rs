//! W7.H5.2: the human view follows a document's redirect wherever the window does — right after the
//! blocking scripts AND after DOMContentLoaded/load. `manuk render --gui-path` (what HUMAN-SCORECARD
//! scores) followed neither, and the window itself dropped a navigation asked for from
//! DOMContentLoaded. Reduced case of europa.eu: a Drupal behavior (jQuery ready) calls
//! `location.replace(<browser-language page>)`, so Chrome shows the EU homepage and manuk showed the
//! language-picker stub.
//! Red control: `MANUK_NO_FOLLOW_NAV=1` (the old behaviour) paints the stub.

use std::io::Write;
use std::process::Command;

const STUB_DCL: &str = "<html><body style='margin:0'><div style='height:111px;background:#ab1234'></div>\
<script>document.addEventListener('DOMContentLoaded',function(){location.replace('/dest');});</script>\
</body></html>";
const STUB_INLINE: &str =
    "<html><body style='margin:0'><div style='height:222px;background:#ab1234'></div>\
<script>location.href='/dest';</script></body></html>";
const STUB_SELF: &str = "<html><body style='margin:0'><div style='height:333px;background:#ab1234'></div>\
<script>document.addEventListener('DOMContentLoaded',function(){location.replace(location.href);});</script>\
</body></html>";
const DEST: &str = "<html><body style='margin:0'><div style='height:555px;background:#12ab34'></div></body></html>";

fn serve() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut st = st;
            let mut buf = [0u8; 4096];
            let n = std::io::Read::read(&mut st, &mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.split_whitespace().nth(1).unwrap_or("/");
            let body = match path {
                "/dest" => DEST,
                "/inline" => STUB_INLINE,
                "/self" => STUB_SELF,
                _ => STUB_DCL,
            };
            let _ = write!(
                st,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn content_height(path: &str, follow: bool) -> u32 {
    let dir = std::env::temp_dir().join(format!("w7h52-{}-{}", std::process::id(), path.len()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join(format!("out{}.png", follow as u8));
    let mut c = Command::new(env!("CARGO_BIN_EXE_manuk"));
    c.arg("render")
        .arg(format!("{}{}", serve(), path))
        .arg("-o")
        .arg(&png)
        .arg("--gui-path");
    if follow {
        c.env_remove("MANUK_NO_FOLLOW_NAV");
    } else {
        c.env("MANUK_NO_FOLLOW_NAV", "1");
    }
    let o = c.output().expect("spawn manuk");
    assert!(
        o.status.success(),
        "render failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let tail = out
        .split("content height ")
        .nth(1)
        .unwrap_or_else(|| panic!("no content height in:\n{out}"));
    tail.split("px").next().unwrap().trim().parse().unwrap()
}

#[test]
fn domcontentloaded_redirect_is_followed() {
    assert_eq!(
        content_height("/", true),
        555,
        "location.replace from DOMContentLoaded must land on /dest"
    );
}

#[test]
fn blocking_script_redirect_is_followed() {
    assert_eq!(content_height("/inline", true), 555);
}

#[test]
fn self_redirect_is_not_a_spin() {
    assert_eq!(
        content_height("/self", true),
        333,
        "a redirect to the document itself must be refused, not looped"
    );
}

#[test]
fn red_control_old_behaviour_paints_the_stub() {
    assert_eq!(content_height("/", false), 111);
    assert_eq!(content_height("/inline", false), 222);
}
