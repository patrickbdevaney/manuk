//! FL.P1.7.a: cold-code ordering of the manuk-mcp link. `link-order.txt` lists, in first-touch order, the ~8.5k functions
//! one navigate+observe session runs (bench/conc/fl_p1_7a/profile.py); GNU gold places their sections contiguously so the
//! kernel's 64 KB fault-around stops mapping cold neighbours into every agent (-2.3 MB r-x+r-- PSS per agent at N=5,
//! docs/sprint/fl/p1/fl_p1_7_a.md). Linux/glibc only, needs `ld.gold`; anything missing falls back to the default link.
//! `MANUK_NO_LINK_ORDER=1` disables it. Regenerate link-order.txt with bench/conc/fl_p1_7a/profile.py (steps in the note above).
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=link-order.txt");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MANUK_NO_LINK_ORDER");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu")
    {
        return;
    }
    if env::var("MANUK_NO_LINK_ORDER").as_deref() == Ok("1") {
        return;
    }
    let have_gold = env::var_os("PATH")
        .map(|p| env::split_paths(&p).any(|d| d.join("ld.gold").is_file()))
        .unwrap_or(false);
    let Ok(list) = fs::read_to_string("link-order.txt") else {
        return;
    };
    if !have_gold {
        return;
    }
    // A symbol N lives in .text.N (or .text.startup/unlikely/hot.N); a C1/D1 constructor alias lives in the C2/D2 section.
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for n in list.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let mut names = vec![n.to_string()];
        for (a, b) in [("C1E", "C2E"), ("D1E", "D2E"), ("D0E", "D2E")] {
            if n.contains(a) {
                names.push(n.replacen(a, b, 1));
            }
        }
        for m in names {
            for p in [".text.", ".text.startup.", ".text.unlikely.", ".text.hot."] {
                let s = format!("{p}{m}");
                if seen.insert(s.clone()) {
                    out.push_str(&s);
                    out.push('\n');
                }
            }
        }
    }
    let path = PathBuf::from(env::var("OUT_DIR").unwrap()).join("section-order.txt");
    if fs::write(&path, out).is_err() {
        return;
    }
    println!("cargo:rustc-link-arg-bins=-fuse-ld=gold");
    println!(
        "cargo:rustc-link-arg-bins=-Wl,--section-ordering-file={}",
        path.display()
    );
}
