//! FL.D1.1.a.d: regular expressions. `regex.tsv` is `source<TAB>String(eval(source))` as recorded from
//! node (V8 12.4), with `\\`, `\n`, `\t`, `\r` escaped. The rest are the bounds page text must not escape.
use ownjs::Vm;
use std::time::Instant;
fn run(src: &str) -> String {
    let mut vm = Vm::new();
    match vm.eval(src) {
        Ok(v) => vm.to_string(v),
        Err(e) => format!("ERR {}", e),
    }
}
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        out.push(match it.next() {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            x => x.unwrap_or('\\'),
        });
    }
    out
}
#[test]
fn regex_matches_node() {
    let cases: Vec<(String, String)> = include_str!("regex.tsv")
        .lines()
        .map(|l| {
            let (s, w) = l.split_once('\t').expect("tab");
            (unescape(s), unescape(w))
        })
        .collect();
    assert!(cases.len() >= 40, "only {} cases", cases.len());
    let bad: Vec<String> = cases
        .iter()
        .filter_map(|(s, w)| {
            let got = run(s);
            (got != *w).then(|| format!("{} => got {:?} want {:?}", s, got, w))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{}/{} failed\n{}",
        bad.len(),
        cases.len(),
        bad.join("\n")
    );
}
/// I6: hostile patterns over 1 MB end (with a catchable RangeError when too costly), never hang.
#[test]
fn backtracking_is_bounded_on_a_megabyte() {
    let big = "var s='a';for(var i=0;i<20;i++){s+=s} s+='!';";
    let hostile = [
        "/(a+)+$/.test(s)",
        "/(a|a)*$/.test(s)",
        "/(?:a|b|ab)*c/.test(s)",
        "/a*a*a*a*a*b/.test(s)",
        "/(.*)*x/.test(s)",
        "s.replace(/a*b|a/g,'')",
        "s.split(/a*b/).length",
        "s.match(/a*b|a/g).length",
        "/(a*)*\\1x/.test(s)",
        "/(?=(a+)+b)/.test(s)",
        "/[^!]*$/.test(s)",
    ];
    for h in hostile {
        let t = Instant::now();
        let got = run(&format!(
            "{big}var r;try{{ {h};r='done' }}catch(e){{r=e.name}} r"
        ));
        let secs = t.elapsed().as_secs_f64();
        assert!(got == "done" || got == "RangeError", "{h} => {got}");
        assert!(secs < 30.0, "{h} took {secs:.1}s");
    }
    // the budget is a bound, not a blanket refusal: linear work over 1 MB still completes
    let t = Instant::now();
    let got = run(&format!(
        "{big}[s.replace(/a/g,'b').length, /[^x]*$/.exec(s).index, /!$/.test(s), /(?:a)+!/.exec(s)[0].length].join()"
    ));
    assert_eq!(got, "1048577,0,true,1048577");
    assert!(t.elapsed().as_secs_f64() < 30.0);
}
#[test]
fn hostile_patterns_are_rejected_not_crashed() {
    for p in [
        "'('.repeat(100000)",
        "'(?:'.repeat(300)+')'.repeat(300)",
        "'((a{1000}b){1000}c){1000}'",
        "'(?:ab){1000000000}'",
        "'a'.repeat(200000)",
    ] {
        assert_eq!(
            run(&format!(
                "var r;try{{new RegExp({p});r='built'}}catch(e){{r=e.name}}r"
            )),
            "SyntaxError",
            "{p}"
        );
    }
    assert_eq!(run("/(?:(?:(?:){1000}){1000}){1000}x/.test('x')"), "true");
    // a bad literal is an early error: nothing before it runs
    assert!(run("var a=1; /(/").starts_with("ERR SyntaxError"));
}
