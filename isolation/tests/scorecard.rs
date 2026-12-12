//! W7.S6.a.d: paired scorecard — MB/tab (PSS) and ms/nav for IN-PROCESS vs ISOLATED (one manuk-renderer per site),
//! on the same six paired sites as seam.rs (six loopback IPs, each its own site, served by one real HTTP server so both
//! modes fetch identical bytes). Run: `cargo test --release -p manuk-isolation --test scorecard -- --nocapture`.
//!
//! Definitions (printed as SC_ROW lines, appended to docs/sprint/w7/ISOLATION.tsv by the node):
//! - MB/tab = total PSS of the processes holding the six tabs / 6.
//!   In-process: ONE process holds all six pages (the test binary, re-exec'd as a child). Isolated: six renderer
//!   processes; the broker is excluded (as in mb_per_renderer_with_band). Each process's own baseline is counted,
//!   so the sharing trade-off is in the number, not hidden.
//! - ms_warm = wall time of a navigation to a tab whose process is already alive and has already loaded that site once
//!   (in-process: Page::load_async in the holding process; isolated: a second Navigate to the same renderer).
//! - ms_cold = first navigation to a site. In-process: load in the holding process (no spawn timed). Isolated: spawn
//!   of that site's renderer + its first Navigate (spawn included, because one renderer per site is the design cost).
//! - Each run is a fresh set of processes. 3 runs. Band = min/mean/max over the 3 per-run values.
//!
//! Gate (goes red): every tab in both modes must run its subresource script (title "scripted N") and the in-process
//! and isolated a11y node counts must agree within 2% for each site. `MANUK_SC_BREAK=1` serves the pages without the
//! script tag (deliberately broken input): the gate must then fail.
use manuk_isolation::proto::{Down, Up};
use manuk_isolation::{NetFetcher, Renderer};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::Instant;

const RUNS: usize = 3;
const SITES: usize = 6;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

fn body_for(path: &str, n: usize) -> (&'static str, String) {
    let brk = std::env::var("MANUK_SC_BREAK").is_ok();
    match path {
        "/app.js" => (
            "application/javascript",
            format!("var o=document.getElementById('out');for(var i=0;i<{n};i++){{var d=document.createElement('p');d.textContent='row '+i;o.appendChild(d);}}document.title='scripted '+o.children.length;"),
        ),
        "/s.css" => ("text/css", "h1{color:red}p{margin:2px}".into()),
        _ => {
            let script = if brk { "" } else { "<script src=/app.js></script>" };
            (
                "text/html",
                format!("<html><head><title>start</title><link rel=stylesheet href=/s.css></head><body><h1>site</h1><a href=/x>link</a><button>go</button><div id=out></div>{script}</body></html>"),
            )
        }
    }
}

