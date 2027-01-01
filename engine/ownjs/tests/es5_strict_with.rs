//! FL.J1.d.a.a: array elisions, `with` and strict-mode early errors. `es5_strict_with.tsv` is `source <TAB>
//! String(eval(source))` as printed by node; `es5_strict_with_errors.tsv` lists sources node rejects with a SyntaxError.
use ownjs::Vm;
/// line terminators and white space are spelled with placeholders so one case stays one line
fn decode(s: &str) -> String {
    s.replace('⏎', "\n")
        .replace('␍', "\r")
        .replace('␨', "\u{2028}")
        .replace('␉', "\t")
        .replace('␠', "\u{a0}")
}
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(&decode(src)) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn es5_remainder_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("es5_strict_with.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        n += 1;
        let got = run(src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 75, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
#[test]
fn es5_strict_early_errors() {
    let mut bad = vec![];
    for src in include_str!("es5_strict_with_errors.tsv").lines() {
        let got = run(src);
        if !got.starts_with("ERR ") || got.contains("ReferenceError") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
