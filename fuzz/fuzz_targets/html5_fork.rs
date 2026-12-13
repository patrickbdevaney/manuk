#![no_main]
// W7.O1: differential fuzz of the in-tree html5ever fork against upstream html5ever 0.39.0.
// Any input where the two disagree on the DOM dump or parse-error list is a bug in the fork.
use libfuzzer_sys::fuzz_target;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

fn dump(h: &Handle, d: usize, o: &mut String) {
    use std::fmt::Write;
    match &h.data {
        NodeData::Text { contents } => { let _ = writeln!(o, "{d}T{:?}", contents.borrow().to_string()); }
        NodeData::Comment { contents } => { let _ = writeln!(o, "{d}C{contents:?}"); }
        NodeData::Doctype { name, public_id, system_id } => { let _ = writeln!(o, "{d}D{name} {public_id} {system_id}"); }
        NodeData::Element { name, attrs, .. } => {
            let _ = write!(o, "{d}E{} {}", name.ns, name.local);
            for a in attrs.borrow().iter() { let _ = write!(o, " {}={:?}", a.name.local, a.value.to_string()); }
            o.push('\n');
        }
        _ => {}
    }
    for c in h.children.borrow().iter() { dump(c, d + 1, o); }
}
fn fin(dom: RcDom) -> String {
    let mut s = String::new();
    dump(&dom.document, 0, &mut s);
    s.push_str(&format!("q{:?}\n", dom.quirks_mode.get()));
    // Named rule "table-text repeat" (the same one as `collapse_table_text_errs` in engine/html5ever/tests/oracle.rs):
    // the tree builder reports TABLE_TEXT once per text chunk, and the fork removed upstream's SIMD data-state fast
    // path (W7.O1), which chunks differently. Triage W7.S5.e.a / W7.S5.t.html5_fork.20261211: every nightly artifact
    // was that one thing. So consecutive repeats of THAT error are collapsed; tree, quirks mode, every other error and
    // the error order stay exact. FORK_STRICT_ERRORS=1 restores the byte-exact comparison.
    const TABLE_TEXT: &str = "Unexpected characters in table";
    let strict = std::env::var_os("FORK_STRICT_ERRORS").is_some();
    let mut prev_table_text = false;
    for e in dom.errors.borrow().iter() {
        let table_text = e.as_ref() == TABLE_TEXT;
        if strict || !(table_text && prev_table_text) {
            s.push_str(&format!("e{e}\n"));
        }
        prev_table_text = table_text;
    }
    s
}
macro_rules! run {
    ($k:ident, $s:expr) => {{
        use $k::tendril::TendrilSink;
        fin($k::parse_document(RcDom::default(), $k::ParseOpts::default()).one($s.to_string()))
    }};
}
fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    assert_eq!(run!(upstream_html5ever, s), run!(html5ever, s));
});
