//! FL.J1.1.c: direct and indirect `eval`. `eval.tsv` is `source <TAB> String(eval(source))` as printed by node;
//! `eval_errors.tsv` lists sources node rejects with a SyntaxError.
use ownjs::Vm;

fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}

#[test]
fn eval_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("eval.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        n += 1;
        let mut got = run(src);
        // an expected error names its type only
        if want.starts_with("ERR ") && got.starts_with(&format!("{}:", want)) {
            got = want.to_string();
        }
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
fn eval_syntax_errors() {
    let mut bad = vec![];
    for src in include_str!("eval_errors.tsv").lines() {
        let got = run(src);
        if !got.contains("SyntaxError") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// each level nests the interpreter on the native stack: it must throw, not abort the process
#[test]
fn runaway_recursion_throws() {
    for src in [
        "var s='eval(s)';var r;try{eval(s)}catch(e){r=e.name}r",
        "var s='(0,eval)(s)';var r;try{(0,eval)(s)}catch(e){r=e.name}r",
        "function f(n){return n?eval('f(n-1)'):'ok'}var r;try{f(1e6)}catch(e){r=e.name}r",
    ] {
        assert_eq!(run(src), "RangeError", "{}", src);
    }
    assert_eq!(
        run("function f(n){return n?eval('f(n-1)'):'ok'}f(40)"),
        "ok"
    );
}
