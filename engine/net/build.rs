//! W7.H3.a.a.a: split the pinned filter lists into plain-host tables and the rules `adblock` must hold.

#[path = "src/hostsplit.rs"]
#[allow(dead_code)]
mod hostsplit;

use std::io::Write;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/hostsplit.rs");
    if std::env::var_os("CARGO_FEATURE_ADBLOCK").is_none() {
        return;
    }
    let (mut any, mut third, mut generic) = (Vec::new(), Vec::new(), Vec::new());
    let mut rest = String::new();
    let lists: Vec<String> = ["data/easylist.txt", "data/easyprivacy.txt"]
        .iter()
        .map(|p| {
            println!("cargo:rerun-if-changed={p}");
            std::fs::read_to_string(p).expect("pinned filter list")
        })
        .collect();
    // `$badfilter` cancels another rule by text; a table could not honour it, so do not split then.
    let split = !lists.iter().any(|l| l.contains("badfilter"));
    for line in lists.iter().flat_map(|l| l.lines()) {
        match hostsplit::plain_host_rule(line).filter(|_| split) {
            Some((h, false)) => any.push(hostsplit::host_hash(h)),
            Some((h, true)) => third.push(hostsplit::host_hash(h)),
            None if line.is_empty() || line.starts_with('!') || line.starts_with('[') => {}
            None => match hostsplit::simple_generic_rule(line).filter(|_| split) {
                Some(sel) => generic.push(hostsplit::host_hash(sel)),
                None => {
                    rest.push_str(line);
                    rest.push('\n');
                }
            },
        }
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    for (name, mut v) in [
        ("hosts_any.bin", any),
        ("hosts_third.bin", third),
        ("generic_hide.bin", generic),
    ] {
        v.sort_unstable();
        v.dedup();
        let bytes: Vec<u8> = v.iter().flat_map(|h| h.to_le_bytes()).collect();
        std::fs::write(out.join(name), bytes).expect("write host table");
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gz.write_all(rest.as_bytes()).expect("compress");
    std::fs::write(out.join("rules_rest.gz"), gz.finish().expect("compress"))
        .expect("write remaining rules");
}
