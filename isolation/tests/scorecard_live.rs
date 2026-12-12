//! W7.S6.a.d.a: the paired scorecard on SIX LIVE sites (real network, not loopback), in-process vs isolated.
//! Same definitions as scorecard.rs (MB/tab = PSS / 6; warm = second navigation in a process that already holds the
//! site; cold = first navigation, isolated includes renderer spawn), but the pages are fetched from the network.
//!
//! Gated: needs network, so it runs only when MANUK_LIVE_SCORECARD=1 is set (otherwise it prints LIVE_SKIP and passes).
//! Run: `MANUK_LIVE_SCORECARD=1 MANUK_CHROME_PIN=145.0.7632.116 cargo test --release -p manuk-isolation --test scorecard_live -- --nocapture`
//!
//! Per attempt, the attempt is REJECTED (printed as LIVE_REJECTED, not averaged, not counted) if any site fails in either
//! mode, or if the two modes' a11y node counts for a site differ by more than 2% in that same attempt (the page-size check:
//! live pages change between fetches, so both modes must have seen the same page in the same attempt). The test needs 3
//! accepted runs within 6 attempts, else it is red.
//!
//! Mutation (deliberately-broken input): MANUK_LIVE_BREAK_SITE=1 points site 6 at https://unreachable.invalid/ (.invalid never
//! resolves). The run must go red and name that site; it must not average it away.
use manuk_isolation::proto::{Down, Up};
use manuk_isolation::{NetFetcher, Renderer};
use std::path::PathBuf;
use std::time::Instant;

const RUNS: usize = 3;
/// Accepted runs needed; rejected attempts (failed site / page-size mismatch) do not count and are logged.
const MAX_ATTEMPTS: usize = 6;
const SITES: usize = 6;
/// Per-site a11y node count tolerance between the two modes, in the same run (W7.S6.a.d.a notes).
const MAX_NODE_DELTA: f64 = 0.02;
const LIVE_SITES: [&str; SITES] = [
    "https://example.com/",
    "https://en.wikipedia.org/wiki/Main_Page",
    "https://news.ycombinator.com/",
    // Was https://www.gnu.org/: offline from the measuring box (TCP 443 timeout on 2026-12-12, IPv4 and IPv6, while the
    // other sites loaded). Removed from BOTH arms before any run was recorded (SUCCESS.md discipline).
    "https://www.python.org/",
    "https://httpbin.org/html",
    "https://www.rust-lang.org/",
];

#[derive(Clone, Debug)]
struct Site {
    nodes: usize,
    cold_ms: f64,
    warm_ms: f64,
}
type SiteResult = Result<Site, String>;

fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_manuk-renderer"))
}

fn enabled() -> bool {
    std::env::var("MANUK_LIVE_SCORECARD").is_ok()
}

fn site_urls() -> Vec<String> {
    let mut v: Vec<String> = LIVE_SITES.iter().map(|s| s.to_string()).collect();
    if std::env::var("MANUK_LIVE_BREAK_SITE").is_ok() {
        v[SITES - 1] = "https://unreachable.invalid/".to_string();
    }
    v
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn count(n: &manuk_a11y::A11yNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

/// Tab-safe text for the child's line protocol.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '\t' || c == '\n' || c == '\r' {
                ' '
            } else {
                c
            }
        })
        .collect()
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

/// In-process load of one live URL: the same fetch + load path the renderer uses (status >= 400 is a failed site).
fn load_inproc(fonts: &manuk_text::FontContext, url: &str) -> Result<manuk_page::Page, String> {
    let rt = manuk_net::runtime();
    let resp = rt
        .block_on(manuk_net::fetch_document(url))
        .map_err(|e| format!("fetch: {e:#}"))?;
    if resp.status >= 400 {
        return Err(format!("http {}", resp.status));
    }
    let final_url = resp.final_url.to_string();
    Ok(rt.block_on(manuk_page::Page::load_async(
        &resp.decoded_text(),
        &final_url,
        fonts,
        800.0,
    )))
}

fn title_of(p: &manuk_page::Page) -> String {
    p.dom()
        .find_first("title")
        .map(|t| p.dom().text_content(t))
        .unwrap_or_default()
}

/// Child mode, so that EVERY run of EITHER arm starts with an empty HTTP cache (in the isolated arm the cache is the
/// broker's, i.e. this process's). Not a test unless re-exec'd with MANUK_LIVE_CHILD=inproc|iso.
#[test]
fn live_child() {
    match std::env::var("MANUK_LIVE_CHILD").as_deref() {
        Ok("inproc") => inproc_arm(),
        Ok("iso") => isolated_arm(),
        _ => {}
    }
}

