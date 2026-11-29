//! W7.H1: the human-view load path (`manuk render --gui-path`, mirroring gui.rs: prefetch -> blocking
//! scripts -> deferred scripts -> DOMContentLoaded -> load) must fire the lifecycle events, so an app
//! whose root is filled from `DOMContentLoaded` / `load` is not a blank page. Reduced case of the
//! HUMAN-SCORECARD "engine-blank" class (Mastodon: empty `#mastodon` until the boot bundle runs).
//! Red control: the default `render` path (no lifecycle, no deferred pass) paints the same page empty.

use std::io::Write;
use std::process::Command;

const FIXTURE: &str = "<html><body style='margin:0'><div id=app></div><script>\
document.addEventListener('DOMContentLoaded',function(){var d=document.createElement('div');\
d.style.cssText='height:333px;background:#12ab34';document.getElementById('app').appendChild(d);});\
window.addEventListener('load',function(){var d=document.createElement('div');\
d.style.cssText='height:111px;background:#ab1234';document.getElementById('app').appendChild(d);});\
</script></body></html>";

/// Serve FIXTURE over http on loopback (the default render path only differs from the GUI path for
/// http(s); a file:// URL goes through the full async loader on both).
fn serve() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut st = st;
            let mut buf = [0u8; 4096];
            let _ = std::io::Read::read(&mut st, &mut buf);
            let _ = write!(
                st,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                FIXTURE.len(),
                FIXTURE
            );
        }
    });
    format!("http://127.0.0.1:{port}/")
}

fn content_height(extra: &[&str]) -> u32 {
    let dir = std::env::temp_dir().join(format!("w7h1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("out.png");
    let o = Command::new(env!("CARGO_BIN_EXE_manuk"))
        .arg("render")
        .arg(serve())
        .arg("-o")
        .arg(&png)
        .args(extra)
        .output()
        .expect("spawn manuk");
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
fn gui_path_fires_domcontentloaded_and_load() {
    assert_eq!(
        content_height(&["--gui-path"]),
        444,
        "DCL (333) + load (111) handlers must both have run"
    );
}

#[test]
fn default_render_path_is_the_red_control() {
    assert_ne!(
        content_height(&[]),
        444,
        "the gate must be able to go red: the non-lifecycle path paints it empty"
    );
}
