//! W7.S6.a.c gate: GUI tabs each in their own sandboxed `manuk-renderer`. The renderer ships frames and takes input
//! (click, scroll). Killing / crashing one tab's renderer gives THAT tab a crash page while the other tabs keep
//! painting and responding; reload respawns it. Mutation: `skip_crash_page` (a dead renderer is not turned into a crash
//! page) turns the scenario red.
use manuk_isolation::{Fetcher, IsoTab, NetFetcher, TabState};
use std::io::{Read, Write};
use std::path::PathBuf;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

fn page(path: &str) -> String {
    match path {
        "/p2" => "<html><head><title>second</title></head><body style='background:#fff'><h1>Second page</h1></body></html>".into(),
        p if p.starts_with("/site") => {
            let c = ["#d33", "#3a3", "#33d"][p.as_bytes()[5] as usize % 3];
            format!("<html><head><title>tab {p}</title></head><body style='margin:0;background:{c}'>\
                 <a href=/p2 style='display:block;height:80px;background:#fff'>go second</a>\
                 <div style='height:3000px'></div></body></html>")
        }
        _ => "<html><body>root</body></html>".into(),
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

fn fetcher() -> Box<dyn Fetcher> {
    Box::new(NetFetcher)
}

const W: u32 = 320;
const H: u32 = 240;

fn px(f: &manuk_isolation::Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.w + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

fn scenario(skip_crash_page: bool) -> Result<String, String> {
    let port = serve();
    // Tabs are distinct sites: 127.0.0.1 vs localhost vs [::1]-free alias.
    let urls = [
        format!("http://127.0.0.1:{port}/site0"),
        format!("http://localhost:{port}/site1"),
        format!("http://127.0.0.1:{port}/site2"),
    ];
    let mut tabs: Vec<IsoTab> = urls.iter().map(|_| IsoTab::new(exe(), fetcher())).collect();
    for (t, u) in tabs.iter_mut().zip(&urls) {
        t.load(u, W, H).map_err(|e| format!("load {u}: {e:?}"))?;
    }
    let pids: Vec<u32> = tabs.iter().map(|t| t.pid().unwrap()).collect();
    if pids[0] == pids[1] || pids[1] == pids[2] || pids[0] == pids[2] {
        return Err(format!("tabs share a renderer: {pids:?}"));
    }
    let before: Vec<_> = tabs
        .iter_mut()
        .map(|t| t.frame(W, H).map_err(|e| format!("frame: {e:?}")))
        .collect::<Result<_, _>>()?;
    // Page content is real pixels: the link strip is white, the body below it is the tab colour.
    if px(&before[1], 300, 10) != [255, 255, 255] || px(&before[1], 300, 150) == [255, 255, 255] {
        return Err(format!(
            "frame 1 is not the page: {:?} {:?}",
            px(&before[1], 300, 10),
            px(&before[1], 300, 150)
        ));
    }
    if px(&before[0], 300, 150) == px(&before[1], 300, 150) {
        return Err("tabs 0 and 1 painted the same body colour".into());
    }

    // Crash tab 1's renderer (a fault inside the page code), kill tab 0's from outside.
    tabs[1].skip_crash_page = skip_crash_page;
    tabs[1].crash_renderer();
    let crashed = tabs[1]
        .frame(W, H)
        .map_err(|e| format!("crashed tab has no frame: {e:?}"))?;
    if !matches!(tabs[1].state, TabState::Crashed { .. }) {
        return Err(format!("tab 1 state {:?}", tabs[1].state));
    }
    if crashed == before[1] || crashed.rgba.iter().all(|b| *b == crashed.rgba[0]) {
        return Err("crash page is not a distinct, non-blank frame".into());
    }
    // Other tabs: same frames, still responding to input.
    for i in [0, 2] {
        let f = tabs[i]
            .frame(W, H)
            .map_err(|e| format!("tab {i} frame after crash: {e:?}"))?;
        if f != before[i] {
            return Err(format!("tab {i} frame changed after tab 1 crashed"));
        }
        let y = tabs[i]
            .scroll_by(100.0)
            .map_err(|e| format!("tab {i} scroll: {e:?}"))?;
        if y != 100.0 {
            return Err(format!("tab {i} scrolled to {y}"));
        }
        let f2 = tabs[i].frame(W, H).map_err(|e| format!("{e:?}"))?;
        if f2 == before[i] {
            return Err(format!("tab {i} frame did not change after scroll"));
        }
        tabs[i].scroll_by(-100.0).map_err(|e| format!("{e:?}"))?;
    }
    // Click the link in tab 0: it navigates (this tab only) to /p2.
    tabs[0]
        .click(20.0, 20.0, W, H)
        .map_err(|e| format!("click: {e:?}"))?;
    if tabs[0].title != "second" {
        return Err(format!(
            "click did not navigate tab 0: title {:?}",
            tabs[0].title
        ));
    }
    // External SIGKILL of tab 2: it too becomes a crash page; tab 0 is untouched.
    tabs[2].kill_renderer();
    let c2 = tabs[2]
        .frame(W, H)
        .map_err(|e| format!("killed tab has no frame: {e:?}"))?;
    if !matches!(tabs[2].state, TabState::Crashed { .. }) || c2 == before[2] {
        return Err("tab 2 did not show a crash page".into());
    }
    tabs[0]
        .frame(W, H)
        .map_err(|e| format!("tab 0 dead too: {e:?}"))?;
    // Reload respawns tab 1 with a new renderer and the original picture.
    tabs[1].reload(W, H).map_err(|e| format!("reload: {e:?}"))?;
    let new_pid = tabs[1].pid().ok_or("no pid after reload")?;
    if new_pid == pids[1] || tabs[1].state != TabState::Live {
        return Err("reload did not respawn".into());
    }
    let again = tabs[1].frame(W, H).map_err(|e| format!("{e:?}"))?;
    if again != before[1] {
        return Err("reloaded tab does not paint the original frame".into());
    }
    Ok(format!("pids {pids:?} -> tab1 respawned as {new_pid}"))
}

#[test]
fn crashed_tab_shows_crash_page_others_keep_working_reload_respawns() {
    let r = scenario(false);
    eprintln!("{r:?}");
    r.unwrap();
}

#[test]
fn mutation_skip_crash_page_goes_red() {
    let r = scenario(true);
    assert!(
        r.is_err(),
        "scenario must go red when the crash page is skipped"
    );
    eprintln!("red as required: {}", r.unwrap_err());
}
