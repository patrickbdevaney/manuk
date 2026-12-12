//! W7.S6.a.c.a: the GUI shell's side of process-per-tab. With `MANUK_ISOLATE=1` an http(s) tab is an
//! [`IsoTab`] (its own sandboxed `manuk-renderer`): the renderer ships the page frame, the shell blits it under
//! the chrome and sends wheel/click as `TabReq`s. A dead renderer turns only that tab into a crash page;
//! Ctrl+R / the reload button respawns it.
//!
//! `manuk iso-probe <urlA> <urlB> --out DIR` drives exactly these helpers headlessly (two tabs, SIGKILL on
//! tab A's renderer from outside, paint both, reload A; then SIGSTOP A's new renderer — a hung tab — paint both,
//! reload A) and prints the states + writes PNGs, which `scripts/w7s6aca-gate.sh` and `scripts/w7h65-gate.sh` read.

use anyhow::{bail, Result};
use manuk_isolation::{Frame, IsoTab, NetFetcher, TabState};
use manuk_paint::Canvas;

/// Isolation is requested (`MANUK_ISOLATE=1`).
pub fn enabled() -> bool {
    manuk_isolation::isolate_requested()
}

/// Only network documents are isolated; `about:`/`file:` pages stay in-process.
pub fn isolatable(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// The renderer binary: `MANUK_RENDERER`, else `manuk-renderer` beside this executable.
pub fn renderer_exe() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("MANUK_RENDERER") {
        return p.into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("manuk-renderer")))
        .unwrap_or_else(|| "manuk-renderer".into())
}

pub fn new_tab() -> IsoTab {
    let mut t = IsoTab::new(renderer_exe(), Box::new(NetFetcher));
    t.skip_crash_page = std::env::var("MANUK_ISO_SKIP_CRASH_PAGE").is_ok_and(|v| v == "1");
    t
}

/// A `w`×`h` window canvas with `frame` placed `top` px from the top (below the chrome band).
pub fn compose(frame: &Frame, w: u32, h: u32, top: u32) -> Canvas {
    let mut buf = vec![255u8; (w as usize) * (h as usize) * 4];
    let copy_w = (frame.w.min(w) as usize) * 4;
    for row in 0..frame.h {
        let dy = top + row;
        if dy >= h {
            break;
        }
        let s = (row as usize) * (frame.w as usize) * 4;
        let d = (dy as usize) * (w as usize) * 4;
        buf[d..d + copy_w].copy_from_slice(&frame.rgba[s..s + copy_w]);
    }
    Canvas::from_rgba(w, h, buf).expect("w*h*4 bytes")
}

/// The page region of an isolated tab as a window canvas. A renderer that dies mid-frame shows the crash page.
pub fn paint(tab: &mut IsoTab, w: u32, h: u32, top: u32) -> Canvas {
    let ph = h.saturating_sub(top).max(1);
    match tab.frame(w, ph) {
        Ok(f) => compose(&f, w, h, top),
        Err(e) => {
            tracing::warn!("isolated tab frame failed: {e:?}");
            Canvas::new(w, h, manuk_css::Rgba::WHITE)
        }
    }
}

fn arg_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn state_word(t: &IsoTab) -> &'static str {
    match t.state {
        TabState::Live => "live",
        TabState::Crashed { .. } => "crashed",
        TabState::Empty => "empty",
    }
}

/// `manuk iso-probe <urlA> <urlB> --out DIR [--kill-wait-ms N]`
pub fn cmd_probe(args: &[String]) -> Result<()> {
    let urls: Vec<&String> = args
        .iter()
        .filter(|a| a.starts_with("http") || a.starts_with("file"))
        .collect();
    let (Some(ua), Some(ub)) = (urls.first(), urls.get(1)) else {
        bail!("iso-probe: want <urlA> <urlB> --out DIR");
    };
    let out = std::path::PathBuf::from(arg_after(args, "--out").unwrap_or("."));
    std::fs::create_dir_all(&out)?;
    let (w, h, top) = (1024u32, 640u32, 80u32);
    let mut a = new_tab();
    let mut b = new_tab();
    a.load(ua, w, h - top)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    b.load(ub, w, h - top)
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
    let save = |name: &str, c: &Canvas| c.save_png(out.join(name));
    save("a0.png", &paint(&mut a, w, h, top))?;
    save("b0.png", &paint(&mut b, w, h, top))?;
    println!("a_pid={}", a.pid().unwrap_or(0));
    println!("b_pid={}", b.pid().unwrap_or(0));
    println!("a_state0={} b_state0={}", state_word(&a), state_word(&b));
    // What the OOM killer does: SIGKILL tab A's renderer from outside the shell.
    let pid = a
        .pid()
        .ok_or_else(|| anyhow::anyhow!("tab A has no renderer"))?;
    // SAFETY: plain kill(2) on a child pid we spawned.
    unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    std::thread::sleep(std::time::Duration::from_millis(300));
    // Scroll input on the dead tab is what the user does next; it must not take the shell down.
    let _ = a.scroll_by(120.0);
    let ca = paint(&mut a, w, h, top);
    save("a1.png", &ca)?;
    save("b1.png", &paint(&mut b, w, h, top))?;
    println!("a_state1={} b_state1={}", state_word(&a), state_word(&b));
    let _ = b.scroll_by(60.0);
    println!("b_scroll_ok={}", b.scroll_by(0.0).is_ok());
    // Ctrl+R on the crashed tab: respawn.
    a.reload(w, h - top).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    save("a2.png", &paint(&mut a, w, h, top))?;
    println!(
        "a_state2={} a_pid2={}",
        state_word(&a),
        a.pid().unwrap_or(0)
    );
    // W7.H6.5: a HUNG tab (SIGSTOP: alive, never answers). The shell's next paint of it must come back within the
    // hang deadline with the crash page; tab B keeps painting; reload respawns A.
    let pid = a
        .pid()
        .ok_or_else(|| anyhow::anyhow!("tab A has no renderer after reload"))?;
    // SAFETY: plain kill(2) on a child pid we spawned.
    unsafe { libc::kill(pid as i32, libc::SIGSTOP) };
    let t0 = std::time::Instant::now();
    let _ = a.scroll_by(120.0);
    save("a3.png", &paint(&mut a, w, h, top))?;
    let hang_ms = t0.elapsed().as_millis();
    save("b3.png", &paint(&mut b, w, h, top))?;
    let gone = !std::path::Path::new(&format!("/proc/{pid}")).exists();
    println!(
        "a_state3={} b_state3={} hang_wait_ms={hang_ms} hung_pid_gone={gone}",
        state_word(&a),
        state_word(&b)
    );
    println!("b_scroll_ok3={}", b.scroll_by(60.0).is_ok());
    a.reload(w, h - top).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    save("a4.png", &paint(&mut a, w, h, top))?;
    println!(
        "a_state4={} a_pid4={}",
        state_word(&a),
        a.pid().unwrap_or(0)
    );
    Ok(())
}
