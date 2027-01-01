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

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod a11y_bridge;
mod agent_run;
mod audio;
mod chrome;
mod find;
mod headless;
mod hub_run;
mod human_view;
mod iso_surface;
mod media;
mod panel;
mod prerender;
mod session;
mod spell;
mod tab;
mod text_probe;
mod ux_probe;
mod vault;
mod visited;

#[cfg(feature = "gui")]
mod gui;

use anyhow::{bail, Result};
use manuk_text::FontContext;

const DEFAULT_WIDTH: u32 = 1024;
/// Cap the headless canvas height so a very long page can't allocate absurd memory.
const MAX_RENDER_HEIGHT: u32 = 20_000;

/// USABLE.1.b.a.a.a.b.a.a: when `main` began, so `MANUK_RENDER_PHASES` attributes the whole process wall.
static PROCESS_T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() -> Result<()> {
    // FL.S1.c.b: `manuk --site <site>` is this binary run as a tab's sandboxed renderer. Before anything else: no
    // thread, file or key store is touched in a process that is about to confine itself.
    iso_surface::serve_if_renderer();
    PROCESS_T0.get_or_init(std::time::Instant::now);
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    // PQC.3: the cookie jar is sealed under a key held in the OS secret store (looked up lazily, on first jar use).
    // The lookup runs on a thread with a 3 s bound and its outcome (incl. failure) is cached: a machine with no
    // key store (or a prompt nobody answers) must not hang the UI; it just gets no cookie persistence.
    manuk_net::seal::set_key_provider(|| {
        static R: std::sync::OnceLock<Result<[u8; 32], String>> = std::sync::OnceLock::new();
        R.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(
                    manuk_store::os_keyring::key("manuk", "state-key").map_err(|e| e.to_string()),
                );
            });
            rx.recv_timeout(std::time::Duration::from_secs(3))
                .unwrap_or_else(|_| Err("OS keyring did not answer in 3 s".into()))
        })
        .clone()
    });
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // W7.H8.e.a: a confined OS decoder (osdec) widens which <source type=codecs=...> the page selects.
    #[cfg(unix)]
    manuk_page::set_os_video_codecs(manuk_media::osdec::available());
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
        Some("input-bench") => ux_probe::cmd_input_bench(&args[1..]),
        Some("warm-bench") => ux_probe::cmd_warm_bench(&args[1..]),
        Some("iso-probe") => iso_surface::cmd_probe(&args[1..]),
        Some("textedit-probe") => text_probe::cmd(&args[1..]),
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
    let profile = args.iter().any(|a| a == "--profile");
    manuk_paint::prof::enable(profile);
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
    if profile {
        // W7.H7.a.a: where one frame's time goes (mean ms per frame; items nest inside groups).
        let n = ms.len() as f64;
        let total: f64 = ms.iter().sum::<f64>() / n;
        println!("profile_total_ms_per_frame={total:.2}");
        let mut rows = manuk_paint::prof::take();
        rows.sort_by(|a, b| b.2.cmp(&a.2));
        for (stage, calls, ns) in rows {
            let per = ns as f64 / 1e6 / n;
            println!(
                "profile {stage:<32} {per:>8.3} ms/frame {:>5.1}% calls/frame={:.1}",
                per * 100.0 / total,
                calls as f64 / n
            );
        }
    }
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
    // USABLE.1.b.a.a.a.b.a.a: `MANUK_RENDER_PHASES=1` prints one `RENDER PHASE name=.. ms=..` line per
    // named stage of this render and a `RENDER PHASES total` line; the stages tile the wall from `main`
    // (the first bucket is runtime + font setup) to the page's teardown. `scripts/render-phases.py`
    // charges the cascade/layout profile lines to the stage they ran in. Off (unset) it prints nothing,
    // so a log without it attributes 0 ms.
    let phases_on = std::env::var("MANUK_RENDER_PHASES").is_ok_and(|v| v != "0");
    let ph_start = *PROCESS_T0.get_or_init(std::time::Instant::now);
    let mut ph_last = ph_start;
    let mut cpu_last = 0.0;
    let mut ph = |name: &str| {
        if phases_on {
            let now = std::time::Instant::now();
            // Process CPU (all threads, user+sys) spent in the stage; wall - cpu is time no thread ran
            // (network waits, timers, idle drains) when the stage is single-threaded.
            let cpu = process_cpu_ms();
            eprintln!(
                "RENDER PHASE name={name} ms={:.1} cpu_ms={:.0}",
                (now - ph_last).as_secs_f64() * 1000.0,
                cpu - cpu_last
            );
            ph_last = now;
            cpu_last = cpu;
        }
    };
    ph("startup_runtime_fonts");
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
            let pre = rt.block_on(manuk_page::prefetch_document(&doc_url))?;
            ph("prefetch_document");
            match pre {
                manuk_page::Loaded::Prefetched(pre) => {
                    let mut p =
                        manuk_page::Page::from_prefetched_blocking_only(*pre, &fonts, width as f32);
                    ph("blocking_scripts_and_first_cascade");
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
                    ph("deferred_scripts");
                    if diag {
                        eprintln!("diag deferred done at {:?}", t0.elapsed());
                    }
                    p.fire_lifecycle("DOMContentLoaded", &fonts, width as f32);
                    ph("dom_content_loaded");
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
                    ph("settle_async");
                    if diag {
                        eprintln!("diag settle done at {:?}", t0.elapsed());
                    }
                    p.fire_lifecycle("load", &fonts, width as f32);
                    ph("load_event");
                    // FL.H1.10.d: `load` handlers start requests of their own (bing.com sends its ~40
                    // deferred scripts by XHR from `onload`), and the window keeps pumping them.
                    rt.block_on(p.settle_async(
                        &fonts,
                        width as f32,
                        std::time::Duration::from_secs(8),
                    ));
                    ph("post_load_settle");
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
                    // Diagnostic: MANUK_RENDER_EVAL=<js> runs after load; `console.warn(..)` prints it.
                    if let Ok(js) = std::env::var("MANUK_RENDER_EVAL") {
                        p.eval_for_test(&js);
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
    ph("post_load_misc");
    let sheets = rt.block_on(page.fetch_and_apply_stylesheets(&fonts, width as f32));
    ph("external_stylesheets");
    if sheets > 0 {
        println!("  styles: {sheets} external stylesheet(s) applied");
    }
    // Fetch + decode + paint images (and size undimensioned ones to natural).
    let imgs = rt.block_on(page.fetch_and_apply_images(&fonts, width as f32));
    ph("images_fetch_decode_apply");
    // Icons: an empty element with a background-colour shaped by `mask-image`. Without the mask
    // the background paints as a solid block.
    rt.block_on(page.fetch_and_apply_masks());
    ph("masks");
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
    ph("background_images");
    // FL.H1.10.b: one frame, so entrance animations are painted where they end.
    page.show_finished_animations(&fonts, width as f32);
    ph("finished_animations");
    // USABLE.1.b.a.a.a.d.b.a.a.a: with MANUK_PAINT_COVER=1 print what hides the page at paint time, read from
    // the cascade (`Page::styles_of`) and the DOM — no JS, so no forced reflow that a slow run would preempt.
    if std::env::var_os("MANUK_PAINT_COVER").is_some() {
        let dom = page.dom();
        let root = dom.root();
        let op = |tag: &str| {
            dom.find_first_in(root, tag)
                .and_then(|n| page.styles_of(n))
                .map(|s| format!("{}", s.opacity))
                .unwrap_or_else(|| "none".into())
        };
        let cover: Vec<String> = dom
            .descendants(root)
            .filter(|&n| dom.tag_name(n) == Some("style"))
            .filter_map(|n| {
                let id = dom.element(n).and_then(|e| e.attr("id")).unwrap_or("");
                id.starts_with("bc_").then(|| id.to_string())
            })
            .collect();
        eprintln!(
            "PAINTCOVER body_opacity={} main_opacity={} bc_styles={:?} display_items={}",
            op("body"),
            op("main"),
            cover,
            page.display_list().items.len()
        );
        // USABLE.1.b.a.a.a.d.b.a.a.a: name the source — the attributes a script could flip, and every
        // inline <style> rule that zeroes opacity on a selector naming body/main/html.
        let attrs = |tag: &str| {
            dom.find_first_in(root, tag)
                .and_then(|n| dom.element(n))
                .map(|e| {
                    format!(
                        "class={:?} style={:?}",
                        e.attr("class").unwrap_or(""),
                        e.attr("style").unwrap_or("")
                    )
                })
                .unwrap_or_else(|| "none".into())
        };
        eprintln!(
            "PAINTCOVER-ATTR html {} | body {} | main {}",
            attrs("html"),
            attrs("body"),
            attrs("main")
        );
        for n in dom
            .descendants(root)
            .filter(|&n| dom.tag_name(n) == Some("style"))
        {
            let id = dom
                .element(n)
                .and_then(|e| e.attr("id"))
                .unwrap_or("")
                .to_string();
            let txt: String = dom
                .text_content(n)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            for rule in txt.split('}') {
                let Some((sel, decl)) = rule.rsplit_once('{') else {
                    continue;
                };
                let sel = sel.rsplit(['{', ';']).next().unwrap_or(sel);
                let low = sel.to_ascii_lowercase();
                let zero = decl.split(';').any(|d| {
                    d.strip_prefix("opacity:")
                        .map(|v| v.trim_end_matches("!important").parse::<f32>() == Ok(0.0))
                        .unwrap_or(false)
                });
                if zero && ["body", "main", "html"].iter().any(|t| low.contains(t)) {
                    eprintln!("PAINTCOVER-RULE style#{id:?} {sel} {{{decl}}}");
                }
            }
        }
    }
    // MANUK_PAINT_COVER=2: re-run the stylesheet pass over the DOM as it is NOW (no fetch: every sheet is
    // cached) and print again. If opacity flips 0 -> 1 the paint-time cascade was stale — the cover was
    // removed from the DOM after the last restyle and nothing restyled before paint.
    if std::env::var("MANUK_PAINT_COVER").as_deref() == Ok("2") {
        rt.block_on(page.fetch_and_apply_stylesheets(&fonts, width as f32));
        let dom = page.dom();
        let op = |tag: &str| {
            dom.find_first_in(dom.root(), tag)
                .and_then(|n| page.styles_of(n))
                .map(|s| format!("{}", s.opacity))
                .unwrap_or_else(|| "none".into())
        };
        eprintln!(
            "PAINTCOVER-RECASCADE body_opacity={} main_opacity={} display_items={}",
            op("body"),
            op("main"),
            page.display_list().items.len()
        );
    }
    if imgs > 0 {
        println!("  images: {imgs} decoded");
    }

    let height: u32 = flag_value(args, &["--height", "-h"])
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| (page.content_height.ceil() as u32).clamp(1, MAX_RENDER_HEIGHT));

    // W7.H8.e.a: `--media-shots 0,1.5` runs the GUI's media drive (`spawn_media_load` ->
    // `MediaSet::load` -> `advance`) headlessly: fetch every <video>/<audio> the page names, decode
    // (the confined OS decoder included), advance the transport to each listed second and paint a
    // frame to `<out>.shot<i>.png`, printing one `media-shot` line per <video> box with a hash and
    // colour census of the box pixels for scripts/w7h8ea-gui-video.py.
    if gui_path {
        if let Some(spec) = flag_value(args, &["--media-shots"]) {
            let times: Vec<f64> = spec
                .split(',')
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            media_shots(&rt, &mut page, &fonts, width, height, out, &times);
        }
    }

    // Time the CPU raster — the §8 frame-time metric's headless stand-in (the GPU
    // present time needs a display, via the `gui` feature).
    let mut frame = manuk_compositor::FrameTimer::new(1);
    frame.begin();
    let canvas = page.paint(&fonts, width, height);
    let frame_ms = frame.end().map(|d| d.as_secs_f64() * 1000.0);
    ph("paint_raster");
    canvas.save_png(out)?;
    ph("png_write");

    println!("Rendered: {}", page.title);
    println!("  url:    {final_url}");
    println!(
        "  size:   {width}x{height}px  (content height {:.0}px)",
        page.content_height
    );
    println!(
        "  visible_words={}",
        page.visible_text().split_whitespace().count()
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
    ph("report");
    // The page (DOM, styles, layout tree, decoded images) is freed here rather than at the closing
    // brace so its teardown is a named bucket too.
    drop(canvas);
    drop(page);
    ph("teardown");
    if phases_on {
        eprintln!(
            "RENDER PHASES total_ms={:.1}",
            ph_start.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

/// User+system CPU of this whole process since exec, in ms (`/proc/self/stat` utime+stime, 10 ms
/// ticks); 0 where procfs is unavailable.
fn process_cpu_ms() -> f64 {
    let Ok(stat) = std::fs::read_to_string("/proc/self/stat") else {
        return 0.0;
    };
    // Fields after the `(comm)`, which may itself contain spaces: state is field 3, utime 14, stime 15.
    let rest = stat.rsplit_once(')').map_or("", |(_, r)| r);
    let f: Vec<&str> = rest.split_whitespace().collect();
    let tick = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (tick(11) + tick(12)) * 10.0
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

/// W7.H8.e.a: the headless stand-in for the window's media drive. See the call site in `cmd_render`.
fn media_shots(
    rt: &tokio::runtime::Runtime,
    page: &mut manuk_page::Page,
    fonts: &FontContext,
    width: u32,
    height: u32,
    out: &str,
    times: &[f64],
) {
    let wanted = page.pending_media_urls();
    println!("media-wanted n={}", wanted.len());
    let mut set = media::MediaSet::new();
    let stall = std::time::Instant::now();
    for (node, url) in &wanted {
        let t = std::time::Instant::now();
        let bytes = rt
            .block_on(manuk_page::fetch_media_bytes(url))
            .unwrap_or_default();
        let fetched = t.elapsed();
        let t = std::time::Instant::now();
        let ok = set.load(*node, &bytes);
        println!(
            "media-load node={} ok={ok} bytes={} fetch_ms={} decode_ms={} url={url}",
            node.0,
            bytes.len(),
            fetched.as_millis(),
            t.elapsed().as_millis()
        );
    }
    println!("media-stall_ms={}", stall.elapsed().as_millis());
    let rects = page.node_rects();
    if std::env::var_os("MANUK_MEDIA_ANCESTORS").is_some() {
        // Diagnostic: the ancestor chain of every wanted <video> with rect, display, width, aspect-ratio.
        for (node, _) in &wanted {
            let mut cur = Some(*node);
            while let Some(n) = cur {
                let el = page.dom().element(n);
                let cls = el.and_then(|e| e.attr("class")).unwrap_or("");
                let tag = page.dom().tag_name(n).unwrap_or("?");
                let r = rects.get(&n);
                let st = page.styles_of(n);
                println!(
                    "media-anc video={} node={} <{tag} class={:?}> rect={:?} display={:?} width={:?} ar={:?}",
                    node.0, n.0, cls.chars().take(60).collect::<String>(),
                    r.map(|r| (r.x, r.y, r.width, r.height)),
                    st.map(|s| s.display), st.map(|s| s.width), st.and_then(|s| s.aspect_ratio)
                );
                cur = page.dom().parent(n);
            }
        }
    }
    let mut prev = 0.0f64;
    for (i, &t) in times.iter().enumerate() {
        set.advance((t - prev).max(0.0), page, None);
        prev = t;
        let c = page.paint(fonts, width, height);
        let png = format!("{out}.shot{i}.png");
        let _ = c.save_png(&png);
        let (cw, rgba) = (c.width() as usize, c.rgba_bytes());
        for (node, _) in wanted.iter().filter(|(n, _)| set.has(*n)) {
            let Some(r) = rects.get(node) else { continue };
            let (x0, y0) = (r.x.max(0.0) as usize, r.y.max(0.0) as usize);
            let (x1, y1) = (
                ((r.x + r.width) as usize).min(cw),
                ((r.y + r.height) as usize).min(c.height() as usize),
            );
            let (mut h, mut colours) = (0xcbf29ce484222325u64, std::collections::HashSet::new());
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = &rgba[(y * cw + x) * 4..(y * cw + x) * 4 + 4];
                    for b in p {
                        h = (h ^ *b as u64).wrapping_mul(0x100000001b3);
                    }
                    colours.insert([p[0] >> 4, p[1] >> 4, p[2] >> 4]);
                }
            }
            println!(
                "media-shot i={i} t={t} node={} rect={:.1},{:.1},{:.1},{:.1} box={},{},{},{} hash={h:016x} colours={}",
                node.0, r.x, r.y, r.width, r.height, x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0), colours.len()
            );
        }
    }
}
