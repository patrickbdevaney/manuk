//! **FL.H1.3.a: instagram.com painted a splash, then nothing.** Three gaps on one boot path: `data:`
//! URL scripts never ran, `window.DOMStringMap` was missing (`x instanceof` it threw), and
//! `CSS.supports('content-visibility', 'hidden')` answered false, so the app's own unhide skipped
//! `style.removeProperty('content-visibility')` and the server-rendered page stayed hidden.

#![cfg(feature = "spidermonkey")]

use manuk_css::Visibility;
use manuk_text::FontContext;

#[test]
fn data_url_scripts_run_and_the_server_rendered_app_unhides() {
    let fonts = FontContext::new();
    // The second script is base64 of `L.push('b64')`.
    let html = r##"<!doctype html><body>
<div id=app style="content-visibility: hidden"><p id=p data-k="v">hello</p></div>
<div id=out>-</div>
<script>window.L=[]</script>
<script src="data:text/javascript,L.push(%27pct%27)"></script>
<script src="data:text/javascript;base64,TC5wdXNoKCdiNjQnKQ=="></script>
<script>
var d = document.getElementById('p').dataset;
L.push(d instanceof window.DOMStringMap, ({}) instanceof DOMStringMap, d.k);
var app = document.getElementById('app');
if (window.CSS.supports('content-visibility', 'hidden')) app.style.removeProperty('content-visibility');
L.push(CSS.supports('content-visibility', 'auto'));
document.getElementById('out').textContent = L.join(',');
</script>"##;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p = manuk_page::Page::load_async(html, "http://fixture.test/", &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });
    let root = page.dom().root();
    let q = |s: &str| manuk_css::query_selector_all(page.dom(), root, s)[0];
    assert_eq!(
        page.dom().text_content(q("#out")),
        "pct,b64,true,false,v,false",
        "data: scripts, DOMStringMap, or the content-visibility answer"
    );
    assert_eq!(
        page.styles_of(q("#p")).map(|s| s.visibility),
        Some(Visibility::Visible),
        "the app stayed hidden after its own removeProperty"
    );
}
