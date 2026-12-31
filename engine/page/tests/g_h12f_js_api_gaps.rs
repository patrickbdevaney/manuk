//! **G_H12F_JS_API_GAPS — the census J-cluster APIs (FL.H1.2.f): h02 `onload` assignment, h54
//! `getRandomValues` on a typed-array subclass, h59 `cssRules`, h78 `SVGAnimatedString` and
//! `window.name`, h34 an IndexedDB upgrade that does not commit its version before it finishes.**

const HTML: &str = r##"<!doctype html><html><head><style>a{color:red}</style></head><body>
<svg id="g"><a href="#x" class="q"></a><use xlink:href="#u"></use><rect class="r"></rect></svg>
<div id="h" class="d"></div><div id="out">-</div><script>
var r=[];
function fin(){document.getElementById('out').textContent=r.join(' ');}
function t(n,f){try{r.push(n+'='+f())}catch(e){r.push(n+'=ERR:'+e.message)}}
t('h02',function(){"use strict";onload=function(){};return typeof window.onload});
t('h54',function(){class B extends Uint8Array{};return crypto.getRandomValues(new B(4)).length});
t('h59',function(){return document.styleSheets[0].cssRules.length});
t('name',function(){"use strict";var was=typeof name;name=5;return was+':'+window.name});
t('h78',function(){var a=document.querySelector('#g a'),u=document.querySelector('#g use'),
  c=document.querySelector('#g rect'),h=document.getElementById('h');
  c.className.baseVal='s';
  return [a.className instanceof SVGAnimatedString,a.className.baseVal,a.href.animVal,u.href.baseVal,
    c.getAttribute('class'),c.className===c.className,h.className].join()});
(async function(){try{
 var seen;
 await new Promise(function(res,rej){var q=indexedDB.open('v',2);
  q.onupgradeneeded=function(){var db=q.result;db.createObjectStore('bn').createIndex('i','x');
   seen=indexedDB.databases();};
  q.onsuccess=res;q.onerror=rej;});
 var mid=(await seen).filter(function(d){return d.name==='v'});
 var end=(await indexedDB.databases()).filter(function(d){return d.name==='v'});
 r.push('mid='+(mid.length?mid[0].version:0),'end='+end[0].version);
}catch(x){r.push('idb=ERR:'+(x&&x.message||x));}fin();})();
</script></body></html>"##;

const CLAIMS: &[&str] = &[
    "h02=function",
    "h54=4",
    "h59=1",
    "name=string:5",
    "h78=true,q,#x,#u,s,true,d",
    "mid=0",
    "end=2",
];

/// One test per binary — two SpiderMonkey contexts tear down messily (see `g_globals`).
#[test]
fn claims_hold() {
    let fonts = manuk_text::FontContext::new();
    let origin = format!(
        "https://h12f-gate-{}.test/",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let page = manuk_page::Page::load(HTML, &origin, &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    for claim in CLAIMS {
        assert!(
            got.contains(claim),
            "FL.H1.2.f: expected {claim:?} in {got:?}"
        );
    }
}
