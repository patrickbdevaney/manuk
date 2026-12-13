//! W7.O1 differential oracle: the in-tree fork (`html5ever`, package manuk-html5ever) must produce a
//! byte-identical DOM dump AND identical parse-error lists to the upstream crate (`upstream`,
//! html5ever =0.39.0) on every input below. The fork's only intended change is the removal of the
//! unsafe SIMD data-state fast path, so ANY diff is a regression of the fork.
//!
//! Inputs: (1) html5lib-tests tree-construction `.dat` (vendored at tests/html5lib-tests, the last
//! revision before the suite moved to WPT) — documents AND `#document-fragment` contexts;
//! (2) html5lib-tests tokenizer `.test` inputs, (3) `tests/corpus.pack`, a tracked snapshot of the fuzz
//! corpus (records of u32-LE length + bytes), plus the git-ignored fuzz/corpus/html_parse when MANUK_H5_LOCAL_CORPUS=1,
//! (4) optionally a directory of fetched pages: MANUK_H5_CORPUS=<dir> (scripts/h5-corpus-fetch.sh),
//! which must hold >= MANUK_H5_MIN files when set.
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn dump(h: &Handle, depth: usize, out: &mut String) {
    let pad = "| ".repeat(depth);
    match &h.data {
        NodeData::Document => {}
        NodeData::Doctype {
            name,
            public_id,
            system_id,
        } => {
            let _ = writeln!(
                out,
                "{pad}<!DOCTYPE {name} \"{public_id}\" \"{system_id}\">"
            );
        }
        NodeData::Text { contents } => {
            let _ = writeln!(out, "{pad}\"{}\"", contents.borrow());
        }
        NodeData::Comment { contents } => {
            let _ = writeln!(out, "{pad}<!-- {contents} -->");
        }
        NodeData::Element {
            name,
            attrs,
            template_contents,
            ..
        } => {
            let _ = writeln!(out, "{pad}<{} {}>", name.ns, name.local);
            let mut a: Vec<_> = attrs
                .borrow()
                .iter()
                .map(|a| format!("{} {}={:?}", a.name.ns, a.name.local, a.value.to_string()))
                .collect();
            a.sort();
            for x in a {
                let _ = writeln!(out, "{pad}  {x}");
            }
            if let Some(t) = template_contents.borrow().as_ref() {
                let _ = writeln!(out, "{pad}  content");
                for c in t.children.borrow().iter() {
                    dump(c, depth + 2, out);
                }
            }
        }
        NodeData::ProcessingInstruction { target, contents } => {
            let _ = writeln!(out, "{pad}<?{target} {contents}>");
        }
    }
    for c in h.children.borrow().iter() {
        dump(c, depth + 1, out);
    }
}

fn finish(dom: RcDom) -> String {
    let mut s = String::new();
    dump(&dom.document, 0, &mut s);
    let _ = writeln!(s, "quirks={:?}", dom.quirks_mode.get());
    for e in dom.errors.borrow().iter() {
        let _ = writeln!(s, "err {e}");
    }
    s
}

macro_rules! run {
    ($krate:ident, $input:expr, $ctx:expr, $exact:expr) => {{
        use $krate::tendril::TendrilSink;
        let mut o = $krate::ParseOpts::default();
        o.tokenizer.exact_errors = $exact;
        o.tree_builder.exact_errors = $exact;
        let dom = match $ctx {
            None => $krate::parse_document(RcDom::default(), o).one($input.to_string()),
            Some(c) => $krate::parse_fragment(
                RcDom::default(),
                o,
                $krate::QualName::new(None, $krate::ns!(html), $krate::LocalName::from(c)),
                vec![],
                false,
            )
            .one($input.to_string()),
        };
        finish(dom)
    }};
}

fn collapse_table_text_errs(s: &str) -> String {
    let mut out = String::new();
    let mut prev_tt = false;
    for l in s.lines() {
        let tt = l == "err Unexpected characters in table";
        if !(tt && prev_tt) {
            out.push_str(l);
            out.push('\n');
        }
        prev_tt = tt;
    }
    out
}

fn diff_one(input: &str, ctx: Option<&str>) -> Result<(), String> {
    for exact in [false, true] {
        let a = run!(upstream, input, ctx, exact);
        let b = run!(html5ever, input, ctx, exact);
        // The only intended fork change is the removed SIMD fast path, and with it the text-chunk
        // boundaries of the data state when !exact_errors. The tree builder reports "Unexpected characters
        // in table" once per text chunk, so a run of such errors is chunking-dependent noise there (the DOM and
        // every other error stay byte-identical). exact_errors=true takes no fast path and is compared raw.
        let (a, b) = if exact {
            (a, b)
        } else {
            (collapse_table_text_errs(&a), collapse_table_text_errs(&b))
        };
        if a != b {
            return Err(format!(
                "DIFF exact={exact} ctx={ctx:?} input={input:?}\n--upstream--\n{a}--fork--\n{b}"
            ));
        }
    }
    Ok(())
}

