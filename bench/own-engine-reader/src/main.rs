// W7.T2.a: headless-reader parity arm. Parses an HTML file with manuk-html, runs its <script>s under Boa 0.22 with the
// minimal DOM in prelude.js, drains a virtual-clock timer queue, then prints manuk-a11y's tree as JSON (role/name/state).
// usage: own-engine-reader <file.html> [--break-binding]   (--break-binding: getElementById always misses)
#![forbid(unsafe_code)]
use boa_engine::{js_string, Context, JsValue, NativeFunction, Source};
use manuk_dom::{Dom, NodeData, NodeId};
use std::cell::RefCell;
use std::path::PathBuf;

thread_local! {
    static DOM: RefCell<Dom> = RefCell::new(Dom::new());
    static DIR: RefCell<PathBuf> = RefCell::new(PathBuf::new());
    static BREAK: RefCell<bool> = RefCell::new(false);
}
fn nid(i: i32) -> Option<NodeId> {
    DOM.with(|d| { let d = d.borrow(); if i < 0 { None } else { d.id_at_index(i as usize) } })
}
fn idx(n: NodeId) -> i32 { n.index() as i32 }
fn sarg(a: &[JsValue], i: usize, c: &mut Context) -> String {
    a.get(i).map(|v| v.to_string(c).map(|s| s.to_std_string_escaped()).unwrap_or_default()).unwrap_or_default()
}
fn narg(a: &[JsValue], i: usize) -> i32 { a.get(i).and_then(|v| v.as_number()).map(|n| n as i32).unwrap_or(-1) }
macro_rules! native { ($c:expr, $name:literal, |$a:ident, $cx:ident| $body:expr) => {{
    fn f(_t: &JsValue, $a: &[JsValue], $cx: &mut Context) -> boa_engine::JsResult<JsValue> { Ok($body) }
    $c.register_global_callable(boa_engine::JsString::from($name), 0, NativeFunction::from_fn_ptr(f)).unwrap();
}}; }
fn ids_str(v: Vec<NodeId>) -> JsValue { JsValue::from(boa_engine::JsString::from(v.iter().map(|n| idx(*n).to_string()).collect::<Vec<_>>().join(","))) }
fn s(v: String) -> JsValue { JsValue::from(boa_engine::JsString::from(v)) }