/// Same server shape as seam.rs: page size depends on the IP's last octet, so six sites have six different DOMs.
fn serve() -> u16 {
    let l = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let Ok(n) = s.read(&mut buf) else { return };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let host = req
                    .lines()
                    .find_map(|l| l.strip_prefix("host: ").or(l.strip_prefix("Host: ")))
                    .unwrap_or("")
                    .to_string();
                let last: usize = host
                    .split(':')
                    .next()
                    .and_then(|h| h.rsplit('.').next())
                    .and_then(|o| o.parse().ok())
                    .unwrap_or(1);
                let (ct, body) = body_for(&path, 40 * last);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

fn urls(port: u16) -> Vec<String> {
    (1..=SITES)
        .map(|i| format!("http://127.0.0.{i}:{port}/"))
        .collect()
}

fn count(n: &manuk_a11y::A11yNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn pss_self_kb() -> u64 {
    std::fs::read_to_string("/proc/self/smaps_rollup")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("Pss:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

/// Child mode: holds all six pages in this one process. Prints one line per site and a total PSS line.
/// Not a test unless re-exec'd with MANUK_SC_CHILD set (then it is the in-process arm).
#[test]
fn inproc_child() {
    let Ok(port) = std::env::var("MANUK_SC_CHILD") else {
        return;
    };
    let port: u16 = port.parse().unwrap();
    let rt = manuk_net::runtime();
    let fonts = manuk_text::FontContext::new();
    let mut pages = vec![];
    let mut cold = vec![];
    for url in urls(port) {
        let t = Instant::now();
        let resp = rt.block_on(manuk_net::fetch_document(&url)).unwrap();
        let p = rt.block_on(manuk_page::Page::load_async(
            &resp.decoded_text(),
            resp.final_url.as_str(),
            &fonts,
            800.0,
        ));
        cold.push(t.elapsed().as_secs_f64() * 1000.0);
        pages.push((url, p));
    }
    // Warm pass: each tab navigated again in the same, already-alive process.
    let mut warm = vec![];
    for (url, _) in pages.iter() {
        let t = Instant::now();
        let resp = rt.block_on(manuk_net::fetch_document(url)).unwrap();
        let _p = rt.block_on(manuk_page::Page::load_async(
            &resp.decoded_text(),
            resp.final_url.as_str(),
            &fonts,
            800.0,
        ));
        warm.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let mut nodes = vec![];
    let mut titles = vec![];
    for (_, p) in pages.iter() {
        titles.push(
            p.dom()
                .find_first("title")
                .map(|t| p.dom().text_content(t))
                .unwrap_or_default(),
        );
        nodes.push(count(&p.a11y_tree()));
    }
    println!("SC_CHILD_PSS_KB\t{}", pss_self_kb());
    for i in 0..SITES {
        println!(
            "SC_CHILD_SITE\t{i}\t{}\t{}\t{:.1}\t{:.1}",
            titles[i], nodes[i], cold[i], warm[i]
        );
    }
}

struct Arm {
    title: String,
    nodes: usize,
    cold_ms: f64,
    warm_ms: f64,
}

/// One run of the in-process arm: a child process that holds all six tabs.
fn run_inprocess(port: u16) -> (Vec<Arm>, u64) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "inproc_child", "--nocapture", "--test-threads=1"])
        .env("MANUK_SC_CHILD", port.to_string())
        .output()
        .expect("spawn in-process child");
    // libtest prefixes the first printed line with "test inproc_child ... "; keep only the SC_CHILD_* payload.
    let text: String = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.find("SC_CHILD_").map(|i| format!("{}\n", &l[i..])))
        .collect();
    let pss_kb: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("SC_CHILD_PSS_KB\t"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| {
            panic!(
                "child PSS line missing; stdout:\n{text}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
    let mut arms = vec![];
    for l in text.lines().filter(|l| l.starts_with("SC_CHILD_SITE\t")) {
        let f: Vec<&str> = l.split('\t').collect();
        arms.push(Arm {
            title: f[2].to_string(),
            nodes: f[3].parse().unwrap(),
            cold_ms: f[4].parse().unwrap(),
            warm_ms: f[5].parse().unwrap(),
        });
    }
    assert_eq!(
        arms.len(),
        SITES,
        "child output:\n{text}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (arms, pss_kb)
}

/// One run of the isolated arm: six renderers, one per site, all alive at once (six tabs).
fn run_isolated(port: u16) -> (Vec<Arm>, u64) {
    let mut rs: Vec<Renderer> = vec![];
    let mut arms = vec![];
    let mut cold = vec![];
    let mut infos = vec![];
    for url in urls(port) {
        let site = manuk_isolation::site_of(&url).unwrap();
        let t = Instant::now();
        let mut r = Renderer::spawn(&exe(), &site).unwrap();
        let up = r.call(&Down::Navigate { url: url.clone() }, &mut NetFetcher);
        cold.push(t.elapsed().as_secs_f64() * 1000.0);
        let Ok(Up::Loaded {
            title,
            a11y_nodes,
            sandboxed,
            ..
        }) = up
        else {
            panic!("{url}: {up:?}")
        };
        assert!(sandboxed, "{url}: not sandboxed");
        infos.push((title, a11y_nodes));
        rs.push(r);
    }
    let mut warm = vec![];
    for (i, url) in urls(port).iter().enumerate() {
        let t = Instant::now();
        let up = rs[i].call(&Down::Navigate { url: url.clone() }, &mut NetFetcher);
        warm.push(t.elapsed().as_secs_f64() * 1000.0);
        assert!(matches!(up, Ok(Up::Loaded { .. })), "{url}: {up:?}");
    }
    let total_pss: u64 = rs.iter().map(|r| r.pss_kb().unwrap_or(0)).sum();
    for i in 0..SITES {
        arms.push(Arm {
            title: infos[i].0.clone(),
            nodes: infos[i].1,
            cold_ms: cold[i],
            warm_ms: warm[i],
        });
    }
    (arms, total_pss)
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

#[test]
fn paired_scorecard_in_process_vs_isolated_six_sites() {
    let chrome =
        std::env::var("MANUK_CHROME_PIN").expect("MANUK_CHROME_PIN must be set (chrome_ver)");
    let port = serve();
    let mut rows = vec![];
    for run in 1..=RUNS {
        // In-process arm first, then isolated, each a fresh set of processes.
        let (ip, ip_pss_kb) = run_inprocess(port);
        let (iso, iso_pss_kb) = run_isolated(port);

        // The gate: scripts ran in both modes, and the two modes agree on the page.
        let mut worst = 0.0f64;
        for i in 0..SITES {
            assert!(
                ip[i].title.starts_with("scripted "),
                "in-process site {i} did not run its script: {:?}",
                ip[i].title
            );
            assert!(
                iso[i].title.starts_with("scripted "),
                "isolated site {i} did not run its script: {:?}",
                iso[i].title
            );
            assert_eq!(
                ip[i].title, iso[i].title,
                "site {i} titles differ across modes"
            );
            assert!(
                ip[i].nodes > 40,
                "site {i} baseline too small: {}",
                ip[i].nodes
            );
            let d = (iso[i].nodes as f64 - ip[i].nodes as f64).abs() / ip[i].nodes as f64;
            worst = worst.max(d);
            assert!(
                d <= 0.02,
                "site {i}: a11y {} isolated vs {} in-process",
                iso[i].nodes,
                ip[i].nodes
            );
        }

        let ip_mb_tab = ip_pss_kb as f64 / 1024.0 / SITES as f64;
        let iso_mb_tab = iso_pss_kb as f64 / 1024.0 / SITES as f64;
        let ip_warm = mean(&ip.iter().map(|a| a.warm_ms).collect::<Vec<_>>());
        let ip_cold = mean(&ip.iter().map(|a| a.cold_ms).collect::<Vec<_>>());
        let iso_warm = mean(&iso.iter().map(|a| a.warm_ms).collect::<Vec<_>>());
        let iso_cold = mean(&iso.iter().map(|a| a.cold_ms).collect::<Vec<_>>());
        println!(
            "SC_RUN\trun={run}\tmax_a11y_delta={worst:.4}\tin_process_mb_tab={ip_mb_tab:.1}\tisolated_mb_tab={iso_mb_tab:.1}\tin_process_warm_ms={ip_warm:.1}\tisolated_warm_ms={iso_warm:.1}\tin_process_cold_ms={ip_cold:.0}\tisolated_cold_incl_spawn_ms={iso_cold:.0}"
        );
        rows.push((
            run, ip_mb_tab, iso_mb_tab, ip_warm, iso_warm, ip_cold, iso_cold,
        ));
    }
    // Two TSV rows per run (one per mode), in ISOLATION.tsv's documented shape (see ISOLATION.md).
    for (run, ipm, ism, ipw, isw, ipc, isc) in &rows {
        println!(
            "SC_TSV\tin-process\t{run}\t{ipm:.1}\t{ipw:.1}\t{ipc:.0}\t{chrome}\t6 loopback paired sites (seam.rs shape), 3 runs, release build"
        );
        println!(
            "SC_TSV\tisolated\t{run}\t{ism:.1}\t{isw:.1}\t{isc:.0}\t{chrome}\t6 loopback paired sites (seam.rs shape), 3 runs, release build"
        );
    }
}
