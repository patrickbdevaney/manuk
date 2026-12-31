//! FL.J1.1: realm-build time, ownjs next to SpiderMonkey, on the same source (host stubs + the preludes,
//! as `bench/own-js/realm.py` assembles them). Arms alternate inside each iteration.
//! `realm_bench <combined.js> [runs] [iterations]`; prints `run<TAB>engine<TAB>p50_ms` then the bands.
//! Each sample is a fresh global plus parse, compile and execute. No DOM bindings on either side.
use manuk_js::ownjs_engine::OwnJsEngine;
use manuk_js::{JsEngine, JsRuntime, SpiderMonkeyEngine};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = std::fs::read_to_string(&a[1]).expect("source");
    let runs: usize = a.get(2).map_or(3, |x| x.parse().unwrap());
    let iters: usize = a.get(3).map_or(20, |x| x.parse().unwrap());
    let own = OwnJsEngine::new();
    let sm = SpiderMonkeyEngine;
    let mut arms: [(&str, Box<dyn JsRuntime>, Vec<f64>); 2] = [
        ("ownjs", own.new_runtime().unwrap(), vec![]),
        ("spidermonkey", sm.new_runtime().unwrap(), vec![]),
    ];
    let sample = |rt: &mut Box<dyn JsRuntime>| {
        let t = Instant::now();
        // a failed build is not a fast build
        let r = rt.eval(&src, "realm.js").expect("realm build failed");
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert!(
            format!("{r:?}").contains("424242"),
            "realm did not finish: {r:?}"
        );
        ms
    };
    for (_, rt, _) in arms.iter_mut() {
        sample(rt); // warm-up: library start is not realm build
    }
    let mut bands: [Vec<f64>; 2] = [vec![], vec![]];
    for run in 1..=runs {
        for i in 0..iters {
            // alternate which arm goes first
            for k in 0..2 {
                let (_, rt, v) = &mut arms[(i + k) % 2];
                let ms = sample(rt);
                v.push(ms);
            }
        }
        for (k, (name, _, v)) in arms.iter_mut().enumerate() {
            v.sort_by(f64::total_cmp);
            let p50 = (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.0;
            println!("{run}\t{name}\t{p50:.3}");
            bands[k].push(p50);
            v.clear();
        }
    }
    for (k, (name, _, _)) in arms.iter().enumerate() {
        let mut b = bands[k].clone();
        b.sort_by(f64::total_cmp);
        println!(
            "band\t{name}\t{:.3} [{:.3}-{:.3}]",
            b[b.len() / 2],
            b[0],
            b[b.len() - 1]
        );
    }
}
