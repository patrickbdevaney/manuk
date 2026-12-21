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
