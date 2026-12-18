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
        "/form" => "<html><body style='margin:0'><form method=post action=/echo>\
            <input name=u style='position:absolute;left:0;top:0;width:200px;height:40px'></form>\
            <p style='margin-top:60px'>non-mainstream words</p><div style='height:3000px'></div></body></html>".into(),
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
                let cookie = req
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("Cookie: ")
                            .or_else(|| l.strip_prefix("cookie: "))
                    })
                    .unwrap_or("none")
                    .to_string();
                let set = if path == "/setcookie" {
                    "set-cookie: sid=secret; SameSite=Lax; Path=/\r\n"
                } else {
                    ""
                };
                // A POST echoes its body as the title (the body may arrive in a second packet).
                let body = if req.starts_with("POST") {
                    let mut got = req.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
                    if got.is_empty() {
                        let n = s.read(&mut buf).unwrap_or(0);
                        got = String::from_utf8_lossy(&buf[..n]).to_string();
                    }
                    format!("<html><head><title>posted {got} cookie={cookie}</title></head><body>ok</body></html>")
                } else {
                    page(&path)
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\n{set}content-length: {}\r\nconnection: close\r\n\r\n{body}",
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

/// W7.S6.a.c.a.a: what the GUI's typing, find/selection and form submission need from the renderer.
#[test]
fn typing_text_runs_absolute_scroll_and_form_post() {
    let port = serve();
    let url = format!("http://127.0.0.1:{port}/form");
    let mut t = IsoTab::new(exe(), fetcher());
    t.load(&url, W, H).expect("load");
    t.click_nav(20.0, 20.0).expect("focus the field");
    let blank = t.frame(W, H).expect("frame");
    for k in ["a", "b", "x"] {
        t.key(k, true, false, false).expect("key");
    }
    t.key("Backspace", true, false, false).expect("key");
    t.text("c d").expect("paste");
    assert_ne!(
        blank.rgba,
        t.frame(W, H).expect("frame").rgba,
        "typing shows"
    );

    let (runs, content_height) = t.runs().expect("runs");
    assert!(
        runs.iter().any(|r| r.text.contains("mainstream")),
        "{runs:?}"
    );
    assert!(content_height > 3000.0);

    // Absolute: asking twice lands at the same place (two relative scrolls would add up).
    assert_eq!(t.scroll_to(500.0).unwrap(), 500.0);
    assert_eq!(t.scroll_to(500.0).unwrap(), 500.0);
    assert_eq!(t.frame(W, H).unwrap().scroll_y, 500.0);
    t.scroll_to(0.0).unwrap();

    let out = t.key("Enter", true, false, false).expect("submit");
    let post = out.post.expect("a method=post form submits as a POST");
    assert_eq!(post.body, "u=abc+d");

    t.load_post(post, W, H).expect("same-site POST");
    assert!(t.title.starts_with("posted u=abc+d"), "{}", t.title);
}

/// FL.S1: a cross-site `<form method=post>` from an isolated tab reaches the server and renders the reply, with the
/// SUBMITTING page as the broker-verified initiator: the target's SameSite=Lax cookie is withheld. A same-site POST
/// still carries it. Mutation: `drop_post_initiator` (no initiator) sends the cookie, which is the CSRF hole.
fn cross_site_post(drop_initiator: bool) -> Result<(String, String), String> {
    let port = serve();
    let mut t = IsoTab::new(exe(), fetcher());
    t.drop_post_initiator = drop_initiator;
    // The target site (localhost) holds a session cookie.
    t.load(&format!("http://localhost:{port}/setcookie"), W, H)
        .map_err(|e| format!("{e:?}"))?;
    // Same-site POST from the target's own page: cookie travels.
    let post = |host: &str| manuk_isolation::proto::PostForm {
        url: format!("http://{host}:{port}/echo"),
        content_type: "application/x-www-form-urlencoded".into(),
        body: "u=1".into(),
    };
    t.load_post(post("localhost"), W, H)
        .map_err(|e| format!("{e:?}"))?;
    let same = t.title.clone();
    // The attacker's page (a different site) submits to the target.
    t.load(&format!("http://127.0.0.1:{port}/form"), W, H)
        .map_err(|e| format!("{e:?}"))?;
    t.load_post(post("localhost"), W, H)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(t.state, TabState::Live);
    assert_eq!(t.url, format!("http://localhost:{port}/echo"));
    Ok((same, t.title.clone()))
}

#[test]
fn cross_site_form_post_withholds_samesite_cookie() {
    let (same, cross) = cross_site_post(false).expect("cross-site POST works");
    assert!(
        same.contains("cookie=sid=secret"),
        "same-site POST keeps the cookie: {same}"
    );
    assert!(cross.starts_with("posted u=1"), "reply rendered: {cross}");
    assert!(
        cross.contains("cookie=none"),
        "cross-site POST must not carry SameSite=Lax: {cross}"
    );
}

#[test]
fn mutation_no_initiator_sends_the_cookie() {
    let (_, cross) = cross_site_post(true).expect("posts");
    assert!(cross.contains("cookie=sid=secret"), "red control: {cross}");
}
