//! W7.T1.c V8 arm of the JS-SCORECARD test262 row. Same frontmatter / skip / assemble / verdict code as the
//! SpiderMonkey arm (`manuk-wpt test262`), included by path so the two arms cannot drift; only the engine
//! differs: each assembled subtest is written to a temp file and run in a FRESH `d8` process (10 s cap).
//! usage: t262-d8 --d8 PATH --root DIR [--limit N] [--jobs J] [--mutate-verdict]
#![allow(dead_code)]
#[path = "../../../../tests/wpt/src/test262.rs"]
mod test262;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use test262::*;

fn err_msg(stderr: &str, stdout: &str) -> String {
    // d8 prints `file:LINE: TypeError: msg` (or `Uncaught X`). Verdicts want the message to START at the type.
    for blob in [stderr, stdout] {
        for l in blob.lines() {
            if let Some(i) = l.find("Error") {
                let s = l[..i].rfind(|c: char| !c.is_ascii_alphanumeric()).map(|k| k + 1).unwrap_or(0);
                return l[s..].to_string();
            }
        }
    }
    format!("exit without parseable error: {}", stderr.lines().next().unwrap_or(""))
}

fn run_d8(d8: &str, src: &str, id: usize) -> Result<(), String> {
    let p = std::env::temp_dir().join(format!("t262d8-{}-{id}.js", std::process::id()));
    std::fs::write(&p, src).map_err(|e| e.to_string())?;
    let mut c = Command::new(d8).arg(&p).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| e.to_string())?;
    let t0 = std::time::Instant::now();
    let st = loop {
        if let Some(s) = c.try_wait().map_err(|e| e.to_string())? { break s; }
        if t0.elapsed().as_secs() >= 10 { let _ = c.kill(); let _ = c.wait(); let _ = std::fs::remove_file(&p); return Err("Timeout: 10s".into()); }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let (mut o, mut e) = (String::new(), String::new());
    if let Some(mut s) = c.stdout.take() { let _ = s.read_to_string(&mut o); }
    if let Some(mut s) = c.stderr.take() { let _ = s.read_to_string(&mut e); }
    let _ = std::fs::remove_file(&p);
    if st.success() { Ok(()) } else { Err(err_msg(&e, &o)) }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let d8 = get("--d8").expect("--d8");
    let root = std::path::PathBuf::from(get("--root").expect("--root"));
    let limit: usize = get("--limit").and_then(|s| s.parse().ok()).unwrap_or(0);
    let jobs: usize = get("--jobs").and_then(|s| s.parse().ok()).unwrap_or(12);
    // Red arm for the gate: pretend every run succeeded -> negative tests must all FAIL, positives all pass.
    let mutate = a.iter().any(|x| x == "--mutate-verdict");
    let ver = Command::new(&d8).arg("-e").arg("print(version())").output().expect("d8");
    let ver = String::from_utf8_lossy(&ver.stdout).trim().to_string();
    let (files, fixtures, staging) = discover(&root);
    let discovered = files.len();
    let files = stride_sample(files, limit);
    println!("TEST262 — {} (d8 {ver})", root.display());
    println!("  engine: V8 d8 {ver}  ·  files discovered {discovered}  ·  excluded {fixtures} fixtures + {staging} staging");
    let started = std::time::Instant::now();
    let tally = Arc::new(Mutex::new(Tally::default()));
    let next = Arc::new(Mutex::new(0usize));
    let files = Arc::new(files);
    let root = Arc::new(root);
    let d8 = Arc::new(d8);
    let hs: Vec<_> = (0..jobs).map(|_| {
        let (tally, next, files, root, d8) = (tally.clone(), next.clone(), files.clone(), root.clone(), d8.clone());
        std::thread::spawn(move || {
            let mut cache: std::collections::HashMap<String, Option<String>> = Default::default();
            loop {
                let n = { let mut g = next.lock().unwrap(); let n = *g; *g += 1; n };
                if n >= files.len() { break; }
                let path = &files[n];
                let rel = path.strip_prefix(root.join("test")).unwrap_or(path).to_string_lossy().to_string();
                let Ok(bytes) = std::fs::read(path) else { continue };
                let body = String::from_utf8_lossy(&bytes).to_string();
                let fm = parse_frontmatter(&body);
                let ms = modes(&fm);
                tally.lock().unwrap().files += 1;
                if let Some(r) = skip_reason(&fm, &body) { tally.lock().unwrap().skip(r, ms.len()); continue; }
                if is_slow(&rel) { tally.lock().unwrap().skip(SKIP_SLOW, ms.len()); continue; }
                for mode in ms {
                    let hd = root.join("harness");
                    let mut load = |name: &str| cache.entry(name.to_string())
                        .or_insert_with(|| std::fs::read_to_string(hd.join(name)).ok()).clone();
                    let Some(src) = assemble(&fm, &body, mode, &mut load) else {
                        tally.lock().unwrap().skip("harness file missing from the checkout", 1); continue;
                    };
                    let outcome = if mutate { Ok(()) } else { run_d8(&d8, &src, n) };
                    let mut t = tally.lock().unwrap();
                    match verdict(&fm, outcome) {
                        Verdict::Pass => t.passed += 1,
                        Verdict::Fail(w) => t.record_fail(&rel, &w),
                    }
                }
            }
        })
    }).collect();
    for h in hs { h.join().unwrap(); }
    let t = tally.lock().unwrap();
    println!("\n  subtests EXECUTED {}  ·  passed {}  ·  failed {}", t.executed(), t.passed, t.failed);
    println!("  PASS (of executed):  {:.2}%", t.pass_pct_executed());
    println!("  PASS (of defined):   {:.2}%   ← the honest number: every skip counted as NOT passed", t.pass_pct_defined());
    println!("  skipped {} —", t.skipped_total());
    for (r, n) in &t.skipped { println!("      {n:>7}  {r}"); }
    let mut v: Vec<_> = t.fail_by_area.iter().collect(); v.sort_by(|a, b| b.1.cmp(a.1));
    println!("\n  FAILURES by area:");
    for (ar, n) in v.iter().take(15) { println!("      {n:>7}  {ar}"); }
    let mut ty: Vec<_> = t.fail_by_type.iter().collect(); ty.sort_by(|a, b| b.1.cmp(a.1));
    println!("  FAILURES by thrown type:");
    for (k, n) in ty.iter().take(8) { println!("      {n:>7}  {k}"); }
    println!("  samples:");
    for s in t.samples.iter().take(12) { println!("      {s}"); }
    println!("\n  wall {:.0}s", started.elapsed().as_secs_f64());
}
