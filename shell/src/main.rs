//! manuk — the human-operator GUI browser shell.
//!
//! Two entry points over the same engine pipeline (CLAUDE.md § phase: headful GUI):
//!
//!   manuk render <url> [-o out.png] [--width N] [--height N]
//!       Headless: run net→html→css→layout→paint and write a PNG. No GPU/display
//!       needed — this is the CPU raster tier.
//!
//!   manuk browse <url> [--width N]              (requires the `gui` feature)
//!       Open a winit/wgpu window and present the rendered page; scroll with the
//!       wheel, resize to reflow.
//!
//! `<url>` may be `http(s)://…`, `file://…`, or a local path.

mod a11y_bridge;
mod agent_run;
mod audio;
mod chrome;
mod find;
mod headless;
mod hub_run;
mod human_view;
mod media;
mod panel;
mod prerender;
mod session;
mod tab;
mod vault;
mod visited;

#[cfg(feature = "gui")]
mod gui;

use anyhow::{bail, Result};
use manuk_text::FontContext;

const DEFAULT_WIDTH: u32 = 1024;
/// Cap the headless canvas height so a very long page can't allocate absurd memory.
const MAX_RENDER_HEIGHT: u32 = 20_000;

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // W3.10: opt out of the private-network egress guard (public page -> loopback/LAN/link-local).
    if let Some(i) = args.iter().position(|a| a == "--allow-private-network") {
        args.remove(i);
        manuk_net::egress::set_allow_private_network(true);
    }
    // SEC.DID.9: baseline-only JIT (Ion/wasm-JIT off) for untrusted pages; `--jit-mode=` overrides.
    let override_mode = match args.iter().position(|a| a.starts_with("--jit-mode=")) {
        Some(i) => match args.remove(i).as_str() {
            "--jit-mode=full" => Some(manuk_js::hardening::JitMode::Full),
            "--jit-mode=baseline" => Some(manuk_js::hardening::JitMode::Baseline),
            "--jit-mode=none" => Some(manuk_js::hardening::JitMode::None),
            m => anyhow::bail!("{m}: want --jit-mode=full|baseline|none"),
        },
        None => None,
    };
    let sub = args.first().cloned();
    let mode = manuk_js::hardening::shell_mode(
        matches!(sub.as_deref(), Some("browse") | None),
        positional(args.get(1..).unwrap_or(&[])),
        override_mode,
    );
    manuk_js::hardening::set_mode(mode);
    let result = match args.first().map(String::as_str) {
        Some("jit-status") => cmd_jit_status(),
        Some("render") => cmd_render(&args[1..]),
        Some("browse") => cmd_browse(&args[1..]),
        Some("view-frame") => cmd_view_frame(&args[1..]),
        Some("frame-bench") => cmd_frame_bench(&args[1..]),
        Some("agent-task") => headless::cmd(&args[1..]),
        Some("vault") => vault::cmd(&args[1..]),
        #[cfg(feature = "_sm")]
        Some("eval") => cmd_eval(&args[1..]),
        Some("version") | Some("--version") | Some("-V") => {
            println!("manuk {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("help") | Some("--help") | Some("-h") => {
            print_usage();
            Ok(())
        }
        // No subcommand: launch the browser to the home page (desktop-launcher behavior)
        // when built with the GUI; otherwise show usage.
        None if cfg!(feature = "gui") => cmd_browse(&[]),
        _ => {
            print_usage();
            Ok(())
        }
    };

    // Exit cleanly. SpiderMonkey requires `JS_ShutDown()` before the process exits: leave a live
    // JSContext for its C++ static destructors to find and they segfault inside
    // `__run_exit_handlers`, *after* `main` has returned — so the window closes, the output is
    // perfect, and only the exit code (139) betrays it.
    //
    // This used to be worked around with `libc::_exit()`, which skips every atexit handler and so
    // skips the crash. That trades a visible crash for an invisible one: `_exit` also skips the
    // handlers that flush buffered state, and in a browser that state is the user's profile. The
    // engine is now torn down properly instead, so a normal `return` is safe — and the profile is
    // flushed explicitly first, in the order that matters.
    manuk_net::save_cookies();
    manuk_net::webstorage::save();
    // A backstop only: IndexedDB flushes per TRANSACTION, which is its own durability unit. This
    // catches state from a transaction that never completed before quit.
    manuk_net::idb::save();
    manuk_net::cachestorage::save();
    manuk_js::shutdown();

    result
}

