//! FL.J1.d.h: generators, async functions, async generators and the microtask order.
//! `generators.tsv` is `source <TAB> String(eval(source))` as printed by node once the microtasks have run, with
//! `\\`, `\n` and `\t` escaped; `generators_errors.tsv` is sources node rejects with a SyntaxError.
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    // collect often, so a value held only by a suspended frame would be freed and seen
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
fn generators_and_async_match_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("generators.tsv").lines() {
        let (src, want) = line.split_once('\t').unwrap();
        let (src, want) = (unescape(src), unescape(want));
        n += 1;
        let got = run(&src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 80, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
#[test]
fn generator_early_errors() {
    let mut bad = vec![];
    let mut n = 0;
    for src in include_str!("generators_errors.tsv").lines() {
        n += 1;
        // nothing may run: the error is raised before the first statement
        let got = run(&format!("throw 'ran'; {}", unescape(src)));
        if !got.starts_with("ERR ") || got.contains("ran") {
            bad.push(format!("{} => {:?}", src, got));
        }
    }
    assert!(n >= 20, "cases missing");
    assert!(
        bad.is_empty(),
        "{} of {}:\n{}",
        bad.len(),
        n,
        bad.join("\n")
    );
}
/// an uncaught rejection is silent, and the queue of one script does not leak into the next
#[test]
fn drivers_across_scripts() {
    let mut vm = Vm::new();
    vm.eval("var log = []; async function f() { await 0; log.push('a') } f(); var it = (function*(){ yield 1; yield 2 })(); it.next()").unwrap();
    let r = vm
        .eval("log.push(it.next().value); (async () => { throw 1 })(); log")
        .unwrap();
    assert_eq!(vm.to_string(r), "a,2");
}
/// `yield` inside a deep delegation chain, and a recursion too deep to run, end cleanly
#[test]
fn deep_recursion_is_an_error_not_a_crash() {
    let got = run("var r; function* g(n) { yield* g(n + 1) } try { g(0).next() } catch (e) { r = e.constructor.name } r");
    assert_eq!(got, "RangeError");
    let got = run("var log = []; async function d(n) { return d(n + 1) } d(0).catch(e => log.push(e.constructor.name)); log");
    assert_eq!(got.contains("RangeError"), true, "{}", got);
}
