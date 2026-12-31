//! FL.J1.d.d: Symbol and the iteration protocol. `iteration.tsv` is `source <TAB> String(eval(source))` as printed
//! by node (vm.runInNewContext).
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    // collect often, so a value held only by native code during iteration would be freed and seen
    vm.heap.threshold = 64;
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn iteration_matches_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("iteration.tsv").lines() {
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
