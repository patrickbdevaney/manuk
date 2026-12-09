// W7.T2.b own-engine arm B: Nova (nova_vm 1.0.0, default features), measured with the SAME subcommands/corpus/bar as
// bench/own-engine (Boa). Output "metric<TAB>value". This crate has no `unsafe`.
#![forbid(unsafe_code)]
mod engine;
use engine::{drain_jobs, eval, new_agent, JOBS};
use std::time::Instant;

fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for l in s.lines() { if let Some(r) = l.strip_prefix("VmHWM:") {
        return r.trim().trim_end_matches("kB").trim().parse::<f64>().unwrap_or(0.0) / 1024.0; } }
    0.0
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("empty") => { let t = Instant::now(); let mut ag = new_agent(); let r = ag.create_default_realm(); eval(&mut ag, &r, "1").unwrap();
            println!("empty_ctx_ms\t{:.3}", t.elapsed().as_secs_f64()*1000.0); println!("empty_rss_mb\t{:.2}", rss_mb()); }
        Some("realms") => {
            let mut ag = new_agent(); let r0 = ag.create_default_realm(); eval(&mut ag, &r0, "1").unwrap();
            let base = rss_mb(); let t = Instant::now();
            for _ in 0..50 {
                let r = ag.create_default_realm();
                eval(&mut ag, &r, "var x=[1,2,3].map(function(v){return v*2}); x.length").unwrap();
            }
            println!("50_realms_ms\t{:.3}", t.elapsed().as_secs_f64()*1000.0);
            println!("50_realms_rss_delta_mb\t{:.2}", rss_mb()-base);
        }
        Some("k") => { // k <kernel.js> <expr>
            let src = std::fs::read_to_string(&a[2]).unwrap();
            let mut ag = new_agent(); let r = ag.create_default_realm();
            eval(&mut ag, &r, "var performance={now:function(){return 0}};").unwrap();
            eval(&mut ag, &r, &src).unwrap();
            let t = Instant::now(); let res = eval(&mut ag, &r, a[3].as_str());
            println!("k_ms\t{:.2}", t.elapsed().as_secs_f64()*1000.0);
            if let Err(e) = res { println!("k_err\t{}", e); }
            println!("k_rss_mb\t{:.2}", rss_mb()); }
        Some("t262") => t262(&a[2], &a[3], a[4].parse().unwrap(), a[5].parse().unwrap(), a.get(6).map(|x| x.parse().unwrap()).unwrap_or(0)),
        _ => eprintln!("usage: empty | realms | k <kernel.js> <expr> | t262 <root> <list> <shard> <n>"),
    }
}

// ---- test262 runner (same meta parse / strict modes / skip rules / $262 as the Boa harness) ----
fn meta(src: &str) -> (Vec<String>, Vec<String>, Vec<String>, Option<String>) {
    let (mut inc, mut flags, mut feats, mut neg) = (vec![], vec![], vec![], None);
    if let (Some(a), Some(b)) = (src.find("/*---"), src.find("---*/")) {
        let m = &src[a + 5..b];
        let list = |l: &str| l.split_once(':').map(|x| x.1.trim().trim_matches(|c| c=='['||c==']').split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
        let mut in_inc = false; let mut in_neg = false;
        for l in m.lines() {
            let t = l.trim();
            if t.starts_with("includes:") { inc = list(t); in_inc = inc.is_empty(); continue; }
            if t.starts_with("flags:") { flags = list(t); in_inc = false; continue; }
            if t.starts_with("features:") { feats = list(t); in_inc = false; continue; }
            if t.starts_with("negative:") { in_neg = true; in_inc = false; continue; }
            if in_neg && t.starts_with("type:") { neg = Some(t[5..].trim().to_string()); in_neg = false; continue; }
            if in_inc && t.starts_with("- ") { inc.push(t[2..].trim().to_string()); continue; }
            if !l.starts_with(' ') && !t.is_empty() && !t.starts_with('-') { in_inc = false; in_neg = false; }
        }
    }
    (inc, flags, feats, neg)
}
fn run_one(root: String, path: String) -> Result<(), String> {
    let src = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let (inc, flags, _f, neg) = meta(&src);
    let raw = flags.iter().any(|f| f == "raw");
    let is_async = flags.iter().any(|f| f == "async");
    let rd = |n: &str| std::fs::read_to_string(format!("{}/harness/{}", root, n)).unwrap_or_default();
    let mut pre = String::new();
    if !raw { pre += &rd("assert.js"); pre += &rd("sta.js"); if is_async { pre += &rd("doneprintHandle.js"); }
        for i in &inc { pre += &rd(i); } }
    let strict_modes: Vec<bool> = if flags.iter().any(|f| f=="onlyStrict") { vec![true] } else if flags.iter().any(|f| f=="noStrict") || raw { vec![false] } else { vec![false, true] };
    if flags.iter().any(|f| f == "module") { return Err("SKIP module".into()); }
    for strict in strict_modes {
        JOBS.with(|j| j.borrow_mut().clear());
        let mut ag = new_agent(); let realm = ag.create_default_realm();
        // minimal $262 host (no createRealm/agent/detachArrayBuffer) + print captured in JS
        let host = "var __out='';function print(s){__out+=String(s)+'\\n'};var $262={global:this,gc:function(){},evalScript:function(s){return (0,eval)(s)},agent:{},detachArrayBuffer:function(){throw new Error('unsupported')},createRealm:function(){throw new Error('unsupported')}};";
        eval(&mut ag, &realm, host).map_err(|e| format!("host: {}", e))?;
        let full = format!("{}{}\n{}", if strict { "\"use strict\";\n" } else { "" }, pre, src);
        let r = eval(&mut ag, &realm, &full);
        if is_async { drain_jobs(&mut ag, &realm); }
        match (&neg, r) {
            (Some(t), Err(e)) => { if !e.contains(t.as_str()) { return Err(format!("wrong error {} want {}", e, t)); } }
            (Some(t), Ok(_)) => return Err(format!("expected {}", t)),
            (None, Err(e)) => return Err(e),
            (None, Ok(_)) => { if is_async { let o = eval(&mut ag, &realm, "__out").unwrap_or_default(); if !o.contains("Test262:AsyncTestComplete") { return Err(format!("async: {}", o.trim())); } } }
        }
    }
    Ok(())
}
fn t262(root: &str, list: &str, shard: usize, n: usize, skip: usize) {
    let files = std::fs::read_to_string(list).unwrap();
    for (j, (_i, p)) in files.lines().enumerate().filter(|(i, _)| i % n == shard).enumerate() {
        if j < skip { continue; }
        let (root, p2) = (root.to_string(), p.to_string());
        let (tx, rx) = std::sync::mpsc::channel();
        let h = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            let r = std::panic::catch_unwind(|| run_one(root, p2)).unwrap_or_else(|_| Err("panic".into()));
            let _ = tx.send(r);
        }).unwrap();
        match rx.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(Ok(())) => println!("PASS {}", p),
            Ok(Err(e)) if e.starts_with("SKIP") => println!("SKIP {}", p),
            Ok(Err(e)) => println!("FAIL {} :: {}", p, e.lines().next().unwrap_or("").chars().take(120).collect::<String>()),
            Err(_) => { println!("FAIL {} :: timeout", p); continue; }
        }
        let _ = h.join();
    }
}
