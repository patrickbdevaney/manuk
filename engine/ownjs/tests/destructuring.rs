//! FL.J1.d.f: destructuring in declarations, assignments, parameters, `catch` and for-in/of heads.
//! `destructuring.tsv` is `source <TAB> String(eval(source))` as printed by node (vm.runInNewContext);
//! `destructuring_errors.tsv` is sources node rejects with a SyntaxError.
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    // collect often, so a value held only by a pattern's temporaries or native code would be freed and seen
    vm.heap.threshold = 64;
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn destructuring_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("destructuring.tsv").lines() {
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
fn destructuring_early_errors() {
    let mut bad = vec![];
    let mut n = 0;
    for src in include_str!("destructuring_errors.tsv").lines() {
        n += 1;
        // nothing may run: the error is raised before the first statement
        let got = run(&format!("throw 'ran'; {}", src));
        if !got.starts_with("ERR ") || got.contains("ran") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(n >= 30, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
