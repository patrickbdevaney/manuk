//! **G_H33_FETCH_JSON_NONJSON — `json()` on a non-JSON body REJECTS with a SyntaxError (never throws synchronously, never resolves) and the body stays readable as text (h15 dailymotion Apollo).**
const HTML: &str = r#"<!doctype html><html><body><div id="out">-</div><script>
var r=[];function fin(){document.getElementById('out').textContent=r.join(' ');}
var x=new Response('<html>blocked</html>',{status:200});
var p;try{p=x.json();r.push('sync=ok');}catch(e){r.push('sync=THREW');}
p&&p.then(function(){r.push('res=resolved');},function(e){r.push('rej='+e.name);}).then(function(){
 return new Response('<html>').text();}).then(function(t){r.push('text='+t);fin();});
fin();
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
const CLAIMS: &[&str] = &["sync=ok", "rej=SyntaxError", "text=<html>"];
