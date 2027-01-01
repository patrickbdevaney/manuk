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
    matches_node(include_str!("eval.tsv"), 100);
}

/// FL.J1.1.c.a: a `var` or function declared by sloppy `eval` code in a function joins that function.
/// `eval_vars.tsv` is node's output, except the two `eval(...list)` lines: the spec (and test262
/// `language/expressions/call/eval-spread.js`) makes that a direct call, V8 makes it indirect.
#[test]
fn eval_declarations_join_the_function() {
    matches_node(include_str!("eval_vars.tsv"), 60);
}

fn matches_node(cases: &str, at_least: usize) {
    let mut bad = vec![];
    let mut n = 0;
    for line in cases.lines() {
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
    assert!(n >= at_least, "cases missing");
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