fn setup(c: &mut Context) {
    native!(c, "__gid", |a, cx| { let id = sarg(a, 0, cx);
        if BREAK.with(|b| *b.borrow()) { JsValue::from(-1) } else {
        DOM.with(|d| { let d = d.borrow(); JsValue::from(d.get_element_by_id(d.root(), &id).map(idx).unwrap_or(-1)) }) } });
    native!(c, "__create", |a, cx| { let t = sarg(a, 0, cx); DOM.with(|d| JsValue::from(idx(d.borrow_mut().create_element(t)))) });
    native!(c, "__ctext", |a, cx| { let t = sarg(a, 0, cx); DOM.with(|d| JsValue::from(idx(d.borrow_mut().create_text(t)))) });
    native!(c, "__append", |a, _cx| { if let (Some(p), Some(ch)) = (nid(narg(a, 0)), nid(narg(a, 1))) { DOM.with(|d| d.borrow_mut().append_child(p, ch)); } JsValue::undefined() });
    native!(c, "__gettext", |a, _cx| s(nid(narg(a, 0)).map(|n| DOM.with(|d| d.borrow().text_content(n))).unwrap_or_default()));
    native!(c, "__settext", |a, cx| { let t = sarg(a, 1, cx);
        if let Some(n) = nid(narg(a, 0)) { DOM.with(|d| { let mut d = d.borrow_mut();
            let kids: Vec<NodeId> = d.children(n).collect();
            for k in kids { d.remove_child(n, k); }
            let tn = d.create_text(t); d.append_child(n, tn); }); }
        JsValue::undefined() });
    native!(c, "__getattr", |a, cx| { let k = sarg(a, 1, cx);
        match nid(narg(a, 0)).and_then(|n| DOM.with(|d| d.borrow().element(n).and_then(|e| e.attr(&k).map(String::from)))) { Some(v) => s(v), None => JsValue::undefined() } });
    native!(c, "__setattr", |a, cx| { let (k, v) = (sarg(a, 1, cx), sarg(a, 2, cx));
        if let Some(n) = nid(narg(a, 0)) { DOM.with(|d| d.borrow_mut().set_attr(n, k, v)); } JsValue::undefined() });
    native!(c, "__tag", |a, _cx| s(nid(narg(a, 0)).and_then(|n| DOM.with(|d| d.borrow().tag_name(n).map(String::from))).unwrap_or_default()));
    native!(c, "__kids", |a, _cx| ids_str(nid(narg(a, 0)).map(|n| DOM.with(|d| d.borrow().children(n).filter(|k| d_is_el(*k)).collect())).unwrap_or_default()));
    native!(c, "__bytag", |a, cx| { let t = sarg(a, 1, cx);
        ids_str(nid(narg(a, 0)).map(|n| DOM.with(|d| { let d = d.borrow(); d.descendants(n).filter(|k| d.tag_name(*k) == Some(t.as_str())).collect() })).unwrap_or_default()) });
    native!(c, "__first", |a, cx| { let t = sarg(a, 0, cx);
        DOM.with(|d| { let d = d.borrow(); JsValue::from(d.descendants(d.root()).find(|k| d.tag_name(*k) == Some(t.as_str())).map(idx).unwrap_or(-1)) }) });
    native!(c, "__readfile", |a, cx| { let n = sarg(a, 0, cx);
        let p = DIR.with(|d| d.borrow().join(n.split('?').next().unwrap_or(""))); match std::fs::read_to_string(p) { Ok(t) => s(t), Err(_) => JsValue::null() } });
    native!(c, "__log", |a, cx| { eprintln!("{}", sarg(a, 0, cx)); JsValue::undefined() });
}
fn d_is_el(n: NodeId) -> bool { DOM.with(|d| d.borrow().tag_name(n).is_some()) }

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = PathBuf::from(&a[1]);
    BREAK.with(|b| *b.borrow_mut() = a.iter().any(|x| x == "--break-binding"));
    DIR.with(|d| *d.borrow_mut() = path.parent().unwrap().to_path_buf());
    let html = std::fs::read_to_string(&path).expect("read");
    DOM.with(|d| *d.borrow_mut() = manuk_html::parse(&html));
    let mut c = Context::default();
    setup(&mut c);
    c.eval(Source::from_bytes(include_str!("prelude.js"))).expect("prelude");
    // Scripts in document order.
    let scripts: Vec<(Option<String>, String)> = DOM.with(|d| { let d = d.borrow();
        d.descendants(d.root()).filter(|n| d.tag_name(*n) == Some("script"))
            .map(|n| (d.element(n).and_then(|e| e.attr("src").map(String::from)), d.text_content(n))).collect() });
    let mut errs = 0;
    for (src, inline) in scripts {
        let code = match src { Some(u) => std::fs::read_to_string(DIR.with(|d| d.borrow().join(u))).unwrap_or_default(), None => inline };
        if let Err(e) = c.eval(Source::from_bytes(&code)) { eprintln!("script error: {e}"); errs += 1; }
        let _ = c.run_jobs();
    }
    // Drain the virtual-clock queue (bounded).
    for _ in 0..10_000 {
        let more = c.eval(Source::from_bytes("__step()")).ok().and_then(|v| v.as_boolean()).unwrap_or(false);
        let _ = c.run_jobs();
        if !more { break; }
    }
    let _ = js_string!("");
    let tree = DOM.with(|d| manuk_a11y::build_tree(&d.borrow()));
    let nodes: Vec<serde_json::Value> = tree.iter().map(|n| serde_json::json!({"role": n.role.as_str(), "name": n.name, "state": n.state.render()})).collect();
    eprintln!("script_errors\t{errs}");
    println!("{}", serde_json::to_string(&nodes).unwrap());
    let _ = NodeData::Document;
}
