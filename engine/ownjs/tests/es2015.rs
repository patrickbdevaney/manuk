//! FL.J1.d.e: `let`/`const`, arrows, template literals, default parameters, shorthand and computed keys.
//! `es2015.tsv` is `source <TAB> String(eval(source))` as printed by node (vm.runInNewContext), with `\\`, `\n`
//! and `\t` escaped; `es2015_errors.tsv` is sources node rejects with a SyntaxError.
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    // collect often, so an environment held only by a register or a closure would be freed and seen
    vm.heap.threshold = 64;
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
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
#[test]
fn es2015_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("es2015.tsv").lines() {
        let (src, want) = line.split_once('\t').unwrap();
        let (src, want) = (unescape(src), unescape(want));
        n += 1;
        let got = run(&src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 125, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
#[test]
fn es2015_early_errors() {
    let mut bad = vec![];
    let mut n = 0;
    for src in include_str!("es2015_errors.tsv").lines() {
        n += 1;
        // nothing may run: the error is raised before the first statement
        let got = run(&format!("throw 'ran'; {}", unescape(src)));
        if !got.starts_with("ERR ") || got.contains("ran") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(n >= 25, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
/// `let`/`const` of one script are visible to the next, as in a page with two scripts
#[test]
fn script_bindings_persist() {
    let mut vm = Vm::new();
    vm.eval("let a = 1; const K = 2; function f() { return a + K }")
        .unwrap();
    for (src, want) in [
        ("a + K", "3"),
        ("a = 10; f()", "12"),
        (
            "var r; try { K = 3 } catch (e) { r = e.name } r",
            "TypeError",
        ),
    ] {
        let v = vm.eval(src).unwrap();
        assert_eq!(vm.to_string(v), want, "{src}");
    }
    assert!(vm
        .eval("throw 1; let late = 1")
        .unwrap_err()
        .contains("Uncaught"));
    assert!(vm.eval("late").unwrap_err().contains("ReferenceError"));
}
