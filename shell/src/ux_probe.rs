//! W7.H6.4 HUMAN-UX probes, read by `scripts/human-ux.py`:
//!
//! * `manuk input-bench <url> [--presses N] [--runs N]` — key -> next presented frame. Each press
//!   dispatches a `keydown` to the page (JS handler runs, DOM changes) and then rasterizes the
//!   viewport. The latency is dispatch + paint. A press whose painted frame is byte-identical to the
//!   frame before it is a hard error: the page did not reach the screen, so no latency is reported.
//! * `manuk warm-bench <first> <second> [--runs N]` — second-tab open time: fetch + layout of the
//!   second page in a process that already loaded the first one (shared runtime and fonts).
//!
//! The units are stated, not hidden: manuk "presents" by rasterizing one viewport on the CPU; the
//! Chrome arm (`scripts/ux-probe-chrome.mjs`) reads the next `requestAnimationFrame` timestamp.

use anyhow::{bail, Result};
use manuk_page::Page;
use manuk_paint::Canvas;
use manuk_text::FontContext;
use std::time::Instant;

pub const KEY_FIXTURE: &str = "tests/fixtures/human/keyecho.html";
const W: u32 = 1280;
const H: u32 = 720;

/// Cheap, deterministic content hash of a painted frame (FNV-1a over 8-byte words).
pub fn frame_hash(c: &Canvas) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in c.rgba_bytes().chunks(8) {
        let mut v = [0u8; 8];
        v[..w.len()].copy_from_slice(w);
        h ^= u64::from_le_bytes(v);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Press `presses` keys on `target`; after each press `paint` must produce a frame that differs from the
/// one before it. Returns per-press latency in ms (dispatch + paint, timed together).
pub fn key_latencies<F>(
    page: &mut Page,
    target: manuk_dom::NodeId,
    presses: usize,
    fonts: &FontContext,
    mut paint: F,
) -> Result<Vec<f64>>
where
    F: FnMut(&Page, &FontContext) -> Canvas,
{
    let mut prev = frame_hash(&paint(page, fonts));
    let mut out = Vec::with_capacity(presses);
    for i in 0..presses {
        let t = Instant::now();
        page.dispatch_key(target, "keydown", "a", fonts, W as f32);
        let frame = paint(page, fonts);
        out.push(t.elapsed().as_secs_f64() * 1000.0);
        let h = frame_hash(&frame);
        if h == prev {
            bail!("key {i}: the presented frame did not change — the keypress never reached the screen");
        }
        prev = h;
    }
    Ok(out)
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    s[((s.len() as f64 - 1.0) * p).round() as usize]
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn abs_file_url(rel: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(rel);
    format!("file://{}", p.canonicalize().unwrap_or(p).display())
}

/// One page per process: a second `Page` on the same JS thread does not run its handlers (see the
/// follow-up on W7.H6.4), so the orchestrator (`scripts/human-ux.py`) runs this once per run.
pub fn cmd_input_bench(args: &[String]) -> Result<()> {
    let presses: usize = flag(args, "--presses")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let url = args
        .iter()
        .find(|a| !a.starts_with("--") && a.parse::<usize>().is_err())
        .cloned()
        .unwrap_or_else(|| abs_file_url(KEY_FIXTURE));
    let Some(path) = url.strip_prefix("file://") else {
        bail!("input-bench: file:// fixtures only (got {url})")
    };
    let html = std::fs::read_to_string(path)?;
    let fonts = FontContext::new();
    let mut page = Page::load(&html, &url, &fonts, W as f32);
    let root = page.dom().root();
    let Some(&target) = manuk_css::query_selector_all(page.dom(), root, "#i").first() else {
        bail!("fixture has no #i")
    };
    let lat = key_latencies(&mut page, target, presses, &fonts, |p, f| {
        p.paint_scrolled(f, W, H, 0.0)
    })?;
    println!(
        "input_p50_ms={:.2} input_p95_ms={:.2} input_max_ms={:.2} presses={}",
        pct(&lat, 0.5),
        pct(&lat, 0.95),
        pct(&lat, 1.0),
        lat.len()
    );
    Ok(())
}

/// One second-tab open per process: `first` is loaded (the warm process), then `second` is timed.
pub fn cmd_warm_bench(args: &[String]) -> Result<()> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let (first, second) = match pos.as_slice() {
        [a, b] => ((*a).clone(), (*b).clone()),
        _ => (
            abs_file_url("tests/fixtures/scroll/light.html"),
            abs_file_url("tests/fixtures/scroll/heavy.html"),
        ),
    };
    let rt = manuk_net::runtime();
    let fonts = FontContext::new();
    let t0 = Instant::now();
    rt.block_on(manuk_page::fetch_streaming_page(&first, &fonts, W as f32))?;
    let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    rt.block_on(manuk_page::fetch_streaming_page(&second, &fonts, W as f32))?;
    let second_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("first_tab_ms={first_ms:.1} second_tab_ms={second_ms:.1}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Page, manuk_dom::NodeId, FontContext) {
        let fonts = FontContext::new();
        let url = abs_file_url(KEY_FIXTURE);
        let html = std::fs::read_to_string(url.trim_start_matches("file://")).unwrap();
        let page = Page::load(&html, &url, &fonts, W as f32);
        let root = page.dom().root();
        let t = manuk_css::query_selector_all(page.dom(), root, "#i")[0];
        (page, t, fonts)
    }

    /// Green, in its own process: a second `Page` in one process does not run its keydown handler
    /// (follow-up on W7.H6.4), so the real-paint case must be the process's first page. `manuk input-bench`
    /// is one page per process for the same reason.
    #[test]
    fn probe_is_green_on_real_paint() {
        let exe = std::env::current_exe().expect("test binary");
        let st = std::process::Command::new(exe)
            .args([
                "--exact",
                "ux_probe::tests::green_in_fresh_process",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .status()
            .expect("spawn child test");
        assert!(
            st.success(),
            "real paint: every keypress must change the frame (child process failed)"
        );
    }

    #[test]
    #[ignore]
    fn green_in_fresh_process() {
        let (mut page, t, fonts) = fixture();
        let lat = key_latencies(&mut page, t, 8, &fonts, |p, f| {
            p.paint_scrolled(f, W, H, 0.0)
        })
        .expect("real paint: every keypress must change the frame");
        assert_eq!(lat.len(), 8);
        assert!(lat.iter().all(|x| *x > 0.0));
    }

    /// Red: a stub that never paints (the same blank canvas every time) must make the probe fail.
    ///
    /// Runs in a child process like its siblings: the fixture's keydown script needs the process's
    /// ONE JS thread (SpiderMonkey is one-JS-thread-per-process), and under default-parallel libtest
    /// this test's own thread would be a second JS thread next to `media::g_mse_join` — a SIGSEGV
    /// (W7.H6.5.c).
    #[test]
    fn stub_that_never_paints_is_rejected() {
        let exe = std::env::current_exe().expect("test binary");
        let st = std::process::Command::new(exe)
            .args([
                "--exact",
                "ux_probe::tests::stub_in_fresh_process",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .status()
            .expect("spawn child test");
        assert!(
            st.success(),
            "a never-painting stub must be rejected (child process failed)"
        );
    }

    #[test]
    #[ignore]
    fn stub_in_fresh_process() {
        let (mut page, t, fonts) = fixture();
        let blank = || {
            Canvas::new(
                W,
                H,
                manuk_css::Rgba {
                    r: 255,
                    g: 255,
                    b: 255,
                    a: 255,
                },
            )
        };
        let r = key_latencies(&mut page, t, 5, &fonts, |_, _| blank());
        assert!(
            r.is_err(),
            "a never-painting stub must not produce latency numbers"
        );
    }

    /// Two pages in one process: page A loads (and paints), then page B with a keydown handler that
    /// mutates #out. B's painted frame must change after the press (W7.H6.4.a).
    ///
    /// Finding: this is GREEN on one thread. The earlier "second Page does not run its keydown" was
    /// libtest running each `#[test]` on its own thread — SpiderMonkey is one-JS-thread-per-process
    /// (`manuk_js::js_available`), so a Page on any later thread has dead scripts. The GUI shell
    /// builds every tab on one thread, so it is not exposed. Hence the child process.
    #[test]
    fn second_page_in_process_runs_keydown_and_repaints() {
        let exe = std::env::current_exe().expect("test binary");
        let st = std::process::Command::new(exe)
            .args([
                "--exact",
                "ux_probe::tests::two_pages_one_thread",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .status()
            .expect("spawn child test");
        assert!(
            st.success(),
            "second page on the same thread must repaint after keydown"
        );
    }

    #[test]
    #[ignore]
    fn two_pages_one_thread() {
        let fonts = FontContext::new();
        let (mut a, at, _) = fixture();
        key_latencies(&mut a, at, 2, &fonts, |p, f| p.paint_scrolled(f, W, H, 0.0))
            .expect("page a");
        let (mut page, t, fonts) = fixture();
        let r = key_latencies(&mut page, t, 3, &fonts, |p, f| {
            p.paint_scrolled(f, W, H, 0.0)
        });
        assert!(r.is_ok(), "second page: {:?}", r.err());
        // can go red: the same page against a never-painting stub is rejected
        let blank = || {
            Canvas::new(
                W,
                H,
                manuk_css::Rgba {
                    r: 255,
                    g: 255,
                    b: 255,
                    a: 255,
                },
            )
        };
        assert!(key_latencies(&mut page, t, 2, &fonts, |_, _| blank()).is_err());
    }
}
