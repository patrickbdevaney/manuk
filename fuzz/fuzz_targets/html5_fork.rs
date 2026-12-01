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
    for e in dom.errors.borrow().iter() { s.push_str(&format!("e{e}\n")); }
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
