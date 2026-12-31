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
#[test]
fn object_model_matches_node() {
    // expected column produced by running the same sources through node
    let cases: &[(&str, &str)] = &[
        ("function F(){this.a=1} var o=new F(); o.__proto__===F.prototype", "true"),
        ("function F(){} new F().__proto__===F.prototype", "true"),
        ("function F(){} new F() instanceof F", "true"),
        ("function F(){} function G(){} new F() instanceof G", "false"),
        ("function F(){} ({}) instanceof F", "false"),
        ("({}) instanceof Object", "true"),
        ("function F(){} new F() instanceof Object", "true"),
        ("[] instanceof Object", "true"),
        ("function F(x){this.x=x} F.prototype.get=function(){return this.x}; new F(7).get()", "7"),
        ("function A(){this.a=1} function B(){A.call?0:0; this.b=2} B.prototype=new A(); var b=new B(); b.a+':'+b.b+':'+(b instanceof A)", "1:2:true"),
        ("function F(){return {z:9}} new F().z", "9"),
        ("function F(){this.k=1;return 5} new F().k", "1"),
        ("function F(){} F.prototype.m=1; var o=new F(); o.m=2; o.m+':'+F.prototype.m", "2:1"),
        ("var a={x:1}; var b={}; b.__proto__=a; b.x", "1"),
        ("var a={x:1}; var b={__proto__:a,y:2}; b.x+b.y", "3"),
        ("var o={a:1,b:2}; var s=''; for(var k in o) s+=k; s", "ab"),
        ("var o={b:1,a:2,2:0,1:0}; var s=''; for(var k in o) s+=k; s", "12ba"),
        ("function F(){this.own=1} F.prototype.inh=2; var s=''; for(var k in new F()) s+=k; s", "owninh"),
        ("var p={x:1}; var o={__proto__:p,x:2,y:3}; var s=''; for(var k in o) s+=k; s", "xy"),
        ("var a=[10,20,30]; var s=0; for(var i in a) s+=a[i]; s", "60"),
        ("var s=''; for(var i in 'ab') s+=i; s", "01"),
        ("var s=''; var o={a:1,b:2,c:3}; for(var k in o){ if(k=='b') continue; if(k=='c') break; s+=k } s", "a"),
        ("var k; var s=''; for(k in {p:1,q:2}) s+=k; s+k", "pqq"),
        ("'a' in {a:1}", "true"),
        ("'b' in {a:1}", "false"),
        ("function F(){} F.prototype.m=1; 'm' in new F()", "true"),
        ("0 in [5]", "true"),
        ("1 in [5]", "false"),
        ("'length' in []", "true"),
        ("var o={a:1,b:2}; delete o.a; ('a' in o)+':'+o.b", "false:2"),
        ("var o={a:1,b:2}; var r=delete o.a; var s=''; for(var k in o) s+=k; r+s", "trueb"),
        ("var o={a:1}; delete o['a']; o.a", "undefined"),
        ("var o={a:1,b:2,c:3}; delete o.b; o.d=4; var s=''; for(var k in o) s+=k; s", "acd"),
        ("var o={a:1}; delete o.zz", "true"),
        ("function f(x){switch(x){case 1:return 'one';case 2:return 'two';default:return 'many'}} f(1)+f(2)+f(9)", "onetwomany"),
        ("function f(x){var s='';switch(x){case 1:s+='a';case 2:s+='b';break;case 3:s+='c'}return s} f(1)+'|'+f(2)+'|'+f(3)+'|'+f(4)", "ab|b|c|"),
        ("function f(x){var s='';switch(x){default:s+='d';case 1:s+='a';break;case 2:s+='b'}return s} f(1)+'|'+f(2)+'|'+f(7)", "a|b|da"),
        ("var s='';for(var i=0;i<4;i++){switch(i){case 1:continue;case 3:break;default:s+=i}s+='-'}s", "0-2--"),
        ("function f(x){switch(x){case '1':return 's';case 1:return 'n'}return 'none'} f(1)+f('1')+f(true)", "nsnone"),
        ("var o={m(a){return a+1}, n(){return this.k}, k:5}; o.m(1)+o.n()", "7"),
        ("var o={if(){return 1}, default(){return 2}}; o.if()+o.default()", "3"),
        ("function F(a,b){this.s=a+b} var o=new F(1,2); o.s", "3"),
        ("function F(){} var G=F; new G() instanceof F", "true"),
        ("var ns={F:function(){this.v=3}}; new ns.F().v", "3"),
        ("function F(){this.v=4} new F().v", "4"),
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
fn object_model_errors() {
    assert!(run("var x=1; new x()").starts_with("ERR TypeError"));
    assert!(run("({}) instanceof 3").starts_with("ERR TypeError"));
    assert!(run("'a' in 3").starts_with("ERR TypeError"));
    assert!(run("var a={}; a.__proto__=a").starts_with("ERR TypeError"));
}
#[test]
fn try_catch_finally_matches_node() {
    // expected column produced by running the same sources through node (vm.runInNewContext)
    let cases: &[(&str, &str)] = &[
        ("var R;try{throw 1}catch(e){R=e+1} R", "2"),
        ("var R;function f(){throw 'x'} try{f()}catch(e){R=e+'!'} R", "x!"),
        ("var R;function a(){b()} function b(){c()} function c(){throw 7} try{a()}catch(e){R=e*2} R", "14"),
        ("var s=''; try{s+='a'}finally{s+='b'} s", "ab"),
        ("var s=''; try{s+='a';throw 1}catch(e){s+='c'}finally{s+='f'} s", "acf"),
        ("var s=''; try{try{throw 1}finally{s+='in'}}catch(e){s+='out'+e} s", "inout1"),
        ("function f(){try{return 'try'}finally{g='fin'}} var g=''; f()+g", "tryfin"),
        ("function f(){try{return 1}finally{return 2}} f()", "2"),
        ("function f(){var x=1;try{return x}finally{x=5}} f()", "1"),
        ("function f(){try{throw 1}catch(e){return 'c'}finally{s='f'}} var s=''; f()+s", "cf"),
        ("var s='';for(var i=0;i<4;i++){try{if(i==1)continue;if(i==3)break;s+=i}finally{s+='f'}} s", "0ff2ff"),
        ("var s='';for(var i=0;i<3;i++){try{try{if(i==1)break}finally{s+='a'}}finally{s+='b'}} s", "abab"),
        ("var s='';function f(){for(var i=0;i<3;i++){try{if(i==1)return s}finally{s+='F'+i}}} f()+s", "F0F0F1"),
        ("var R;try{null.x}catch(e){R=e instanceof TypeError} R", "true"),
        ("var R;try{undefinedVar}catch(e){R=e.name+':'+(e instanceof ReferenceError)} R", "ReferenceError:true"),
        ("var R;try{null.x}catch(e){R=e.name} R", "TypeError"),
        ("var R;try{throw new Error('boom')}catch(e){R=e.message+'|'+e.name+'|'+(e instanceof Error)} R", "boom|Error|true"),
        ("var R;try{throw new TypeError('t')}catch(e){R=e.name+':'+e.message+':'+(e instanceof TypeError)+(e instanceof Error)+(e instanceof RangeError)} R", "TypeError:t:truetruefalse"),
        ("var e=new Error('m'); ''+e", "Error: m"),
        ("var e=new RangeError('r'); e+''", "RangeError: r"),
        ("var e=new Error(); e.message+'|'+e", "|Error"),
        ("var e=Error('plain'); e.message+(e instanceof Error)", "plaintrue"),
        ("var R;try{throw {code:42,msg:'obj'}}catch(e){R=e.code+e.msg} R", "42obj"),
        ("var R;try{throw [1,2]}catch(e){R=e.length} R", "2"),
        ("var s='';try{try{throw 1}catch(e){throw e+1}}catch(e2){s+=e2} s", "2"),
        ("var s='';try{try{throw 1}catch(e){throw 2}finally{s+='f'}}catch(e){s+=e} s", "f2"),
        ("var R=0;try{throw 1}catch{ R='noparam'} R", "noparam"),
        ("function f(){try{throw 1}finally{return 'swallowed'}} f()", "swallowed"),
        ("var R;function r(n){try{if(n==0)throw 'bottom';return r(n-1)}finally{cnt++}} var cnt=0; try{r(5)}catch(e){R=e+cnt} R", "bottom6"),
        ("var R;function deep(){return deep()} try{deep()}catch(e){R=e instanceof RangeError} R", "true"),
        ("var s=''; try{ try{s+='1'}finally{s+='2'} s+='3' }finally{s+='4'} s", "1234"),
        ("function mk(){var k=0; return function(){try{k++;throw k}catch(e){return e+k}}} var g=mk(); g()+g()", "6"),
        ("function f(){try{throw 1}catch(e){try{throw 2}catch(e2){return e+e2}}} f()", "3"),
        ("var o={catch:1,try:2,finally:3}; o.catch+o.try+o.finally", "6"),
        ("var R;try{try{throw 'a'}finally{}}catch(x){R=x} R", "a"),
        ("var n=0; function f(){try{n++; return n}finally{n+=10}} f()+':'+n", "1:11"),
        ("function f(){for(var i=0;i<3;i++){try{continue}finally{if(i==2)return 'r'+i}}} f()", "r2"),
        ("function f(){switch(1){case 1:try{break}finally{s='sw'}}return s+'!'} var s=''; f()", "sw!"),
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
fn uncaught_throws_still_report() {
    assert!(run("throw new Error('boom')").contains("Error: boom"));
    assert!(run("try{throw 1}finally{}").contains("Uncaught 1"));
    assert!(run("try{}").starts_with("ERR"));
    // an error thrown inside the catch body escapes when there is no outer handler
    assert!(run("try{throw 1}catch(e){null.x}").starts_with("ERR TypeError"));
}
#[test]
fn accessors_and_define_property_match_node() {
    // expected column produced by running the same sources through node (vm.runInNewContext)
    let cases: &[(&str, &str)] = &[
        ("var o={get x(){return 5}}; o.x", "5"),
        ("var o={v:1,get x(){return this.v+1},set x(n){this.v=n}}; o.x=10; o.x", "11"),
        ("var o={get x(){return 1}}; o.x=9; o.x", "1"),
        ("var o={set x(n){this.s=n}}; o.x=3; o.s+':'+o.x", "3:undefined"),
        ("var o={get x(){return 1}}; Object.keys(o).join()", "x"),
        ("var o={}; Object.defineProperty(o,'a',{value:1}); o.a=2; o.a", "1"),
        ("var o={}; Object.defineProperty(o,'a',{value:1,writable:true}); o.a=2; o.a", "2"),
        ("var o={}; Object.defineProperty(o,'a',{value:1}); var s=''; for(var k in o)s+=k; s+'|'+Object.keys(o).length", "|0"),
        ("var o={}; Object.defineProperty(o,'a',{value:1,enumerable:true}); var s=''; for(var k in o)s+=k; s+'|'+Object.keys(o).length", "a|1"),
        ("var o={}; Object.defineProperty(o,'a',{value:1,enumerable:true}); delete o.a; o.a", "1"),
        ("var o={}; Object.defineProperty(o,'a',{value:1,enumerable:true,configurable:true}); delete o.a; typeof o.a", "undefined"),
        ("var R; var o={}; Object.defineProperty(o,'a',{value:1}); try{Object.defineProperty(o,'a',{value:2});R='no'}catch(e){R=e.name} R", "TypeError"),
        ("var o={}; Object.defineProperty(o,'a',{value:1}); Object.defineProperty(o,'a',{value:1}); o.a", "1"),
        ("var o={}; var n=0; Object.defineProperty(o,'a',{get:function(){return ++n},enumerable:true}); o.a+o.a+o.a", "6"),
        ("var o={}; var st; Object.defineProperty(o,'a',{get:function(){return st},set:function(v){st=v*2}}); o.a=4; o.a", "8"),
        ("var d=Object.getOwnPropertyDescriptor({a:1},'a'); d.value+':'+d.writable+':'+d.enumerable+':'+d.configurable", "1:true:true:true"),
        ("var o={}; Object.defineProperty(o,'a',{value:3}); var d=Object.getOwnPropertyDescriptor(o,'a'); d.value+':'+d.writable+':'+d.enumerable+':'+d.configurable", "3:false:false:false"),
        ("var d=Object.getOwnPropertyDescriptor({get a(){return 1}},'a'); typeof d.get+':'+(d.set===undefined)+':'+d.enumerable+':'+d.configurable+':'+('value' in d)", "function:true:true:true:false"),
        ("Object.getOwnPropertyDescriptor({},'zz')===undefined", "true"),
        ("var p={x:1}; var c=Object.create(p); c.y=2; c.x+c.y+':'+Object.keys(c).join()", "3:y"),
        ("var c=Object.create(null); Object.getPrototypeOf(c)===null", "true"),
        ("var p={f:function(){return 7}}; Object.create(p).f()", "7"),
        ("var c=Object.create({}, {a:{value:1,enumerable:true},b:{value:2}}); Object.keys(c).join()+':'+c.a+c.b", "a:12"),
        ("var p={}; Object.defineProperty(p,'ro',{value:1}); var c=Object.create(p); c.ro=5; c.ro", "1"),
        ("var p={}; Object.defineProperty(p,'acc',{set:function(v){this._v=v+1}}); var c=Object.create(p); c.acc=5; c._v+':'+Object.keys(c).join()", "6:_v"),
        ("var p={}; Object.defineProperty(p,'g',{get:function(){return this.n*2}}); var c=Object.create(p); c.n=21; c.g", "42"),
        ("function K(){} Object.defineProperty(K.prototype,'sz',{get:function(){return 4}}); new K().sz", "4"),
        ("function K(){this.a=1} var k=new K(); Object.defineProperty(K.prototype,'a',{set:function(v){}, get:function(){return 'p'}}); k.a", "1"),
        ("function T(o){o.q=1;return o.q} var r=[T({}),T({})]; Object.defineProperty(Object.prototype,'q',{set:function(v){},get:function(){return 'late'}}); r.push(T({})); r.join()", "1,1,late"),
        ("var o={a:1,b:2}; Object.defineProperty(o,'c',{value:3}); Object.getOwnPropertyNames(o).join()", "a,b,c"),
        ("var a=[1,2]; Object.defineProperty(a,'x',{value:9}); a.x+':'+a.length+':'+Object.keys(a).join()", "9:2:0,1"),
        ("Object.keys('ab').join()", "0,1"),
        ("var o={}; Object.defineProperty(o,'x',{get:function(){throw 'boom'}}); var r; try{o.x}catch(e){r=e} r", "boom"),
        ("var R; var o={}; try{Object.defineProperty(o,'x',{get:1})}catch(e){R=e.name} R", "TypeError"),
        ("var R; var o={}; try{Object.defineProperty(o,'x',{get:function(){},value:1})}catch(e){R=e.name} R", "TypeError"),
        ("var R; var o={}; try{Object.defineProperty(1,'x',{})}catch(e){R=e.name} R", "TypeError"),
        ("var o={'get':1,set:2}; o.get+o.set", "3"),
        ("var o={get:function(){return 3}}; o.get()", "3"),
        ("var o={get(){return 4}}; o.get()", "4"),
        ("var o={get a(){return 1},set a(v){}}; var d=Object.getOwnPropertyDescriptor(o,'a'); typeof d.get+typeof d.set", "functionfunction"),
        ("var o={}; Object.defineProperty(o,'a',{value:1,writable:true,configurable:true}); Object.defineProperty(o,'a',{writable:false}); o.a=7; o.a", "1"),
        ("var o={}; Object.defineProperty(o,'a',{get:function(){return 1},configurable:true}); Object.defineProperty(o,'a',{value:5}); var d=Object.getOwnPropertyDescriptor(o,'a'); d.value+':'+d.writable+':'+('get' in d)", "5:false:false"),
        ("var o={}; Object.defineProperty(o,'a',{value:1,configurable:true}); Object.defineProperty(o,'a',{get:function(){return 2}}); o.a", "2"),
        ("var o={x:1}; Object.defineProperties(o,{y:{value:2,enumerable:true},z:{get:function(){return 3}}}); o.x+o.y+o.z+':'+Object.keys(o).join()", "6:x,y"),
        ("function mk(){var priv=0; return {get n(){return priv}, set n(v){priv=v}}} var m=mk(); m.n=5; m.n+m.n", "10"),
        ("var o={}; Object.defineProperty(o,'x',{get:function(){return this===o}}); o.x", "true"),
        ("var o={a:1}; var d={}; d.__proto__=Object.getPrototypeOf(o); Object.setPrototypeOf(d,null); Object.getPrototypeOf(d)", "null"),
        ("var o={}; Object.defineProperty(o,'x',{value:1,writable:false}); var s=0; for(var i=0;i<5;i++){o.x=i} o.x", "1"),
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
fn getters_survive_gc_and_deep_calls() {
    // a getter that allocates enough to trigger collections while the caller's temporaries are live
    let mut vm = Vm::new();
    let v = vm
        .eval(
            "var o={}; var made=0; Object.defineProperty(o,'g',{get:function(){var t=0;for(var i=0;i<3000;i++){var x={a:i,b:[i]};t+=x.b[0]&1}made++;return 'k'+t}});\
        var keep=[]; for(var j=0;j<150;j++){keep.push({id:j,s:o.g+j})}\
        var ok=0; for(var k=0;k<150;k++){if(keep[k].id===k&&keep[k].s==='k1500'+k)ok++} ok+':'+made",
        )
        .unwrap();
    assert_eq!(vm.to_string(v), "150:150");
    assert!(vm.gc_runs > 0, "collector must have run inside getters");
}

#[test]
fn builtins_match_node() {
    // expected column produced by running each source through node (eval in a fresh function scope)
    let cases: &[(&str, &str)] = &[
        (
            r#"function f(a,b){return this.x+a+b} f.call({x:1},2,3)"#,
            r#"6"#,
        ),
        (
            r#"function f(a,b){return this.x+a+b} f.apply({x:10},[2,3])"#,
            r#"15"#,
        ),
        (
            r#"function f(a,b,c){return this.x+':'+a+b+c} var g=f.bind({x:'t'},1); g(2,3)"#,
            r#"t:123"#,
        ),
        (
            r#"function f(){'use strict';return this} f.call(5)===5"#,
            r#"true"#,
        ),
        (
            r#"var o={a:1};o.hasOwnProperty('a')+':'+o.hasOwnProperty('toString')+':'+o.hasOwnProperty('b')"#,
            r#"true:false:false"#,
        ),
        (
            r#"Object.prototype.toString.call([])+Object.prototype.toString.call(null)+Object.prototype.toString.call({})+Object.prototype.toString.call(function(){})"#,
            r#"[object Array][object Null][object Object][object Function]"#,
        ),
        (
            r#"var a=[1,2,3,4,5];a.slice(1,3).join()+'|'+a.slice(-2).join()+'|'+a.slice().length+'|'+a.slice(3,1).length"#,
            r#"2,3|4,5|5|0"#,
        ),
        (
            r#"var a=[1,2,3,4,5];var r=a.splice(1,2,'x','y','z');r.join()+'|'+a.join()+'|'+a.length"#,
            r#"2,3|1,x,y,z,4,5|6"#,
        ),
        (
            r#"var a=[1,2,3];a.splice(1).join()+'|'+a.join()"#,
            r#"2,3|1"#,
        ),
        (r#"var a=[1,2,3];a.splice(-1,1);a.join()"#, r#"1,2"#),
        (
            r#"[1,2,3,2].indexOf(2)+':'+[1,2,3,2].lastIndexOf(2)+':'+[1,2,3].indexOf(9)+':'+[1,2,3,2].indexOf(2,2)"#,
            r#"1:3:-1:3"#,
        ),
        (
            r#"[1,NaN].includes(NaN)+':'+[1,2].includes(3)+':'+[1,NaN].indexOf(NaN)"#,
            r#"true:false:-1"#,
        ),
        (
            r#"[1,2].concat([3,[4]],5).length+':'+[1].concat(2,[3]).join()"#,
            r#"5:1,2,3"#,
        ),
        (r#"[1,2,3].reverse().join()"#, r#"3,2,1"#),
        (
            r#"var a=[1,2,3];a.shift()+':'+a.join()+':'+[].shift()"#,
            r#"1:2,3:undefined"#,
        ),
        (r#"var a=[3];a.unshift(1,2)+':'+a.join()"#, r#"3:1,2,3"#),
        (
            r#"[3,1,2,10].sort().join()+'|'+[3,1,2,10].sort(function(a,b){return a-b}).join()+'|'+['b','a','c'].sort().join()"#,
            r#"1,10,2,3|1,2,3,10|a,b,c"#,
        ),
        (
            r#"var r=[{k:1,v:'a'},{k:0,v:'b'},{k:1,v:'c'},{k:0,v:'d'}].sort(function(a,b){return a.k-b.k});r.map(function(x){return x.v}).join('')"#,
            r#"bdac"#,
        ),
        (
            r#"[3,undefined,1].sort().join()+'|'+[3,undefined,1].sort().length"#,
            r#"1,3,|3"#,
        ),
        (
            r#"[1,2,3].map(function(x,i){return x*i}).join()+':'+[1,2,3,4].filter(function(x){return x%2}).join()"#,
            r#"0,2,6:1,3"#,
        ),
        (r#"var s=0;[1,2,3].forEach(function(x){s+=x});s"#, r#"6"#),
        (
            r#"[1,2,3].some(function(x){return x>2})+':'+[1,2,3].every(function(x){return x>2})+':'+[1,2,3].find(function(x){return x>1})+':'+[1,2,3].findIndex(function(x){return x>5})"#,
            r#"true:false:2:-1"#,
        ),
        (
            r#"[1,2,3,4].reduce(function(a,b){return a+b})+':'+[1,2,3].reduce(function(a,b){return a+b},10)+':'+[[1],[2]].reduceRight(function(a,b){return a.concat(b)}).join()"#,
            r#"10:16:2,1"#,
        ),
        (
            r#"var t='';try{[].reduce(function(a,b){return a})}catch(e){t=e.name}t"#,
            r#"TypeError"#,
        ),
        (
            r#"Array.isArray([])+':'+Array.isArray({})+':'+Array.isArray('a')"#,
            r#"true:false:false"#,
        ),
        (
            r#"Array.from('abc').join('-')+':'+Array.from([1,2],function(x){return x*2}).join()+':'+Array.from({length:3,0:'a',1:'b'}).length"#,
            r#"a-b-c:2,4:3"#,
        ),
        (
            r#"new Array(3).length+':'+new Array(1,2).join()+':'+Array(2).length"#,
            r#"3:1,2:2"#,
        ),
        (
            r#"'hello'.slice(1,3)+'|'+'hello'.slice(-3)+'|'+'hello'.substring(3,1)+'|'+'hello'.substr(1,3)+'|'+'hello'.substr(-2)"#,
            r#"el|llo|el|ell|lo"#,
        ),
        (
            r#"'Hello'.toUpperCase()+'Hello'.toLowerCase()+'|'+'  x y  '.trim()+'|'"#,
            r#"HELLOhello|x y|"#,
        ),
        (
            r#"'abcabc'.lastIndexOf('b')+':'+'abc'.startsWith('ab')+':'+'abc'.endsWith('bc')+':'+'abc'.includes('d')+':'+'abc'.startsWith('b',1)"#,
            r#"4:true:true:false:true"#,
        ),
        (
            r#"'a-b-c'.replace('-','+')+':'+'abc'.replace('b',function(m,i){return '['+m+i+']'})+':'+'abc'.replace('zz','y')"#,
            r#"a+b-c:a[b1]c:abc"#,
        ),
        (
            r#"'ab'.repeat(3)+':'+'5'.padStart(3,'0')+':'+'5'.padEnd(3,'xy')+':'+'a'.concat('b',1)"#,
            r#"ababab:005:5xy:ab1"#,
        ),
        (
            r#"String(12)+String(null)+String(undefined)+String(true)+String([1,2])+':'+String.fromCharCode(72,105)"#,
            r#"12nullundefinedtrue1,2:Hi"#,
        ),
        (
            r#"Number('12')+Number('')+Number(' 5 ')+':'+Number('x')+':'+Number(true)+':'+Number()"#,
            r#"17:NaN:1:0"#,
        ),
        (
            r#"Boolean(0)+':'+Boolean('a')+':'+Boolean('')+':'+Boolean({})"#,
            r#"false:true:false:true"#,
        ),
        (
            r#"parseInt('42px')+':'+parseInt('0x1f')+':'+parseInt('101',2)+':'+parseInt('abc')+':'+parseInt('-7.9')+':'+parseInt('  12')"#,
            r#"42:31:5:NaN:-7:12"#,
        ),
        (
            r#"parseFloat('3.14abc')+':'+parseFloat('.5')+':'+parseFloat('-1e3x')+':'+parseFloat('x')+':'+parseFloat('1e')"#,
            r#"3.14:0.5:-1000:NaN:1"#,
        ),
        (
            r#"isNaN('x')+':'+isNaN('5')+':'+isFinite('5')+':'+isFinite(1/0)+':'+Number.isInteger(5)+':'+Number.isInteger(5.5)+':'+Number.isNaN('x')"#,
            r#"true:false:true:false:true:false:false"#,
        ),
        (
            r#"(255).toString(16)+':'+(255).toString(2)+':'+(0.5).toString(2)+':'+(-10).toString(36)+':'+(3).toString()"#,
            r#"ff:11111111:0.1:-a:3"#,
        ),
        (
            r#"(3.14159).toFixed(2)+':'+(2).toFixed(3)+':'+(1.005).toFixed(2)+':'+(0).toFixed(0)"#,
            r#"3.14:2.000:1.00:0"#,
        ),
        (
            r#"true.toString()+':'+(5).toString()+':'+Number.MAX_SAFE_INTEGER+':'+Number.EPSILON"#,
            r#"true:5:9007199254740991:2.220446049250313e-16"#,
        ),
        (
            r#"Math.ceil(1.2)+':'+Math.round(2.5)+':'+Math.round(-2.5)+':'+Math.round(1.4)+':'+Math.round(-0.4)+':'+Math.trunc(-1.7)+':'+Math.sign(-3)+':'+Math.pow(2,10)+':'+Math.pow(2,0.5)"#,
            r#"2:3:-2:1:0:-1:-1:1024:1.4142135623730951"#,
        ),
        (
            r#"Math.log(1)+':'+Math.exp(0)+':'+Math.sin(0)+':'+Math.cos(0)+':'+Math.atan2(1,1)+':'+Math.PI+':'+(Math.random()<1)"#,
            r#"0:1:0:1:0.7853981633974483:3.141592653589793:true"#,
        ),
        (
            r#"JSON.stringify({a:1,b:[1,2,{c:null}],d:'x"y\n',e:undefined,f:function(){}})"#,
            r#"{"a":1,"b":[1,2,{"c":null}],"d":"x\"y\n"}"#,
        ),
        (
            r#"JSON.stringify([undefined,function(){},NaN,Infinity,-0])+JSON.stringify('s')+JSON.stringify(null)+JSON.stringify(undefined)"#,
            r#"[null,null,null,null,0]"s"nullundefined"#,
        ),
        (
            r#"JSON.stringify({a:[1,2],b:{}},null,2)"#,
            r#"{
  "a": [
    1,
    2
  ],
  "b": {}
}"#,
        ),
        (
            r#"JSON.stringify({a:[],b:{c:1}},null,'--')"#,
            r#"{
--"a": [],
--"b": {
----"c": 1
--}
}"#,
        ),
        (
            r#"JSON.stringify({toJSON:function(){return {z:1}}})"#,
            r#"{"z":1}"#,
        ),
        (
            r#"var o=JSON.parse('{"a":[1,2.5,{"b":null}],"c":"x\\ty\\u0041","d":true,"e":-1e2}');o.a.length+':'+o.a[1]+':'+o.a[2].b+':'+o.c+':'+o.d+':'+o.e"#,
            r#"3:2.5:null:x	yA:true:-100"#,
        ),
        (
            r#"var t='';try{JSON.parse('{a:1}')}catch(e){t=e.name}t"#,
            r#"SyntaxError"#,
        ),
        (
            r#"var t='';try{JSON.parse('[1,]')}catch(e){t=e.name}t"#,
            r#"SyntaxError"#,
        ),
        (
            r#"var t='';try{JSON.parse('')}catch(e){t=e.name}t"#,
            r#"SyntaxError"#,
        ),
        (
            r#"JSON.stringify(JSON.parse('{"x":{"y":[1,[2,[3]]]}}'))"#,
            r#"{"x":{"y":[1,[2,[3]]]}}"#,
        ),
        (
            r#"var m=new Map();m.set('a',1).set(1,'n').set('1','s');m.size+':'+m.get('a')+':'+m.get(1)+':'+m.get('1')+':'+m.has('b')"#,
            r#"3:1:n:s:false"#,
        ),
        (
            r#"var m=new Map();m.set(NaN,'nan');m.set(0,'z');m.get(NaN)+':'+m.get(-0)+':'+m.has(undefined)+':'+m.set(undefined,1).has(undefined)"#,
            r#"nan:z:false:true"#,
        ),
        (
            r#"var m=new Map();var k1={},k2={};m.set(k1,1);m.set(k2,2);m.get(k1)+':'+m.get(k2)+':'+m.get({})+':'+m.size"#,
            r#"1:2:undefined:2"#,
        ),
        (
            r#"var m=new Map([['a',1],['b',2],['c',3]]);m.delete('b');m.set('b',9);Array.from(m.keys()).join()+':'+Array.from(m.values()).join()+':'+m.size+':'+m.delete('zz')"#,
            r#"a,c,b:1,3,9:3:false"#,
        ),
        (
            r#"var m=new Map([['a',1]]);var r=[];m.forEach(function(v,k,mm){r.push(k+v+(mm===m))});r.join()"#,
            r#"a1true"#,
        ),
        (
            r#"var m=new Map();for(var i=0;i<200;i++){m.set('k'+i,i)}for(var i=0;i<190;i++){m['delete']('k'+i)}m.size+':'+m.get('k195')+':'+Array.from(m.keys()).join()"#,
            r#"10:195:k190,k191,k192,k193,k194,k195,k196,k197,k198,k199"#,
        ),
        (
            r#"var m=new Map();m.set('a',1);m.clear();m.size+':'+m.has('a')"#,
            r#"0:false"#,
        ),
        (
            r#"var s=new Set([1,2,2,3,'3']);s.size+':'+s.has(2)+':'+s.has('3')+':'+s.has(4)+':'+s.add(4).size+':'+s['delete'](1)+':'+s.size"#,
            r#"4:true:true:false:5:true:4"#,
        ),
        (
            r#"var s=new Set();var o={};s.add(o).add(o).add({});s.size+':'+s.has(o)"#,
            r#"2:true"#,
        ),
        (
            r#"var s=new Set('hello');s.size+':'+Array.from(s).join('')"#,
            r#"4:helo"#,
        ),
        (
            r#"var s=new Set([3,1]);var r=[];s.forEach(function(v){r.push(v)});r.join()"#,
            r#"3,1"#,
        ),
        (
            r#"var w=new WeakMap();var k={};w.set(k,5);w.get(k)+':'+w.has(k)+':'+w.has({})+':'+w['delete'](k)+':'+w.has(k)"#,
            r#"5:true:false:true:false"#,
        ),
        (
            r#"var t='';try{new WeakMap().set(1,2)}catch(e){t=e.name}t"#,
            r#"TypeError"#,
        ),
        (
            r#"var ws=new WeakSet();var k={};ws.add(k);ws.has(k)+':'+ws.has({})"#,
            r#"true:false"#,
        ),
        (
            r#"var a=Symbol('x'),b=Symbol('x');var o={};o[a]=1;o[b]=2;(a===b)+':'+o[a]+':'+o[b]+':'+(Symbol.for('q')===Symbol.for('q'))+':'+Symbol.keyFor(Symbol.for('q'))"#,
            r#"false:1:2:true:q"#,
        ),
        (
            r#"Reflect.ownKeys({a:1,b:2}).join()+':'+Reflect.has({a:1},'a')+':'+Reflect.has({a:1},'b')+':'+Reflect.get({a:7},'a')"#,
            r#"a,b:true:false:7"#,
        ),
        (
            r#"var o={};Reflect.set(o,'k',3);Reflect.defineProperty(o,'h',{value:1});o.k+':'+o.h+':'+Reflect.deleteProperty(o,'k')+':'+('k' in o)"#,
            r#"3:1:true:false"#,
        ),
        (
            r#"function F(a){this.a=a} var o=Reflect.construct(F,[4]);o.a+':'+(o instanceof F)+':'+Reflect.apply(Math.max,null,[1,9,3])"#,
            r#"4:true:9"#,
        ),
        (r#"Reflect.getPrototypeOf([])===Array.prototype"#, r#"true"#),
        (
            r#"Object.assign({a:1},{b:2},{a:3}).a+':'+Object.keys(Object.assign({},{x:1,y:2})).join()"#,
            r#"3:x,y"#,
        ),
        (
            r#"Object.values({a:1,b:2}).join()+':'+Object.entries({a:1,b:2}).join(';')+':'+Object.is(NaN,NaN)+':'+Object.is(0,-0)+':'+Object.is('a','a')"#,
            r#"1,2:a,1;b,2:true:false:true"#,
        ),
        (
            r#"var o=Object.freeze({a:1});o.a=2;o.a+':'+Object.isFrozen(o)"#,
            r#"1:true"#,
        ),
        (
            r#"var o=Object.fromEntries([['a',1],['b',2]]);o.a+o.b+Object.keys(o).join()"#,
            r#"3a,b"#,
        ),
        (
            r#"globalThis.Array===Array&&typeof globalThis==='object'"#,
            r#"true"#,
        ),
        (
            r#"var a=[1,2];var k=[];for(var i in a){k.push(i)}k.join()"#,
            r#"0,1"#,
        ),
        (
            r#"var o={};var k=[];for(var i in o){k.push(i)}k.length"#,
            r#"0"#,
        ),
        (
            r#"function P(){} P.prototype.m=function(){return 1}; var k=[];for(var i in new P()){k.push(i)}k.join()"#,
            r#"m"#,
        ),
        (r#"(function(){}).constructor===Function"#, r#"true"#),
        (
            r#"({}).constructor===Object&&[].constructor===Array&&'a'.constructor===String"#,
            r#"true"#,
        ),
        (
            r#"Object.prototype.isPrototypeOf.call(Array.prototype,[])+':'+Array.prototype.isPrototypeOf([])"#,
            r#"true:true"#,
        ),
        (
            r#"Array.prototype.slice.call([1,2,3],1).join()+':'+[].concat.apply([],[[1],[2,3]]).join()"#,
            r#"2,3:1,2,3"#,
        ),
        (
            r#"var f=function(){return this.v}.bind({v:5});f()+':'+f.call({v:9})"#,
            r#"5:5"#,
        ),
        (
            r#"Math.max.apply(null,[1,5,2])+':'+Math.min.call(null,4,2)"#,
            r#"5:2"#,
        ),
        (
            r#"Function.prototype.call.call(function(a){return a+1},null,1)"#,
            r#"2"#,
        ),
        (
            r#"var a=[5,1,4];a.sort(function(x,y){return y-x});a.join()"#,
            r#"5,4,1"#,
        ),
        (
            r#"var t='';try{[2,1].sort(function(){throw new RangeError('boom')})}catch(e){t=e.name+e.message}t"#,
            r#"RangeErrorboom"#,
        ),
        (
            r#"var big=[];for(var i=0;i<3000;i++){big.push((i*7919)%3001)}big.sort(function(a,b){return a-b});big[0]+':'+big[2999]+':'+big[1500]"#,
            r#"0:3000:1501"#,
        ),
        (
            r#"var r=[];for(var i=0;i<20000;i++){r.push({id:i})}var m=r.map(function(o){return o.id*2}).filter(function(x){return x%3==0});m.length+':'+m.reduce(function(a,b){return a+b},0)"#,
            r#"6667:133326666"#,
        ),
    ];
    let mut bad = vec![];
    for (src, want) in cases {
        let got = run(src);
        if got != *want {
            bad.push(format!("{} => got {:?} want {:?}", src, got, want));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} builtins differ:\n{}",
        bad.len(),
        cases.len(),
        bad.join("\n")
    );
}
#[test]
fn builtins_survive_gc_pressure() {
    let mut vm = Vm::new();
    let v = vm.eval("var m=new Map();for(var i=0;i<3000;i++){m.set('k'+i,{v:[i]})}\
        var t=0;for(var j=0;j<400000;j++){var tmp=[{a:j}].map(function(x){return {b:x.a}});t+=tmp[0].b&1}\
        var s=JSON.stringify(JSON.parse(JSON.stringify({a:m.get('k2999').v,t:t})));\
        var acc=[1,2,3].reduce(function(a,b){var z=[];for(var q=0;q<50000;q++){z.push({q:q})}return a+b+z.length*0},0); s+acc").unwrap();
    assert_eq!(vm.to_string(v), "{\"a\":[2999],\"t\":200000}6");
    assert!(vm.gc_runs > 3, "collector ran {}", vm.gc_runs);
}
#[test]
fn dict_mode_global_ic_stays_correct() {
    // the global is in dictionary mode (many builtins): a cached slot must survive deletes and redefinition
    let cases: &[(&str, &str)] = &[
        ("var a1=1,a2=2;function f(){return a2} var r=[f(),f()];delete a1;r.push(f());r.join()", "2,2,2"),
        ("var x=5;function f(){return x} var r=[f()];delete globalThis.x;try{f();r.push('no')}catch(e){r.push('ref')}r.join()", "5,ref"),
        ("var y=1;function f(){return y} var r=[f(),f()];Object.defineProperty(globalThis,'y',{get:function(){return 9},configurable:true});r.push(f());r.join()", "1,1,9"),
        ("var z=1;function f(){return z} var s=0;for(var i=0;i<5;i++){s+=f();z=z+1}s", "15"),
    ];
    for (src, want) in cases {
        assert_eq!(run(src), *want, "{}", src);
    }
}
#[test]
fn flat_code_calls_and_fused_imm_compares() {
    // FL.J1.c.a: compare-with-literal jumps (non-int, NaN, -0, out-of-i16 literals), branchwise `return c?a:b`,
    // receiver-less calls setting `this`, and try/catch + getter re-entry over the flat code vector
    let cases: &[(&str, &str)] = &[
        ("var x=1.5,r=[];if(x<2)r.push('a');if(x<=1)r.push('b');if(!(x<1))r.push('c');r.join()", "a,c"),
        ("var n=NaN,r=[];if(n<2)r.push('a');if(!(n<2))r.push('b');if(n<=2)r.push('c');if(!(n<=2))r.push('d');r.join()", "b,d"),
        ("var s='1',r=[];if(s<2)r.push('a');if(s<=1)r.push('b');if('10'<9)r.push('c');r.join()", "a,b"),
        ("var u,r=[];if(u<0)r.push('a');if(!(u<=0))r.push('b');if(null<1)r.push('c');if(null<=0)r.push('d');r.join()", "b,c,d"),
        ("var r=[];for(var i=-5;i<=-3;i++)r.push(i);for(var j=0;j<32767;j+=10000)r.push(j);for(var k=0;k<40000;k+=20000)r.push(k);r.join()", "-5,-4,-3,0,10000,20000,30000,0,20000"),
        ("var r=[];for(var i=0.5;i<3;i++)r.push(i);r.join()", "0.5,1.5,2.5"),
        ("var a=2147483647,r=[];if(a<32767)r.push('x');if(!(a<=-32768))r.push('y');r.join()", "y"),
        ("var z=-0,r=[];if(z<0)r.push('a');if(z<=0)r.push('b');r.join()", "b"),
        ("function f(a){return a>1?'big':a<0?'neg':'small'} f(5)+f(-1)+f(0)", "bignegsmall"),
        ("function g(){try{return 1?2:3}finally{}} g()", "2"),
        ("function h(a){try{return a?a+1:0}catch(e){return 'e'}} h(0)+':'+h(4)", "0:5"),
        ("function t2(){\"use strict\";return this===undefined} t2()", "true"),
        ("var o={m:function(){return this===o}};o.m()", "true"),
        ("function thr(){throw 1} function c(){try{thr()}catch(e){return 'c'+e}} c()", "c1"),
        ("function d3(n){if(n<1)throw 'z';return d3(n-1)} function c2(){var r=[];for(var i=0;i<3;i++){try{d3(i)}catch(e){r.push(e+i)}}return r.join()} c2()", "z0,z1,z2"),
        ("function fib(n){return n<2?n:fib(n-1)+fib(n-2)} var o={get x(){return fib(10)}};o.x+fib(12)", "199"),
        ("var o={get x(){try{throw 2}catch(e){return e*fib(5)}}};function fib(n){return n<2?n:fib(n-1)+fib(n-2)} o.x", "10"),
        ("function C(a){this.a=a} function mk(){return new C(fib(6)).a} function fib(n){return n<2?n:fib(n-1)+fib(n-2)} mk()", "8"),
        ("var s=0;for(var i=0;i<100000;i++){s=s+i*3+0.5}s", "14999900000"),
        ("var s=0;for(var i=0;i<10;i++)s=s+2147483647;s", "21474836470"),
        ("var arr=[3,1,2];arr.sort(function(a,b){return a<b?-1:a>b?1:0});arr.join()", "1,2,3"),
        ("function rec(n){return n<=0?0:1+rec(n-1)} rec(5000)", "5000"),
    ];
    for (src, want) in cases {
        assert_eq!(run(src), *want, "{}", src);
    }
}
