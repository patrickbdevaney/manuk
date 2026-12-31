//! FL.J1.d.c: spec-shaped intrinsics. `intrinsics.tsv` is `source <TAB> String(eval(source))` as printed by
//! node (vm.runInContext).
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn intrinsics_match_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("intrinsics.tsv").lines() {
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