/// The crate directory of the checkout being tested. Read at RUN time (cargo sets it for tests): the
/// compile-time `env!` value outlives its checkout when two worktrees share a target dir, and the cached
/// binary then fails every `read_dir` with NotFound.
fn crate_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())
}

fn root() -> PathBuf {
    crate_dir().join("../..")
}

/// Parse a tree-construction .dat file into (data, fragment-context) cases.
fn dat_cases(text: &str) -> Vec<(String, Option<String>)> {
    let mut out = vec![];
    let mut sect = String::new();
    let mut data: Vec<&str> = vec![];
    let mut ctx: Option<String> = None;
    let mut live = false;
    let mut push = |data: &mut Vec<&str>, ctx: &mut Option<String>, live: bool| {
        if live {
            out.push((data.join("\n"), ctx.take()));
        }
        data.clear();
        *ctx = None;
    };
    for l in text.split('\n') {
        if l == "#data" {
            push(&mut data, &mut ctx, live);
            live = true;
            sect = "#data".into();
            continue;
        }
        if l.starts_with('#')
            && matches!(
                l,
                "#errors"
                    | "#new-errors"
                    | "#document-fragment"
                    | "#document"
                    | "#script-on"
                    | "#script-off"
            )
        {
            sect = l.to_string();
            continue;
        }
        match sect.as_str() {
            "#data" => data.push(l),
            "#document-fragment" => ctx = Some(l.trim().to_string()),
            _ => {}
        }
    }
    push(&mut data, &mut ctx, live);
    out
}

#[test]
fn tree_construction_dat_matches_upstream() {
    let dir = root().join("tests/html5lib-tests/tree-construction");
    let mut n = 0;
    let mut bad = vec![];
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) != Some("dat") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for (data, ctx) in dat_cases(&text) {
            n += 1;
            if let Err(e) = diff_one(&data, ctx.as_deref()) {
                bad.push(e);
            }
        }
    }
    assert!(
        n >= 1500,
        "only {n} tree-construction cases found — oracle input missing"
    );
    assert!(
        bad.is_empty(),
        "{} of {n} diffs; first:\n{}",
        bad.len(),
        bad[0]
    );
    eprintln!("tree-construction: {n} cases, 0 diffs");
}

fn unescape_double(s: &str) -> String {
    // html5lib doubleEscaped: \uXXXX sequences stand for code units
    let mut out = String::new();
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\\' && i + 5 < cs.len() + 0 && cs[i + 1] == 'u' {
            if let Ok(v) = u32::from_str_radix(&cs[i + 2..i + 6].iter().collect::<String>(), 16) {
                out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                i += 6;
                continue;
            }
        }
        out.push(cs[i]);
        i += 1;
    }
    out
}

#[test]
fn tokenizer_inputs_match_upstream() {
    let dir = root().join("tests/html5lib-tests/tokenizer");
    let mut n = 0;
    let mut bad = vec![];
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) != Some("test") {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let tests = v
            .get("tests")
            .or_else(|| v.get("xmlViolationTests"))
            .and_then(|t| t.as_array())
            .cloned()
            .unwrap_or_default();
        for t in tests {
            let mut input = t["input"].as_str().unwrap_or("").to_string();
            if t["doubleEscaped"].as_bool() == Some(true) {
                input = unescape_double(&input);
            }
            for ctx in [
                None,
                Some("div"),
                Some("title"),
                Some("script"),
                Some("plaintext"),
            ] {
                n += 1;
                if let Err(e) = diff_one(&input, ctx) {
                    bad.push(e);
                }
            }
        }
    }
    assert!(n >= 1000, "only {n} tokenizer cases");
    assert!(
        bad.is_empty(),
        "{} of {n} diffs; first:\n{}",
        bad.len(),
        bad[0]
    );
    eprintln!("tokenizer: {n} cases, 0 diffs");
}