fn print_usage() {
    eprintln!(
        "manuk {} — a browser engine (headful GUI phase)\n\n\
         USAGE:\n  \
         manuk render <url> [-o out.png] [--width N] [--height N]\n  \
         manuk browse <url> [--width N]{}\n  \
         manuk agent-task <url> <task> [--driver taskrun|hub] [--script f.json]\n  \
         manuk vault add <url> <username>   (password on stdin) | manuk vault list\n  \
         manuk version\n\n\
         <url> may be http(s)://, file://, or a local path.",
        env!("CARGO_PKG_VERSION"),
        if cfg!(feature = "gui") {
            ""
        } else {
            "   (unavailable: built without the `gui` feature)"
        }
    );
}

/// Parse a flag with a value, e.g. `--width 800` or `-o page.png`.
fn flag_value<'a>(args: &'a [String], names: &[&str]) -> Option<&'a str> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if names.contains(&a.as_str()) {
            return it.next().map(String::as_str);
        }
    }
    None
}

/// First positional argument (not starting with `-`).
fn positional(args: &[String]) -> Option<&str> {
    args.iter()
        .find(|a| !a.starts_with('-'))
        .map(String::as_str)
}

/// W6.D1.b: capture ONE human-view frame of `<url>` with the configured backend and print what
/// produced it (`source=chrome target=<CDP id>` or `source=engine`), its size, a few probe pixels
/// and the page text. Default = the in-process engine (W7.H0); `--chrome-view` opts into Chrome for comparison.
fn cmd_view_frame(args: &[String]) -> Result<()> {
    let Some(url) = positional(args) else {
        bail!("view-frame: missing <url>");
    };
    let width: u32 = flag_value(args, &["--width", "-w"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_WIDTH);
    let env = std::env::var("MANUK_HUMAN_VIEW").ok();
    let frame = match human_view::HumanView::from_config(args, env.as_deref()) {
        human_view::HumanView::Chrome => {
            let mut v = human_view::ChromeView::launch(width, 720)?;
            v.navigate(url)?;
            v.frame()?
        }
        human_view::HumanView::Engine => {
            let rt = manuk_net::runtime();
            let fonts = FontContext::new();
            let (page, _) =
                rt.block_on(manuk_page::fetch_streaming_page(url, &fonts, width as f32))?;
            let c = page.paint_scrolled(&fonts, width, 720, 0.0);
            human_view::Frame {
                source: human_view::FrameSource::Engine,
                width: c.width(),
                height: c.height(),
                rgba: c.rgba_bytes().to_vec(),
                text: String::new(),
            }
        }
    };
    match &frame.source {
        human_view::FrameSource::Chrome { target_id } => {
            println!("source=chrome target={target_id}")
        }
        human_view::FrameSource::Engine => println!("source=engine"),
    }
    println!("size={}x{}", frame.width, frame.height);
    println!("pixel0={:?}", frame.pixel(1, 1));
    println!("text={}", frame.text.replace('\n', " | "));
    Ok(())
}

/// W7.H0 HUMAN-SCORECARD row: scroll frame time. Loads `<url>` once, then paints `--frames N`
/// (default 60) viewport frames at increasing scroll offsets and prints p50/p95/max in ms plus
/// the load wall (`load_ms`, process-relative cold path: fetch + layout) and resident MB.
fn cmd_frame_bench(args: &[String]) -> Result<()> {
    let Some(url) = positional(args) else {
        bail!("frame-bench: missing <url>");
    };
    let width: u32 = flag_value(args, &["--width", "-w"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_WIDTH);
    let frames: usize = flag_value(args, &["--frames"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    let t0 = std::time::Instant::now();
    let rt = manuk_net::runtime();
    let fonts = FontContext::new();
    let (page, _) = rt.block_on(manuk_page::fetch_streaming_page(url, &fonts, width as f32))?;
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let max_scroll = (page.content_height - 720.0).max(0.0) as f64;
    let mut ms: Vec<f64> = Vec::with_capacity(frames);
    for i in 0..frames.max(1) {
        let y = if frames > 1 {
            max_scroll * i as f64 / (frames - 1) as f64
        } else {
            0.0
        };
        let t = std::time::Instant::now();
        let _ = page.paint_scrolled(&fonts, width, 720, y as f32);
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| ms[((ms.len() as f64 - 1.0) * p).round() as usize];
    println!("load_ms={load_ms:.1}");
    println!("content_height={:.0}", page.content_height);
    // W7.H7: dropped-frame % at the 60 Hz budget (16.7 ms), same definition for every fixture.
    let dropped = ms.iter().filter(|&&x| x > 16.7).count() as f64 * 100.0 / ms.len() as f64;
    println!("dropped_pct={dropped:.1}");
    println!(
        "frames={} p50_ms={:.2} p95_ms={:.2} max_ms={:.2}",
        ms.len(),
        q(0.5),
        q(0.95),
        ms[ms.len() - 1]
    );
    if let Some(rss) = manuk_compositor::mem::process_rss_bytes() {
        println!("rss_mb={:.1}", rss as f64 / 1_048_576.0);
    }
    Ok(())
}

fn cmd_render(args: &[String]) -> Result<()> {
    let Some(url) = positional(args) else {
        bail!("render: missing <url>");
    };
    let out = flag_value(args, &["-o", "--out"]).unwrap_or("manuk.png");
    let width: u32 = flag_value(args, &["--width", "-w"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_WIDTH);

    // ONE runtime for the process (Part 25.1). `App` shares this exact instance rather than
    // building a second multi-threaded scheduler beside it.
    let rt = manuk_net::runtime();
    let fonts = FontContext::new();
    if fonts.face_count() == 0 {
        eprintln!("warning: no system fonts found; text will not render");
    }

    // W7.H1: `--gui-path` renders through the SAME pipeline the GUI human view uses
    // (prefetch_document -> blocking scripts -> deferred/async/module scripts), so a client-rendered
    // page shows what a person sees. The default streaming path never runs deferred scripts.
    let gui_path = args.iter().any(|a| a == "--gui-path");
    // W7.H3: the GUI-path render is the human view, so it blocks like the GUI does.
    if gui_path {
        manuk_net::humanblock::set_enabled(
            std::env::var("MANUK_CONTENT_BLOCK").as_deref() != Ok("0"),
        );
    }
    // W7.H5.2: the human view follows a document's redirect (`<meta refresh>` under 1 s, or a script
    // navigation: `location.replace/assign/href=`), at BOTH points the window takes one: after the
    // blocking scripts and after DOMContentLoaded/load. `render --gui-path` followed neither, so the
    // scorecard scored the stub a person never sees (europa.eu's language picker, whose Drupal
    // behavior `location.replace`s to the browser language on DOMContentLoaded).
    // `MANUK_NO_FOLLOW_NAV=1` restores the old behaviour (the A/B off arm and the gate's red control).
    let follow_nav = std::env::var_os("MANUK_NO_FOLLOW_NAV").is_none();
    let mut doc_url = url.to_string();
    let mut hops = 0u32;
    let (mut page, first_paint) = if gui_path {
        loop {
            match rt.block_on(manuk_page::prefetch_document(&doc_url))? {
                manuk_page::Loaded::Prefetched(pre) => {
                    let mut p =
                        manuk_page::Page::from_prefetched_blocking_only(*pre, &fonts, width as f32);
                    if let Some(next) = render_nav_target(&p, &doc_url, true) {
                        if follow_nav && hops < 5 {
                            hops += 1;
                            println!("  redirect: {next} (hop {hops}, before deferred scripts)");
                            doc_url = next;
                            continue;
                        }
                        println!("  redirect-not-followed: {next}");
                    }
                    let diag = std::env::var_os("MANUK_RENDER_DIAG").is_some();
                    let t0 = std::time::Instant::now();
                    p.run_deferred_scripts(&fonts, width as f32);
                    if diag {
                        eprintln!("diag deferred done at {:?}", t0.elapsed());
                    }
                    p.fire_lifecycle("DOMContentLoaded", &fonts, width as f32);
                    if diag {
                        eprintln!("diag DCL done at {:?}", t0.elapsed());
                    }
                    // A person's window keeps pumping timers and fetches after load; a one-shot render
                    // must give a client-rendered app the same few virtual seconds to mount.
                    rt.block_on(p.settle_async(
                        &fonts,
                        width as f32,
                        std::time::Duration::from_secs(8),
                    ));
                    p.fire_lifecycle("load", &fonts, width as f32);
                    if diag {
                        eprintln!("diag load done at {:?}", t0.elapsed());
                    }
                    if std::env::var_os("MANUK_RENDER_DIAG").is_some() {
                        for e in p.boot_errors() {
                            eprintln!(
                                "boot-error [{}] {}",
                                e.phase,
                                e.message.chars().take(300).collect::<String>()
                            );
                        }
                    }
                    if std::env::var_os("MANUK_RENDER_DIAG").is_some() {
                        let t = p.visible_text();
                        eprintln!(
                            "diag visible_text_len={} head={:?}",
                            t.len(),
                            t.chars().take(160).collect::<String>()
                        );
                    }
                    if let Some(next) = render_nav_target(&p, &doc_url, false) {
                        if follow_nav && hops < 5 {
                            hops += 1;
                            println!("  redirect: {next} (hop {hops}, after load)");
                            doc_url = next;
                            continue;
                        }
                        println!("  redirect-not-followed: {next}");
                    }
                    break (p, None);
                }
                _ => bail!("render --gui-path: {doc_url} is not a document"),
            }
        }
    } else {
        rt.block_on(manuk_page::fetch_streaming_page(url, &fonts, width as f32))?
    };
    if let Some(fp) = &first_paint {
        println!(
            "  first-paint: {:.0}px at the head-complete checkpoint (before full load)",
            fp.content_bottom()
        );
    }
    let final_url = page.final_url.clone();
    // Fetch + apply render-blocking external stylesheets (<link rel=stylesheet>).
    let sheets = rt.block_on(page.fetch_and_apply_stylesheets(&fonts, width as f32));
    if sheets > 0 {
        println!("  styles: {sheets} external stylesheet(s) applied");
    }
    // Fetch + decode + paint images (and size undimensioned ones to natural).
    let imgs = rt.block_on(page.fetch_and_apply_images(&fonts, width as f32));
    // Icons: an empty element with a background-colour shaped by `mask-image`. Without the mask
    // the background paints as a solid block.
    rt.block_on(page.fetch_and_apply_masks());
    // W7.H5: the window's post-paint image task also fetches CSS `url()` backgrounds
    // (`Page::pending_background_urls` -> `apply_images_by_url`); the GUI-path render runs the same
    // two calls so the scorecard measures what a person sees. `MANUK_NO_BG_IMAGES=1` is the red control.
    let imgs = if gui_path && std::env::var_os("MANUK_NO_BG_IMAGES").is_none() {
        let urls = page.pending_background_urls();
        let (found, raws) = rt.block_on(manuk_page::fetch_image_urls_with_raw(urls));
        let mut found = found;
        found.extend(media::decode_raw_images(raws));
        imgs + page.apply_images_by_url(found, &fonts, width as f32)
    } else {
        imgs
    };
    if imgs > 0 {
        println!("  images: {imgs} decoded");
    }

    let height: u32 = flag_value(args, &["--height", "-h"])
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| (page.content_height.ceil() as u32).clamp(1, MAX_RENDER_HEIGHT));

    // Time the CPU raster — the §8 frame-time metric's headless stand-in (the GPU
    // present time needs a display, via the `gui` feature).
    let mut frame = manuk_compositor::FrameTimer::new(1);
    frame.begin();
    let canvas = page.paint(&fonts, width, height);
    let frame_ms = frame.end().map(|d| d.as_secs_f64() * 1000.0);
    canvas.save_png(out)?;

    println!("Rendered: {}", page.title);
    println!("  url:    {final_url}");
    println!(
        "  size:   {width}x{height}px  (content height {:.0}px)",
        page.content_height
    );
    if let Some(ms) = frame_ms {
        println!("  frame:  {ms:.1} ms (CPU raster; GPU present needs a display)");
    }
    if let Some(rss) = manuk_compositor::mem::process_rss_bytes() {
        println!(
            "  rss:    {:.1} MB (process resident)",
            rss as f64 / 1_048_576.0
        );
    }
    println!("  wrote:  {out}");
    Ok(())
}

/// W7.H5.2: the navigation the human view would take now, under the window's own rules
/// (`App::follow_meta_refresh` / `App::follow_script_navigation`): a `<meta refresh>` only under 1 s
/// and only when `with_meta` (the window checks it right after the blocking scripts), a script
/// navigation always; never to the document itself (the spin guard).
fn render_nav_target(p: &manuk_page::Page, cur: &str, with_meta: bool) -> Option<String> {
    let meta = with_meta
        .then(|| p.meta_refresh())
        .flatten()
        .filter(|(secs, u)| *secs < 1.0 && u != cur)
        .map(|(_, u)| u);
    meta.or_else(|| p.take_script_navigation().filter(|u| u != cur))
}

/// `manuk eval <expr>` — evaluate JavaScript via SpiderMonkey and print the result.
/// Present only under the `spidermonkey` feature; also the link anchor for the C2
/// binary-size measurement (it keeps the JS engine from being dead-stripped).
#[cfg(feature = "_sm")]
fn cmd_eval(args: &[String]) -> Result<()> {
    let Some(expr) = positional(args) else {
        bail!("eval: missing <expr>");
    };
    let mut rt = manuk_js::new_runtime();
    match rt.eval(expr, "eval") {
        Ok(v) => {
            println!("{v:?}");
            Ok(())
        }
        Err(e) => bail!("{e}"),
    }
}

/// SEC.DID.9 gate hook: report the tier set a page in this shell process would run under.
#[cfg(feature = "_sm")]
fn cmd_jit_status() -> Result<()> {
    let mut rt =
        manuk_js::spidermonkey::SpiderMonkeyRuntime::new().map_err(|e| anyhow::anyhow!("{e}"))?;
    println!(
        "jit={} tiers={:?}",
        manuk_js::hardening::mode().name(),
        rt.jit_tiers()
    );
    Ok(())
}

#[cfg(not(feature = "_sm"))]
fn cmd_jit_status() -> Result<()> {
    bail!("jit-status needs the spidermonkey feature")
}

#[cfg(feature = "gui")]
fn cmd_browse(args: &[String]) -> Result<()> {
    let width: u32 = flag_value(args, &["--width", "-w"])
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_WIDTH);
    // `--frames N` renders N GPU frames back-to-back, reports frame time, then exits
    // (the §8 metric #4 headful measurement).
    let frames = flag_value(args, &["--frames"]).and_then(|s| s.parse().ok());
    // No URL → open the home / new-tab page (`about:blank`) with the address bar focused,
    // so launching the app from a desktop icon works. With a URL, resolve it through the
    // same omnibox logic the address bar uses (so `browse rust-lang.org` navigates and
    // `browse "rust lang"` searches).
    let target = match positional(args) {
        Some(url) => chrome::omnibox_intent(url, &chrome::Settings::default())
            .url()
            .to_string(),
        None => "about:blank".to_string(),
    };
    gui::run(target, width, frames)
}

#[cfg(not(feature = "gui"))]
fn cmd_browse(_args: &[String]) -> Result<()> {
    bail!("this binary was built without the `gui` feature; use `manuk render` or rebuild with --features gui")
}
