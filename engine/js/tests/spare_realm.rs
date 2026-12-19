//! FL.P1.1.b gate: a realm built while another page is live and adopted by the next load is indistinguishable
//! from a realm built at that load, and the live page does not notice the build.
//!
//! One SpiderMonkey runtime per process, hence one test function. Red cases inside it: a stale spare
//! (`MANUK_SPARE_REALM_MUTATE=stale`: the swap forgets to rebind the location) must change the snapshot.
#![cfg(feature = "_sm")]

use manuk_dom::{Dom, NodeId};
use std::collections::{HashMap, HashSet};

struct Page {
    dom: Dom,
    out: NodeId,
    sc: NodeId,
}

fn page(script: &str) -> Page {
    let mut dom = Dom::new();
    let html = dom.create_element("html");
    let body = dom.create_element("body");
    let out = dom.create_element("pre");
    dom.set_attr(out, "id", "out");
    let sc = dom.create_element("script");
    dom.append_child(dom.root(), html);
    dom.append_child(html, body);
    dom.append_child(body, out);
    dom.append_child(body, sc);
    let t = dom.create_text(script);
    dom.append_child(sc, t);
    Page { dom, out, sc }
}

/// Everything about the realm a page script can read at load time that is not a clock.
const SNAPSHOT: &str = "(function(){var o={};\
  var names=Object.getOwnPropertyNames(globalThis).filter(function(n){return n.indexOf('__')!==0}).sort();\
  o.names=names.length;o.types=names.map(function(n){try{return n+':'+typeof globalThis[n]}catch(e){return n+':throws'}}).join(',');\
  o.loc={href:location.href,origin:location.origin,host:location.host,path:location.pathname,search:location.search,hash:location.hash,proto:location.protocol};\
  o.doc={url:document.URL,uri:document.documentURI,base:document.baseURI,dloc:document.location.href,domain:document.domain,rs:document.readyState,title:document.title};\
  o.nav={ua:navigator.userAgent,plat:navigator.platform,lang:navigator.language,hc:typeof navigator.hardwareConcurrency};\
  o.vp=[innerWidth,innerHeight,devicePixelRatio,outerWidth];\
  o.hist=[history.length,String(history.state)];\
  o.perf=[performance.now()<200,Math.abs(performance.timeOrigin-Date.now())<200];\
  o.mq=matchMedia('(min-width: 100px)').matches;\
  o.name=window.name;o.opener=String(window.opener);o.top=(window.top===window);\
  o.ss=sessionStorage.length;\
  document.getElementById('out').textContent=JSON.stringify(o);})();";

fn load(url: &str, layout: &HashMap<NodeId, [f32; 4]>) -> (Page, manuk_js::PageContext) {
    let styles = manuk_css::StyleMap::default();
    let mut p = page(SNAPSHOT);
    let (ctx, n) =
        manuk_js::load_document(&mut p.dom, url, layout, &styles, HashSet::new()).unwrap();
    assert_eq!(n, 1);
    let _ = (p.sc,);
    (p, ctx)
}

fn snap(p: &Page) -> String {
    p.dom.text_content(p.out)
}

#[test]
fn a_spare_realm_is_adopted_and_indistinguishable() {
    let layout: HashMap<NodeId, [f32; 4]> = HashMap::new();
    let styles = manuk_css::StyleMap::default();
    std::env::remove_var("MANUK_SPARE_REALM_MUTATE");
    std::env::remove_var("MANUK_SPARE_REALM");

    // The reference: realms built at load, no spare anywhere.
    manuk_js::drop_spare_realm();
    assert!(!manuk_js::spare_realm_ready());
    let (ref1, _c1) = load("https://one.example/a/b?q=1#h", &layout);
    let (ref2, _c2) = load("http://two.example:8080/x", &layout);
    let (s1, s2) = (snap(&ref1), snap(&ref2));
    assert!(
        s1.contains("one.example") && s1.contains("\"perf\":[true,true]"),
        "{s1}"
    );

    // A live page A; build the spare under it; A must be untouched by the build.
    let mut a = page("window.__mark='A'; setTimeout(function(){},5000);");
    let (ctx_a, _) = manuk_js::load_document(
        &mut a.dom,
        "https://a.example/live",
        &layout,
        &styles,
        HashSet::new(),
    )
    .unwrap();
    let probe = "document.getElementById('out').textContent=location.href+'|'+window.__mark";
    manuk_js::eval_in_page(&ctx_a, &mut a.dom, probe, &layout, &styles, None).unwrap();
    let a_before = a.dom.text_content(a.out);
    assert_eq!(a_before, "https://a.example/live|A");
    assert!(manuk_js::build_spare_realm());
    assert!(manuk_js::spare_realm_ready());
    // Let the spare age: the page's clock must start at ITS load, not at the spare's build.
    std::thread::sleep(std::time::Duration::from_millis(400));
    manuk_js::eval_in_page(&ctx_a, &mut a.dom, probe, &layout, &styles, None).unwrap();
    assert_eq!(
        a.dom.text_content(a.out),
        a_before,
        "the spare build disturbed the live page"
    );

    // Adopt it: the page loaded now must read exactly what the reference read.
    let (b1, _cb1) = load("https://one.example/a/b?q=1#h", &layout);
    assert!(
        !manuk_js::spare_realm_ready(),
        "the swap must consume the spare"
    );
    assert_eq!(snap(&b1), s1, "adopted spare differs from a fresh build");

    // A second consecutive navigation: a new spare, adopted again.
    assert!(manuk_js::build_spare_realm());
    std::thread::sleep(std::time::Duration::from_millis(250));
    let (b2, _cb2) = load("http://two.example:8080/x", &layout);
    assert_eq!(
        snap(&b2),
        s2,
        "second adopted spare differs from a fresh build"
    );
    // And A still answers after both swaps.
    manuk_js::eval_in_page(&ctx_a, &mut a.dom, probe, &layout, &styles, None).unwrap();
    assert_eq!(a.dom.text_content(a.out), a_before);

    // Off switch: nothing is built, loads are unchanged.
    std::env::set_var("MANUK_SPARE_REALM", "0");
    assert!(!manuk_js::build_spare_realm());
    let (b3, _c3) = load("https://one.example/a/b?q=1#h", &layout);
    assert_eq!(snap(&b3), s1);
    std::env::remove_var("MANUK_SPARE_REALM");

    // Mutant: a swap that forgets to rebind the location is visible (this is what the equality guards).
    std::env::set_var("MANUK_SPARE_REALM_MUTATE", "stale");
    assert!(manuk_js::build_spare_realm());
    let (m, _cm) = load("https://one.example/a/b?q=1#h", &layout);
    std::env::remove_var("MANUK_SPARE_REALM_MUTATE");
    assert_ne!(snap(&m), s1, "mutant (stale spare) was not detected");
    assert!(snap(&m).contains("about:blank"), "{}", snap(&m));
}