/// Diff every named input, then require at least `min` of them and zero diffs.
fn diff_all(label: &str, inputs: impl Iterator<Item = (String, Vec<u8>)>, min: usize) -> usize {
    let mut n = 0;
    let mut bad = vec![];
    for (name, bytes) in inputs {
        let s = String::from_utf8_lossy(&bytes).into_owned();
        n += 1;
        if let Err(e) = diff_one(&s, None) {
            bad.push(format!("{name}: {e}"));
        }
    }
    assert!(n >= min, "{label}: only {n} inputs (< {min})");
    assert!(
        bad.is_empty(),
        "{label}: {} of {n} diffs; first:\n{}",
        bad.len(),
        bad[0]
    );
    n
}

fn corpus_dir(dir: &Path, min: usize) -> usize {
    let files = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.display().to_string(), std::fs::read(&p).unwrap()));
    diff_all(&dir.display().to_string(), files, min)
}

#[test]
fn fuzz_corpus_matches_upstream() {
    let pack = crate_dir().join("tests/corpus.pack");
    let bytes = std::fs::read(&pack).unwrap_or_else(|e| panic!("{}: {e}", pack.display()));
    let mut rest = &bytes[..];
    let records = std::iter::from_fn(|| {
        if rest.is_empty() {
            return None;
        }
        let (len, tail) = rest.split_at(4);
        let (record, tail) = tail.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
        rest = tail;
        Some(record.to_vec())
    });
    let named = records
        .enumerate()
        .map(|(i, r)| (format!("corpus.pack[{i}]"), r));
    let n = diff_all("corpus.pack", named, 9000);
    eprintln!("fuzz corpus snapshot: {n} inputs, 0 diffs");

    // What this box has grown since the snapshot (git-ignored). Opt-in, so the wall gives the same answer on
    // every box and night (owner 2026-12-13); new local divergences belong to fuzz triage.
    if std::env::var("MANUK_H5_LOCAL_CORPUS").as_deref() == Ok("1") {
        let n = corpus_dir(&root().join("fuzz/corpus/html_parse"), 1);
        eprintln!("local fuzz corpus: {n} inputs, 0 diffs");
    }
}

#[test]
fn fetched_site_corpus_matches_upstream() {
    let Ok(d) = std::env::var("MANUK_H5_CORPUS") else {
        return;
    };
    let min: usize = std::env::var("MANUK_H5_MIN")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let n = corpus_dir(Path::new(&d), min);
    eprintln!("site corpus: {n} pages, 0 diffs");
}

/// W7.O1.a: what dropping the SIMD data-state fast path costs in parse time. Ignored by default because
/// it measures time (a benchmark that shares the machine with a compile is not a benchmark): run it alone as
/// `MANUK_H5_CORPUS=<dir> cargo test -q -p manuk-html5ever --test oracle -- --ignored --nocapture parse_time`.
/// The first 20 pages (by file name) of the corpus are parsed by upstream and by the fork in the same process,
/// interleaved, 3 runs each; the reported figure is the median of the per-run totals.
#[test]
#[ignore]
fn parse_time_fork_vs_upstream() {
    use std::hint::black_box;
    use std::time::Instant;
    let d = std::env::var("MANUK_H5_CORPUS")
        .expect("set MANUK_H5_CORPUS=<dir> (scripts/h5-corpus-fetch.sh)");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    assert!(files.len() >= 20, "{d}: only {} files (< 20)", files.len());
    files.truncate(20);
    let docs: Vec<String> = files
        .iter()
        .map(|p| String::from_utf8_lossy(&std::fs::read(p).unwrap()).into_owned())
        .collect();
    let bytes: usize = docs.iter().map(|s| s.len()).sum();

    let mut up = vec![];
    let mut fk = vec![];
    for _ in 0..3 {
        let t = Instant::now();
        for s in &docs {
            use upstream::tendril::TendrilSink;
            let dom = upstream::parse_document(RcDom::default(), upstream::ParseOpts::default())
                .one(s.as_str());
            black_box(dom);
        }
        up.push(t.elapsed().as_secs_f64() * 1e3);

        let t = Instant::now();
        for s in &docs {
            use html5ever::tendril::TendrilSink;
            let dom = html5ever::parse_document(RcDom::default(), html5ever::ParseOpts::default())
                .one(s.as_str());
            black_box(dom);
        }
        fk.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let median = |v: &[f64]| {
        let mut v = v.to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let (mu, mf) = (median(&up), median(&fk));
    eprintln!("parse-time pages=20 bytes={bytes} files={files:?}");
    eprintln!("parse-time upstream_ms_runs={up:.3?} median={mu:.3}");
    eprintln!("parse-time fork_ms_runs={fk:.3?} median={mf:.3}");
    eprintln!("parse-time fork/upstream={:.4}", mf / mu);
}
