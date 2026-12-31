//! FL.H1.6.b — the shadow tree boundary in the shipping (Stylo) cascade. Every expected number is
//! Chrome 145.0.7632.116 on the same markup.
//!
//! 1. `:host` (and `::slotted()`) matched nothing in the rule index.
//! 2. Document rules reached into shadow trees, and shadow rules' ancestors climbed out of them.
//! 3. `shadowRoot.innerHTML =` deleted the adopted sheets, which were a child `<style>` node.

use std::collections::HashMap;

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head>
<style>
  body { margin:0 } p { margin: 0 }
  .doc { width: 33px }
  .wrap .deep { width: 34px }
  div p { height: 35px }
  #outer { width: 120px }
  .doc::before { content: "y"; display: block }
  #before::before { content: none }
</style>
<link rel="stylesheet" href="doc.css">
</head><body>
<div id="plain"></div>
<div id="fn" class="on"></div>
<div id="outer"></div>
<div id="inline" style="width:130px"></div>
<div id="imp" style="width:140px !important"></div>
<div id="star"></div>
<div id="before"></div>
<div id="slot"><p class="s">s</p><span>t</span></div>
<div id="pierce" class="wrap"></div>
<div id="link"></div>
<div class="linkleak" id="leak">x</div>
<div id="adopt"></div>
<div id="order"></div>
<script>
function sh(id, html) {
  var r = document.getElementById(id).attachShadow({mode:'open'});
  r.innerHTML = html;
  return r;
}
sh('plain', '<style>:host{display:block;width:100px}</style><div id="plain-i">x</div>');
sh('fn', '<style>:host(.on){display:block;width:101px} :host(.off){height:999px} :host(.on) .i{width:41px} :host > .j{width:42px}</style><div class="i" id="fn-i">x</div><div class="j" id="fn-j">x</div>');
sh('outer', '<style>:host{display:block;width:100px;height:21px}</style>');
sh('inline', '<style>:host{display:block;width:100px;height:5px}</style>');
sh('imp', '<style>:host{display:block;width:102px !important;height:5px}</style>');
sh('star', '<style>*{width:43px} div{height:44px}</style><div id="star-i">x</div>');
sh('before', '<style>:host{display:block;width:200px}:host::before{content:"a";display:block} :host::after{content:"b";display:block}</style><span>x</span>');
sh('slot', '<style>::slotted(.s){width:49px} .inner ::slotted(span){display:block;width:50px}</style><div class="inner"><slot></slot></div>');

sh('pierce', '<style>div p{color:rgb(1,2,3)} .wrap .i{width:45px}</style><div class="doc" id="p-doc">x</div><div class="deep" id="p-deep">x</div><div><p id="p-pp">x</p></div><p id="p-bare">x</p><div class="i" id="p-i">x</div>');
sh('link', '<link rel="stylesheet" href="shadow.css"><div class="l doc" id="link-l">x</div>');

var s = new CSSStyleSheet(); s.replaceSync('.a{width:46px}');
var a = document.getElementById('adopt').attachShadow({mode:'open'});
a.adoptedStyleSheets = [s];
a.innerHTML = '<div class="a" id="adopt-a">x</div>';
var s2 = new CSSStyleSheet(); s2.replaceSync('.a{width:48px}');
var o = sh('order', '<style>.a{width:47px}</style><div class="a" id="order-a">x</div>');
o.adoptedStyleSheets = [s2];
document.body.setAttribute('data-adopt', a.childNodes.length + ' ' + a.adoptedStyleSheets.length);
</script></body></html>"##;

#[test]
fn the_shadow_boundary_cascades_as_chrome_does() {
    let fonts = FontContext::new();
    let base = "https://fl-h16b.test/";
    let mut page = manuk_page::Page::load(HTML, base, &fonts, 800.0);
    let external: HashMap<String, String> = [
        ("doc.css", "#nothing { width: 1px }"),
        (
            "shadow.css",
            ".l { height: 53px } .linkleak { height: 1px }",
        ),
    ]
    .iter()
    .map(|(u, c)| (format!("{base}{u}"), c.to_string()))
    .collect();
    page.apply_stylesheets(&external, &fonts, 800.0);

    let dom = page.dom();
    let rects = page.node_rects();
    let mut ids = HashMap::new();
    let roots = std::iter::once(dom.root()).chain(dom.all_shadow_roots());
    for n in roots.flat_map(|r| dom.descendants(r)) {
        if let Some(id) = dom.element(n).and_then(|e| e.attr("id")) {
            ids.insert(id.to_string(), n);
        }
    }
    let width = |id: &str| rects[&ids[id]].width;
    let height = |id: &str| rects[&ids[id]].height;

    let mut wrong = Vec::new();
    let mut check = |what: &str, got: f32, chrome: f32| {
        if got != chrome {
            wrong.push(format!("{what}: {got}, Chrome {chrome}"));
        }
    };
    // Gap 1 — :host and ::slotted().
    check(":host width", width("plain"), 100.0);
    check(":host does not restyle its tree", width("plain-i"), 100.0);
    check(":host(.on) width", width("fn"), 101.0);
    check(":host(.on) .i", width("fn-i"), 41.0);
    check(":host > .j", width("fn-j"), 42.0);
    check("document rule beats :host", width("outer"), 120.0);
    check(":host where the document is silent", height("outer"), 21.0);
    check("style= beats :host", width("inline"), 130.0);
    check(
        ":host !important beats outer !important",
        width("imp"),
        102.0,
    );
    check("* in a shadow sheet misses the host", width("star"), 800.0);
    check("* in a shadow sheet styles the tree", width("star-i"), 43.0);
    check(
        ":host::after, outer beats :host::before",
        height("before"),
        36.0,
    );
    let light = |sel: &str| rects[&manuk_css::query_selector_all(dom, dom.root(), sel)[0]];
    check("::slotted(.s)", light("#slot > p").width, 49.0);
    check(".inner ::slotted(span)", light("#slot > span").width, 50.0);
    // Gap 2 — the boundary.
    check("document .doc stays out", width("p-doc"), 800.0);
    check("document .wrap .deep stays out", width("p-deep"), 800.0);
    check("document div p stays out", height("p-pp"), 18.0);
    check("document .doc::before stays out", height("p-doc"), 18.0);
    check("shadow .wrap .i cannot see the host", width("p-i"), 800.0);
    check("shadow <link> styles its tree", height("link-l"), 53.0);
    check(
        "document .doc stays out of the link's tree",
        width("link-l"),
        800.0,
    );
    check("shadow <link> stays in its tree", height("leak"), 18.0);
    // Gap 3 — adopted sheets.
    check("adopted survives innerHTML=", width("adopt-a"), 46.0);
    check("adopted cascades after <style>", width("order-a"), 48.0);
    let color = |id: &str| page.styles_of(ids[id]).unwrap().color;
    let (pp, bare) = (color("p-pp"), color("p-bare"));
    check(
        "shadow div p matches inside",
        pp.r as f32 * 100.0 + pp.b as f32,
        103.0,
    );
    check(
        "shadow div p cannot climb to the host",
        bare.r as f32 + bare.b as f32,
        0.0,
    );
    let body = manuk_css::query_selector_all(dom, dom.root(), "body")[0];
    let seen = dom.element(body).unwrap().attr("data-adopt");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(seen, Some("1 1"), "adopted sheets show as child nodes");
}
