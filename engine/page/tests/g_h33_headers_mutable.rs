//! **G_H33_HEADERS_MUTABLE — Response/Request `headers` are mutable Headers (h19 proton: `e.headers.set is not a function`).**
const HTML: &str = r#"<!doctype html><html><body><div id="out">-</div><script>
var r=[];function t(n,f){try{r.push(n+'='+f());}catch(e){r.push(n+'=ERR');}}
t('rset',function(){var x=new Response('a');x.headers.set('X-A','1');x.headers.set('x-a','2');return x.headers.get('x-a');});
t('rapp',function(){var x=new Response('a',{headers:{a:'b'}});x.headers.append('a','c');return x.headers.get('a');});
t('rdel',function(){var x=new Response('a',{headers:{a:'b',c:'d'}});x.headers.delete('A');return x.headers.has('a')+'/'+x.headers.get('c');});
t('qset',function(){var x=new Request('https://a.test/',{headers:{q:'1'}});x.headers.set('z','9');return x.headers.get('q')+x.headers.get('z');});
t('clone',function(){var x=new Response('a');x.headers.set('k','v');var c=x.clone();c.headers.set('k','w');return c.headers.get('k')+x.headers.get('k');});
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
const CLAIMS: &[&str] = &["rset=2", "rapp=b, c", "rdel=false/d", "qset=19", "clone=wv"];
