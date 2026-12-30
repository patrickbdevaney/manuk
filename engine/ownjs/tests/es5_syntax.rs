//! FL.J1.d.a: ES5 syntax completeness. `es5_syntax.tsv` is `source <TAB> String(eval(source))` as printed by node
//! (vm.runInNewContext); `es5_syntax_errors.tsv` lists sources node rejects with a SyntaxError.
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
fn es5_syntax_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("es5_syntax.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        n += 1;
        let got = run(src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 100, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
#[test]
fn es5_early_errors() {
    let mut bad = vec![];
    for src in include_str!("es5_syntax_errors.tsv").lines() {
        let got = run(src);
        if !got.starts_with("ERR ") || got.contains("ReferenceError") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
