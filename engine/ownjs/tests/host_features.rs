//! FL.J1.1: `new.target`, Proxy, Date, Promise ordering and typed arrays. `host_features.tsv` is
//! `script <TAB> String(r)` as node 20 (TZ=UTC) reads the global `r` after the script and its microtasks.
use ownjs::Vm;
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        out.push(match c {
            '\\' => match it.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(c) => c,
                None => '\\',
            },
            c => c,
        });
    }
    out
}
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    // collect often, so a proxy target, buffer or queued job held by nothing else would be freed and seen
    vm.heap.threshold = 64;
    if let Err(e) = vm.eval(src) {
        return format!("ERR {}", e);
    }
    match vm.eval("String(r)") {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn host_features_match_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("host_features.tsv").lines() {
        let (src, want) = line.split_once('\t').unwrap();
        let (src, want) = (unescape(src), unescape(want));
        n += 1;
        let got = run(&src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 40, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
