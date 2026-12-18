//! Semantics checked against node (the same list was run through `node` to produce the expected column).
use ownjs::Vm;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
#[test]
fn matches_node() {
    let cases: &[(&str, &str)] = &[
        ("1+2*3", "7"), ("2147483647+1", "2147483648"), ("-2147483648-1", "-2147483649"), ("65536*65536", "4294967296"),
        ("0.1+0.2", "0.30000000000000004"), ("1/3", "0.3333333333333333"), ("1e21", "1e+21"), ("1e-7", "1e-7"), ("123456789012345680000", "123456789012345680000"),
        ("-7%3", "-1"), ("7%-3", "1"), ("5%0", "NaN"), ("1/0", "Infinity"), ("-1/0", "-Infinity"), ("0*-1", "0"), ("1/(0*-1)", "-Infinity"),
        ("'a'+1+2", "a12"), ("1+2+'a'", "3a"), ("'3'*'4'", "12"), ("'10'-5", "5"), ("'10'+5", "105"), ("+'0x10'", "16"), ("+''", "0"), ("+'abc'", "NaN"),
        ("typeof 1", "number"), ("typeof 'a'", "string"), ("typeof undefined", "undefined"), ("typeof null", "object"), ("typeof function(){}", "function"), ("typeof [1]", "object"),
        ("1<2", "true"), ("'a'<'b'", "true"), ("'10'<'9'", "true"), ("10<'9'", "false"), ("null==undefined", "true"), ("null===undefined", "false"), ("1=='1'", "true"), ("1==='1'", "false"),
        ("NaN==NaN", "false"), ("NaN!==NaN", "true"), ("5&3", "1"), ("5|3", "7"), ("5^3", "6"), ("~5", "-6"), ("1<<31", "-2147483648"), ("-1>>>0", "4294967295"), ("-8>>1", "-4"), ("4294967296|0", "0"),
        ("var a=[1,2,3];a.push(4);a.length+':'+a.join('-')", "4:1-2-3-4"), ("var a=[];a[3]=1;a.length", "4"), ("[1,[2,3]]+''", "1,2,3"), ("var a=[5,6];a.pop()+a.length", "7"),
        ("var o={x:1,y:2};o.x+o.y", "3"), ("var o={};o.a=1;o['b']=2;o.a+o.b", "3"), ("var o={a:1};o.zz", "undefined"),
        ("function f(a,b){return a+b} f(1)", "NaN"), ("function f(a){return a} f(1,2,3)", "1"), ("function f(){var x;return x} f()", "undefined"),
        ("var s=0;for(var i=0;i<10;i++){if(i==3)continue;if(i==7)break;s+=i}s", "18"), ("var i=0;do{i++}while(i<5);i", "5"), ("var i=10;while(i>0)i-=3;i", "-2"),
        ("var i=5;var j=i++ + ++i;i+':'+j", "7:12"), ("var o={n:1};o.n++;o.n+=2;o.n", "4"), ("var a=[1,2];a[1]+=5;a[1]--;a[1]", "6"),
        ("1?2:3", "2"), ("0||'x'", "x"), ("1&&2", "2"), ("0&&2", "0"), ("!''", "true"), ("!!'a'", "true"),
        ("'abc'.length", "3"), ("'abc'.charCodeAt(1)", "98"), ("'abc'[2]", "c"), ("'a,b,c'.split(',').length", "3"), ("'hello'.indexOf('ll')", "2"),
        ("Math.floor(2.7)+Math.sqrt(16)+Math.abs(-3)+Math.max(1,5,3)+Math.min(4,2)", "16"),
        ("function fact(n){return n<=1?1:n*fact(n-1)} fact(20)", "2432902008176640000"), ("function fib(n){return n<2?n:fib(n-1)+fib(n-2)} fib(15)", "610"),
        ("function mk(){return function(x){return x*2}} mk()(4)", "8"), ("var f=function(a){return a+1};f(f(1))", "3"),
        // shapes + ICs: one site sees objects with different layouts
        ("function g(o){return o.v} var r=[g({v:1}),g({a:0,v:2}),g({v:3,a:0}),g({b:1,v:4}),g({v:5})]; r.join()", "1,2,3,4,5"),
        ("function s(o){o.k=7;return o} var q=[s({}),s({k:1}),s({z:1})];q[0].k+q[1].k+q[2].k+q[2].z", "22"),
        ("var o={};for(var i=0;i<300;i++)o['k'+i]=i;o.k0+o.k150+o.k299", "449"),
        ("var big='';for(var i=0;i<5000;i++)big+='ab';big.length+':'+big.charCodeAt(9999)+':'+big[0]", "10000:98:a"),
    ];
    let mut bad = vec![];
    for (src, want) in cases {
        let got = run(src);
        if got != *want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
#[test]
fn errors_are_reported_not_panics() {
    assert!(run("undefinedVar").starts_with("ERR ReferenceError"));
    assert!(run("var o; o.x").starts_with("ERR TypeError"));
    assert!(run("var o=1; o()").starts_with("ERR TypeError"));
    assert!(run("function f(){return f()} f()").contains("Maximum call stack"));
    assert!(run("throw 'boom'").contains("boom"));
    assert!(run("1 +").starts_with("ERR"));
}
#[test]
fn gc_keeps_live_data_and_reclaims_garbage() {
    let mut vm = Vm::new();
    let v = vm
        .eval(
            "var keep=[];for(var i=0;i<1000;i++){keep.push({id:i,s:'x'+i})}\
        var t=0;for(var j=0;j<2000000;j++){var tmp={a:j,b:[j]};t+=tmp.b[0]&1}\
        var ok=0;for(var k=0;k<1000;k++){if(keep[k].id===k&&keep[k].s==='x'+k)ok++}ok+':'+t",
        )
        .unwrap();
    assert_eq!(vm.to_string(v), "1000:1000000");
    assert!(
        vm.gc_runs > 3,
        "collector must have run, ran {}",
        vm.gc_runs
    );
    assert!(
        vm.heap.cells.len() < 1_500_000,
        "garbage was reclaimed (heap {} cells for 4M allocations)",
        vm.heap.cells.len()
    );
}
#[test]
fn gc_with_ropes_and_deep_recursion() {
    let mut vm = Vm::new();
    let v = vm.eval("function mk(n){var s='';for(var i=0;i<n;i++){s+='abcdefghij'+i}return s} var all=[];\
        for(var r=0;r<30;r++){all.push(mk(20000))} var ok=0;for(var q=0;q<30;q++){if(all[q].length===all[0].length)ok++} ok").unwrap();
    assert_eq!(vm.to_string(v), "30");
    let v = vm
        .eval("function d(n){return n==0?0:1+d(n-1)} d(5000)")
        .unwrap();
    assert_eq!(vm.to_string(v), "5000");
}
#[test]
fn strb_content_hash_matches_node() {
    // the strb kernel returns only a length; this checks the bytes (node gives -2000456592)
    let src = "var s='';for(var i=0;i<20000;i++){s+='k'+i+':'+(i*7919%1000);}var h=0;for(var j=0;j<s.length;j++){h=(h*31+s.charCodeAt(j))|0}h";
    assert_eq!(run(src), "-2000456592");
}
#[test]
fn closures_match_node() {
    // closures.tsv: source <TAB> value printed by `node` (String(eval(src))), one case per line
    let mut bad = vec![];
    let mut n = 0;
    for line in include_str!("closures.tsv").lines() {
        let (src, want) = line.rsplit_once('\t').unwrap();
        n += 1;
        let got = run(src);
        if got != want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(n >= 20, "closure cases missing");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
#[test]
fn closures_survive_gc() {
    let mut vm = Vm::new();
    let v = vm
        .eval("function mk(i){var c=i;return function(){c+=1;return c}} var keep=[];for(var i=0;i<200;i++){keep.push(mk(i))}\
        var junk=0;for(var j=0;j<1500000;j++){var t={a:j};junk+=t.a&1}\
        var s=0;for(var k=0;k<200;k++){s+=keep[k]()+keep[k]()}s+':'+junk")
        .unwrap();
    // sum(i+1 + i+2) over i<200 = 2*19900 + 3*200 = 40400
    assert_eq!(vm.to_string(v), "40400:750000");
    assert!(vm.gc_runs > 3);
}
