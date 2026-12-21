//! **G_H33_RELLIST — `link/a.relList` is a live DOMTokenList over `rel` (h45 irs: `relList is undefined`).**
const HTML: &str = r#"<!doctype html><html><body><div id="out">-</div><script>
var r=[];function t(n,f){try{r.push(n+'='+f());}catch(e){r.push(n+'=ERR');}}
t('sup',function(){var l=document.createElement('link');return l.relList.supports('preload')+'/'+l.relList.supports('bogus');});
t('live',function(){var l=document.createElement('link');l.rel='stylesheet preload';return l.relList.length+'/'+l.relList.contains('preload');});
t('add',function(){var l=document.createElement('link');l.relList.add('icon');return l.getAttribute('rel');});
t('anchor',function(){var a=document.createElement('a');a.rel='noopener';return a.relList.contains('noopener');});
t('div',function(){return typeof document.createElement('div').relList;});
function fin(){document.getElementById('out').textContent=r.join(' ');};fin();
</script></body></html>"#;

/// One test per binary — two SpiderMonkey contexts tear down messily (see `g_globals`).
#[test]
fn claims_hold() {
    let fonts = manuk_text::FontContext::new();
    let origin = format!(
        "https://h33-gate-{}.test/",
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
            "FL.H3.3: expected {claim:?} in {got:?}"
        );
    }
}
const CLAIMS: &[&str] = &[
    "sup=true/false",
    "live=2/true",
    "add=icon",
    "anchor=true",
    "div=undefined",
];