/// In-process arm: holds all six live pages in this one process.
fn inproc_arm() {
    let fonts = manuk_text::FontContext::new();
    let urls = site_urls();
    let mut held = vec![];
    let mut cold = vec![];
    let mut info: Vec<Result<(String, usize), String>> = vec![];
    for url in &urls {
        let t = Instant::now();
        let r = load_inproc(&fonts, url);
        cold.push(ms_since(t));
        match r {
            Ok(p) => {
                info.push(Ok((title_of(&p), count(&p.a11y_tree()))));
                held.push(Some(p));
            }
            Err(e) => {
                info.push(Err(e));
                held.push(None);
            }
        }
    }
    // Warm pass: each live site navigated again in the same, already-alive process.
    let mut warm = vec![];
    for (i, url) in urls.iter().enumerate() {
        if held[i].is_none() {
            warm.push(f64::NAN);
            continue;
        }
        let t = Instant::now();
        let r = load_inproc(&fonts, url);
        warm.push(ms_since(t));
        if let Err(e) = r {
            info[i] = Err(format!("warm: {e}"));
        }
    }
    println!("LIVE_CHILD_PSS_KB\t{}", pss_self_kb());
    print_sites(&info, &cold, &warm);
}

fn print_sites(info: &[Result<(String, usize), String>], cold: &[f64], warm: &[f64]) {
    for i in 0..SITES {
        match &info[i] {
            Ok((title, nodes)) => println!(
                "LIVE_CHILD_SITE\t{i}\tok\t{}\t{nodes}\t{:.1}\t{:.1}",
                clean(title),
                cold[i],
                warm[i]
            ),
            Err(e) => println!(
                "LIVE_CHILD_SITE\t{i}\terr\t{}\t0\t{:.1}\t{:.1}",
                clean(e),
                cold[i],
                warm[i]
            ),
        }
    }
}

