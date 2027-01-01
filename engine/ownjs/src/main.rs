//! `ownjs [--pre stubs.js] <file.js> [expr]` — run a script, then optionally an expression; prints `RESULT\t<value>\t<ms>` for the last step.
use std::time::Instant;
fn main() {
    let mut a: Vec<String> = std::env::args().collect();
    // `--pre FILE`: run FILE in the same global first (host stubs), so the script's own prologue is untouched
    let mut pre = None;
    if a.len() > 2 && a[1] == "--pre" {
        pre = Some(a[2].clone());
        a.drain(1..3);
    }
    if a.len() < 2 {
        eprintln!("usage: ownjs <file.js> [expr]");
        std::process::exit(2);
    }
    if a[1] == "--realms" {
        // N fresh VMs, each touched once: wall and RSS delta (cold start / MB per realm)
        let n: usize = a.get(2).and_then(|x| x.parse().ok()).unwrap_or(50);
        let rss = || {
            std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("VmRSS"))
                        .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
                })
                .unwrap_or(0.0)
                / 1024.0
        };
        let r0 = rss();
        let t = Instant::now();
        let mut keep = vec![];
        for _ in 0..n {
            let mut vm = ownjs::Vm::new();
            vm.eval("1+1").unwrap();
            keep.push(vm);
        }
        println!(
            "realms_ms\t{:.3}\nrealms_rss_delta_mb\t{:.3}",
            t.elapsed().as_secs_f64() * 1000.0,
            rss() - r0
        );
        return;
    }
    let src = std::fs::read_to_string(&a[1]).unwrap_or_else(|e| {
        eprintln!("{}: {}", a[1], e);
        std::process::exit(2)
    });
    let mut vm = ownjs::Vm::new();
    if let Some(p) = pre {
        let pre_src = std::fs::read_to_string(&p).unwrap_or_else(|e| {
            eprintln!("{}: {}", p, e);
            std::process::exit(2)
        });
        if let Err(e) = vm.eval(&pre_src) {
            println!("ERROR\tin --pre file: {}", e);
            std::process::exit(3);
        }
    }
    // test262's async harness reports through `print`
    vm.define_host_fn("print", |vm, _this, args| {
        let text: Vec<String> = args.iter().map(|a| vm.to_string(*a)).collect();
        println!("{}", text.join(" "));
        Ok(ownjs::value::UNDEF)
    });
    let t = Instant::now();
    let mut r = vm.eval(&src);
    if let (Ok(_), Some(e)) = (&r, a.get(2)) {
        let t2 = Instant::now();
        r = vm.eval(e);
        println!("TIME_MS\t{:.3}", t2.elapsed().as_secs_f64() * 1000.0);
    } else {
        println!("TIME_MS\t{:.3}", t.elapsed().as_secs_f64() * 1000.0);
    }
    match r {
        Ok(v) => println!("RESULT\t{}", vm.display(v)),
        Err(e) => {
            println!("ERROR\t{}", e);
            std::process::exit(1);
        }
    }
    println!("GC_RUNS\t{}", vm.gc_runs);
}
