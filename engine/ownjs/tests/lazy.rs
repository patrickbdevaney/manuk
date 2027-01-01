//! FL.J1.1.a: a function body is compiled on its first call. `lazy.tsv` is `source <TAB> String(eval(source))` as
//! printed by node 20; the other tests hold the two properties laziness could lose: early errors at load, and
//! no compilation of code that never runs.
use ownjs::Vm;

fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}

#[test]
fn deferred_bodies_match_node() {
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("lazy.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        n += 1;
        let got = run(src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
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

/// node rejects each of these at load although the function is never called
#[test]
fn early_errors_in_uncalled_functions() {
    let bodies = [
        "break;",
        "continue;",
        "x: { continue x; }",
        "for(;;){ break y; }",
        "a: a: ;",
        "a: for(;;){ a: ; }",
        "switch(1){ case 1: continue; }",
        "x: switch(1){ case 1: continue x; }",
        "while(0){ function g(){ break; } }",
        "for(;;){ (function(){ continue; }) }",
        "l: for(;;){ (() => { break l; }) }",
        "({a = 1});",
        "var o = [ {a = 1} ];",
        "1 = 2;",
        "++1;",
        "for (f() in {}) ;",
        "let a; let a;",
        "super();",
        "'use strict'; var eval;",
        "'use strict'; with (a) {}",
    ];
    let mut bad = vec![];
    for b in bodies {
        for src in [
            format!("function f(){{ {b} }} 1"),
            format!("(function(){{ var g = () => {{ {b} }}; }}); 1"),
            format!("class C {{ m(){{ {b} }} }} 1"),
        ] {
            let got = run(&src);
            if !got.starts_with("ERR ") {
                bad.push(format!("{src} => {got}"));
            }
        }
    }
    assert!(bad.is_empty(), "accepted:\n{}", bad.join("\n"));
    // and the jumps these checks must not reject
    for ok in [
        "a: for(;;){ break a; } 1",
        "a: b: for(var i=0;i<1;i++){ continue a; } 1",
        "a: { break a; } 1",
        "switch(1){ case 1: break; } for(;0;){ switch(1){ case 1: continue; } } 1",
        "x: for(;;){ try { break x; } finally {} } 1",
    ] {
        assert_eq!(run(ok), "1", "{ok}");
    }
}

#[test]
fn a_function_never_called_is_never_compiled() {
    let mut vm = Vm::new();
    let (compiled, waiting) = vm.function_counts();
    let src = "function a(){ function inner(){} return 1 } function b(){ return function(){} } a";
    vm.eval(src).unwrap();
    // only the script itself was compiled
    assert_eq!(vm.function_counts(), (compiled + 1, waiting + 2));
    // calling `a` compiles `a` and registers `inner`, which stays uncompiled
    vm.eval("function c(){ function d(){} } c(); c()").unwrap();
    assert_eq!(vm.function_counts(), (compiled + 3, waiting + 3));
}

/// bodies compiled in the middle of a run that is also collecting garbage
#[test]
fn compiling_during_collection() {
    let src = "var out = 0; for (var i = 0; i < 3000; i++) { \
               var f = Function('return { s: \"k' + i + '\", g: function(){ return this.s + \"!\" } }'); \
               out += f().g().length; } out";
    assert_eq!(run(src), "16890");
}