/// One run of one arm in a fresh child process. Returns the sites, the arm's page PSS and (isolated) the broker's PSS.
fn run_arm(arm: &str) -> (Vec<SiteResult>, u64, u64) {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "live_child", "--nocapture", "--test-threads=1"])
        .env("MANUK_LIVE_CHILD", arm)
        .output()
        .expect("spawn child");
    let text: String = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.find("LIVE_CHILD_").map(|i| format!("{}\n", &l[i..])))
        .collect();
    let pss_kb: u64 = text
        .lines()
        .find_map(|l| l.strip_prefix("LIVE_CHILD_PSS_KB\t"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| {
            panic!(
                "{arm} child produced no PSS line (crashed?); stdout:\n{text}\nstderr:\n{}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
    let mut sites: Vec<SiteResult> = vec![];
    for l in text.lines().filter(|l| l.starts_with("LIVE_CHILD_SITE\t")) {
        let f: Vec<&str> = l.split('\t').collect();
        let cold_ms: f64 = f[5].parse().unwrap();
        let warm_ms: f64 = f[6].parse().unwrap();
        sites.push(if f[2] == "ok" {
            Ok(Site {
                nodes: f[4].parse().unwrap(),
                cold_ms,
                warm_ms,
            })
        } else {
            Err(f[3].to_string())
        });
    }
    assert_eq!(sites.len(), SITES, "child output:\n{text}");
    let broker_kb = text
        .lines()
        .find_map(|l| l.strip_prefix("LIVE_CHILD_BROKER_PSS_KB\t"))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);
    (sites, pss_kb, broker_kb)
}

fn nav(r: &mut Renderer, url: &str) -> Result<(String, usize), String> {
    match r.call(
        &Down::Navigate {
            url: url.to_string(),
        },
        &mut NetFetcher,
    ) {
        Ok(Up::Loaded {
            title,
            a11y_nodes,
            sandboxed,
            ..
        }) => {
            if sandboxed {
                Ok((title, a11y_nodes))
            } else {
                Err("renderer not sandboxed".to_string())
            }
        }
        Ok(Up::Failed { error }) => Err(error),
        Ok(other) => Err(format!("unexpected reply {other:?}")),
        Err(e) => Err(format!("renderer: {e:?}")),
    }
}

/// Isolated arm: one renderer per live site, all alive at once; this process is the broker.
fn isolated_arm() {
    let urls = site_urls();
    let mut renderers: Vec<Option<Renderer>> = vec![];
    let mut loaded: Vec<Result<(String, usize), String>> = vec![];
    let mut cold = vec![];
    for url in &urls {
        let t = Instant::now();
        let (r, res) = match manuk_isolation::site_of(url) {
            None => (None, Err(format!("no site for {url}"))),
            Some(site) => match Renderer::spawn(&exe(), &site) {
                Err(e) => (None, Err(format!("spawn: {e}"))),
                Ok(mut r) => {
                    let res = nav(&mut r, url);
                    (Some(r), res)
                }
            },
        };
        cold.push(ms_since(t));
        renderers.push(r);
        loaded.push(res);
    }
    let mut warm = vec![];
    for (i, url) in urls.iter().enumerate() {
        let Some(r) = renderers[i].as_mut() else {
            warm.push(f64::NAN);
            continue;
        };
        if loaded[i].is_err() {
            warm.push(f64::NAN);
            continue;
        }
        let t = Instant::now();
        let res = nav(r, url);
        warm.push(ms_since(t));
        if let Err(e) = res {
            loaded[i] = Err(format!("warm: {e}"));
        }
    }
    let total_pss: u64 = renderers
        .iter()
        .flatten()
        .map(|r| r.pss_kb().unwrap_or(0))
        .sum();
    println!("LIVE_CHILD_PSS_KB\t{total_pss}");
    println!("LIVE_CHILD_BROKER_PSS_KB\t{}", pss_self_kb());
    let info: Vec<Result<(String, usize), String>> = loaded;
    print_sites(&info, &cold, &warm);
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

#[test]
fn live_scorecard_six_live_sites() {
    if !enabled() {
        println!("LIVE_SKIP: set MANUK_LIVE_SCORECARD=1 (this test needs network)");
        return;
    }
    let chrome =
        std::env::var("MANUK_CHROME_PIN").expect("MANUK_CHROME_PIN must be set (chrome_ver)");
    let urls = site_urls();
    // A rejected attempt (a failed site, or a page-size mismatch) is printed as LIVE_REJECTED and does not count;
    // the next attempt is a fresh set of processes. At most MAX_ATTEMPTS attempts: fewer than RUNS accepted = red.
    let mut accepted = 0;
    let mut attempt = 0;
    while accepted < RUNS && attempt < MAX_ATTEMPTS {
        attempt += 1;
        // In-process arm first, then isolated, each a fresh set of processes.
        let (ip, ip_pss_kb, _) = run_arm("inproc");
        let (iso, iso_pss_kb, broker_kb) = run_arm("iso");

        // The gate: every site must load in both modes, and the two modes must agree on each page's size.
        let mut failures: Vec<String> = vec![];
        let mut worst = 0.0f64;
        for i in 0..SITES {
            let url = &urls[i];
            match (&ip[i], &iso[i]) {
                (Ok(a), Ok(b)) => {
                    if a.nodes == 0 || b.nodes == 0 {
                        failures.push(format!(
                            "site {i} {url}: empty a11y tree (in-process {}, isolated {})",
                            a.nodes, b.nodes
                        ));
                        continue;
                    }
                    let d = (b.nodes as f64 - a.nodes as f64).abs() / a.nodes as f64;
                    if d > MAX_NODE_DELTA {
                        failures.push(format!(
                            "site {i} {url}: a11y {} isolated vs {} in-process ({:.1}% apart, limit 2%): the modes did not see the same page",
                            b.nodes, a.nodes, d * 100.0
                        ));
                    } else {
                        worst = worst.max(d);
                    }
                }
                (Err(e), Ok(_)) => failures.push(format!("site {i} {url}: in-process failed: {e}")),
                (Ok(_), Err(e)) => failures.push(format!("site {i} {url}: isolated failed: {e}")),
                (Err(e1), Err(e2)) => failures.push(format!(
                    "site {i} {url}: in-process failed: {e1}; isolated failed: {e2}"
                )),
            }
        }
        if !failures.is_empty() {
            for f in &failures {
                println!("LIVE_REJECTED\tattempt={attempt}\t{}", clean(f));
            }
            continue;
        }
        accepted += 1;
        let run = accepted;

        let ip_s: Vec<&Site> = ip.iter().map(|r| r.as_ref().unwrap()).collect();
        let iso_s: Vec<&Site> = iso.iter().map(|r| r.as_ref().unwrap()).collect();
        let ip_mb = ip_pss_kb as f64 / 1024.0 / SITES as f64;
        let iso_mb = iso_pss_kb as f64 / 1024.0 / SITES as f64;
        let broker_mb = broker_kb as f64 / 1024.0;
        let ipw = mean(&ip_s.iter().map(|s| s.warm_ms).collect::<Vec<_>>());
        let isw = mean(&iso_s.iter().map(|s| s.warm_ms).collect::<Vec<_>>());
        let ipc = mean(&ip_s.iter().map(|s| s.cold_ms).collect::<Vec<_>>());
        let isc = mean(&iso_s.iter().map(|s| s.cold_ms).collect::<Vec<_>>());
        println!(
            "LIVE_RUN\trun={run}\tmax_node_delta={worst:.4}\tin_process_mb_tab={ip_mb:.1}\tisolated_mb_tab={iso_mb:.1}\tbroker_mb={broker_mb:.1}\tin_process_warm_ms={ipw:.1}\tisolated_warm_ms={isw:.1}\tin_process_cold_ms={ipc:.0}\tisolated_cold_incl_spawn_ms={isc:.0}"
        );
        for i in 0..SITES {
            for (mode, s) in [("in-process", ip_s[i]), ("isolated", iso_s[i])] {
                println!(
                    "LIVE_TSV\t{mode}\t{run}\t{i}\t{}\t{}\t{:.0}\t{:.1}\t{}\t6 live sites (network), 3 runs, release build",
                    urls[i], s.nodes, s.cold_ms, s.warm_ms, chrome
                );
            }
        }
    }
    assert!(
        accepted == RUNS,
        "only {accepted} of {RUNS} runs accepted in {attempt} attempts (limit {MAX_ATTEMPTS}); see the LIVE_REJECTED lines for the failed sites"
    );
}
