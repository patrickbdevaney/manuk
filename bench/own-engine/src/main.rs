// W7.T2 own-engine arm (Boa 0.22, interpreter-only, safe-Rust embedding: this crate has no `unsafe`).
// Subcommands mirror bench/js-scorecard rows. Output: "metric<TAB>value" lines.
#![forbid(unsafe_code)]
use boa_engine::{js_string, Context, NativeFunction, Source, JsValue};
use std::time::Instant;

fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for l in s.lines() { if let Some(r) = l.strip_prefix("VmHWM:") {
        return r.trim().trim_end_matches("kB").trim().parse::<f64>().unwrap_or(0.0) / 1024.0; } }
    0.0
}
fn ctx() -> Context {
    let mut c = Context::default();
    let t0 = Instant::now();
    c.register_global_callable(js_string!("__now"), 0,
        NativeFunction::from_copy_closure(move |_, _, _| Ok(JsValue::from(t0.elapsed().as_secs_f64()*1000.0)))).unwrap();
    c.eval(Source::from_bytes("var performance={now:__now};")).unwrap();
    c
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(String::as_str) {
        Some("empty") => { let t=Instant::now(); let mut c=ctx(); c.eval(Source::from_bytes("1")).unwrap();
            println!("empty_ctx_ms\t{:.3}", t.elapsed().as_secs_f64()*1000.0); println!("empty_rss_mb\t{:.2}", rss_mb()); }
        Some("kernel") => {
            let src = std::fs::read_to_string(&a[2]).unwrap();
            let mut c = ctx(); c.eval(Source::from_bytes(&src)).unwrap();
            let r = c.eval(Source::from_bytes("JSON.stringify(runKernel())")).unwrap();
            let s = r.to_string(&mut c).unwrap().to_std_string_escaped();
            let v: serde_like::Map = serde_like::parse(&s);
            for (k, x) in v { println!("kernel_{}\t{}", k, x); }
            println!("kernel_rss_mb\t{:.2}", rss_mb());
        }
        Some("realms") => {
            let mut c = ctx(); c.eval(Source::from_bytes("1")).unwrap();
            let base = rss_mb(); let t = Instant::now();
            for _ in 0..50 {
                let r = c.create_realm().unwrap(); let old = c.enter_realm(r);
                c.eval(Source::from_bytes("var x=[1,2,3].map(function(v){return v*2}); x.length")).unwrap();
                c.enter_realm(old);
            }
            println!("50_realms_ms\t{:.3}", t.elapsed().as_secs_f64()*1000.0);
            println!("50_realms_rss_delta_mb\t{:.2}", rss_mb()-base);
        }
        Some("k") => { // one kernel: k <kernel.js> <expr>  e.g. "fib(27)"
            let src = std::fs::read_to_string(&a[2]).unwrap();
            let mut c = ctx(); c.eval(Source::from_bytes(&src)).unwrap();
            let t = Instant::now(); c.eval(Source::from_bytes(a[3].as_str())).unwrap();
            println!("k_ms\t{:.2}", t.elapsed().as_secs_f64()*1000.0); println!("k_rss_mb\t{:.2}", rss_mb()); }
        Some("t262") => t262(&a[2], &a[3], a[4].parse().unwrap(), a[5].parse().unwrap()),
        _ => eprintln!("usage: empty | kernel <kernel.js> | realms"),
    }
}
// tiny flat-JSON-object parser (no extra deps): {"a":1.2,"b":3}
mod serde_like {
    pub type Map = Vec<(String, String)>;
    pub fn parse(s: &str) -> Map {
        s.trim_matches(|c| c=='{'||c=='}').split(',').filter_map(|kv| {
            let (k, v) = kv.split_once(':')?; Some((k.trim_matches('"').to_string(), v.to_string())) }).collect()
    }
}

// ---- test262 runner: `t262 <test262-root> <filelist> <shard> <nshards>`; prints PASS/FAIL/SKIP <path> ----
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
thread_local!{ static OUT: std::cell::RefCell<String> = std::cell::RefCell::new(String::new()); }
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
        let mut c = Context::default();
        c.runtime_limits_mut().set_loop_iteration_limit(5_000_000);
        c.runtime_limits_mut().set_recursion_limit(400);
        // $262 minimal host
        c.eval(Source::from_bytes("var $262={global:this,gc:function(){},evalScript:function(s){return (0,eval)(s)},agent:{},detachArrayBuffer:function(){throw new Error('unsupported')},createRealm:function(){throw new Error('unsupported')}};")).map_err(|e| e.to_string())?;
        OUT.with(|o| o.borrow_mut().clear());
        c.register_global_callable(js_string!("print"), 1, NativeFunction::from_fn_ptr(|_, args, ctx| {
            let s = args.get(0).map(|v| v.to_string(ctx).map(|x| x.to_std_string_escaped())).transpose()?.unwrap_or_default();
            OUT.with(|o| { o.borrow_mut().push_str(&s); o.borrow_mut().push('\n'); }); Ok(JsValue::undefined()) })).unwrap();
        let full = format!("{}{}\n{}", if strict { "\"use strict\";\n" } else { "" }, pre, src);
        let r = c.eval(Source::from_bytes(&full));
        if is_async { c.run_jobs().ok(); }
        match (&neg, r) {
            (Some(t), Err(e)) => { let es = e.to_string(); if !es.contains(t.as_str()) { return Err(format!("wrong error {} want {}", es, t)); } }
            (Some(t), Ok(_)) => return Err(format!("expected {}", t)),
            (None, Err(e)) => return Err(e.to_string()),
            (None, Ok(_)) => { if is_async { let o = OUT.with(|o| o.borrow().clone()); if !o.contains("Test262:AsyncTestComplete") { return Err(format!("async: {}", o.trim())); } } }
        }
    }
    Ok(())
}
fn t262(root: &str, list: &str, shard: usize, n: usize) {
    let files = std::fs::read_to_string(list).unwrap();
    for (i, p) in files.lines().enumerate() {
        if i % n != shard { continue; }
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
