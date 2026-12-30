//! FL.J1.d.b: strings are UTF-16 code-unit sequences. `utf16.tsv` is `source <TAB> String(eval(source))` as printed by
//! node (vm.runInNewContext); `utf16_errors.tsv` lists sources node rejects with a SyntaxError.
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn utf16_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("utf16.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        n += 1;
        let got = run(src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 90, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
#[test]
fn utf16_early_errors() {
    let mut bad = vec![];
    for src in include_str!("utf16_errors.tsv").lines() {
        let got = run(src);
        if !got.starts_with("ERR ") || got.contains("ReferenceError") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
