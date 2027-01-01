//! FL.J1.1.d: a script's top-level `var` and function declarations are non-configurable global properties,
//! `eval`'s are not. `globals.tsv` is `source <TAB> String(value)` as node's `vm.runInNewContext` prints it.
use ownjs::Vm;

fn run(vm: &mut Vm, src: &str) -> String {
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}

#[test]
fn globals_match_node() {
    let mut bad = vec![];
    for line in include_str!("globals.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        let got = run(&mut Vm::new(), src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn later_scripts_see_the_bindings() {
    let mut vm = Vm::new();
    run(&mut vm, "var x=1;function f(){return x}");
    assert_eq!(run(&mut vm, "var x;x+f()"), "2");
    assert_eq!(
        run(&mut vm, "delete globalThis.x||delete globalThis.f"),
        "false"
    );
    run(&mut vm, "Object.defineProperty(globalThis,'ro',{value:1})");
    // a configurable accessor an earlier script left is kept by `var`, replaced by a function
    run(&mut vm, "['a','b'].forEach(function(n){Object.defineProperty(globalThis,n,{get:function(){return 7},configurable:true})})");
    assert_eq!(
        run(
            &mut vm,
            "var a;function b(){}a+' '+typeof b+' '+delete globalThis.b"
        ),
        "7 function false"
    );
    // nothing of a script that cannot declare all its names is declared
    assert!(run(&mut vm, "var y;function ro(){}").starts_with("ERR TypeError"));
    assert_eq!(
        run(&mut vm, "typeof y+' '+('y' in globalThis)"),
        "undefined false"
    );
}
