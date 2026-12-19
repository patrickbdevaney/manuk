//! FL.P1.1.a gate: building a second JS realm on a thread while page A is live must not change what A
//! sees (location.href, pending timers, onclick dispatch, scrollY, getBoundingClientRect).
//!
//! The control at the end builds the same realm through the UNGUARDED `load_document` and requires A to
//! be visibly clobbered, so the equality above is shown able to go red (a guard that restored nothing
//! would fail the first assertion; a probe that cannot see clobbering would fail the second).
//! One SpiderMonkey runtime per process, hence a single test function.
#![cfg(feature = "_sm")]

use manuk_dom::{Dom, NodeId};
use std::collections::{HashMap, HashSet};

struct Page {
    dom: Dom,
    btn: NodeId,
    out: NodeId,
    sc: NodeId,
}

fn page() -> Page {
    let mut dom = Dom::new();
    let html = dom.create_element("html");
    let body = dom.create_element("body");
    let btn = dom.create_element("button");
    dom.set_attr(btn, "id", "b");
    let out = dom.create_element("pre");
    dom.set_attr(out, "id", "out");
    let sc = dom.create_element("script");
    dom.append_child(dom.root(), html);
    dom.append_child(html, body);
    dom.append_child(body, btn);
    dom.append_child(body, out);
    dom.append_child(body, sc);
    Page { dom, btn, out, sc }
}

fn set_script(p: &mut Page, src: &str) {
    let t = p.dom.create_text(src);
    p.dom.append_child(p.sc, t);
}

const A_SCRIPT: &str = "document.getElementById('b').onclick=function(){window.__hit=(window.__hit||0)+1};\
                        window.__mark='A'; sessionStorage.setItem('k','A-origin'); setTimeout(function(){window.__fired=1},5000);";
const B_SCRIPT: &str = "document.getElementById('b').onclick=function(){window.__hit=-99};\
                        window.__mark='B'; setTimeout(function(){},7777); setTimeout(function(){},8888);";

/// One observation of page A: everything the gate names, as a string.
fn observe(
    a: &mut Page,
    ctx: &manuk_js::PageContext,
    layout: &HashMap<NodeId, [f32; 4]>,
) -> String {
    let styles = manuk_css::StyleMap::default();
    let probe = "var b=document.getElementById('b');var h0=window.__hit||0;\
        var r=b.getBoundingClientRect();\
        document.getElementById('out').textContent=JSON.stringify({href:location.href,mark:window.__mark,store:sessionStorage.getItem('k'),\
        scrollY:window.scrollY,top:r.top,left:r.left,w:r.width,h:r.height,h0:h0});";
    manuk_js::eval_in_page(ctx, &mut a.dom, probe, layout, &styles, None).unwrap();
    let before = a.dom.text_content(a.out);
    manuk_js::dispatch_event(ctx, &mut a.dom, a.btn, "click", layout, &styles).unwrap();
    manuk_js::eval_in_page(
        ctx,
        &mut a.dom,
        "document.getElementById('out').textContent=String((window.__hit||0))",
        layout,
        &styles,
        None,
    )
    .unwrap();
    let hit = a.dom.text_content(a.out);
    // the click bumps __hit by exactly one when A's own handler is the live one
    let h0: i64 = serde_json::from_str::<serde_json::Value>(&before).unwrap()["h0"]
        .as_i64()
        .unwrap();
    let delta = hit.parse::<i64>().unwrap() - h0;
    let mut v: serde_json::Value = serde_json::from_str(&before).unwrap();
    v.as_object_mut().unwrap().remove("h0");
    format!(
        "{v} clickDelta={delta} pending={:?}",
        manuk_js::pending_work(ctx).0
    )
}

#[test]
fn building_a_second_realm_leaves_the_live_page_alone() {
    let layout: HashMap<NodeId, [f32; 4]> = HashMap::new();
    let styles = manuk_css::StyleMap::default();
    let mut a = page();
    set_script(&mut a, A_SCRIPT);
    let mut lay_a = layout.clone();
    lay_a.insert(a.btn, [10.0, 220.0, 100.0, 30.0]);
    let (ctx_a, _) = manuk_js::load_document(
        &mut a.dom,
        "https://a.example/page",
        &lay_a,
        &styles,
        HashSet::new(),
    )
    .unwrap();
    manuk_js::set_view_state(0.0, 120.0, None);
    let before = observe(&mut a, &ctx_a, &lay_a);
    eprintln!("before: {before}");
    assert!(before.contains("https://a.example/page") && before.contains("\"scrollY\":120"));
    assert!(before.contains("A-origin"), "{before}");
    assert!(
        before.contains("clickDelta=1") && before.contains("[5000]"),
        "{before}"
    );
    assert!(before.contains("\"top\":100"), "{before}");

    // Build page B's realm while A is live. A's scroll offset is the thread state at risk.
    let mut b = page();
    set_script(&mut b, B_SCRIPT);
    let (ctx_b, _) = manuk_js::load_document_preserving(
        &mut b.dom,
        "https://b.example/other",
        &layout,
        &styles,
        HashSet::new(),
    )
    .unwrap();
    let after = observe(&mut a, &ctx_a, &lay_a);
    eprintln!("after:  {after}");
    // `before` already dispatched one click, so only the delta, not the absolute count, is comparable.
    assert_eq!(
        before, after,
        "building a spare realm changed the live page"
    );

    // Control: the unguarded loader must be visibly destructive, or the equality above proves nothing.
    let (_ctx_c, _) = manuk_js::load_document(
        &mut b.dom,
        "https://c.example/clobber",
        &layout,
        &styles,
        HashSet::new(),
    )
    .unwrap();
    let clobbered = observe(&mut a, &ctx_a, &lay_a);
    eprintln!("clobbered: {clobbered}");
    assert_ne!(
        before, clobbered,
        "control: an unguarded build left A unchanged; the probe is blind"
    );
    drop(ctx_b);
}
