//! **G_H33_IDB_UPGRADE_SCOPE — stores created in onupgradeneeded (incl. late, in promise jobs) exist and are reachable via request.transaction (h34 mastodon: `no object store named bn`).**
const HTML: &str = r#"<!doctype html><html><body><div id="out">-</div><script>
var r=[];
function open(n,v,up){return new Promise(function(res,rej){var q=indexedDB.open(n,v);q.onupgradeneeded=function(e){up(q.result,q.transaction);};q.onsuccess=function(){res(q.result);};q.onerror=function(){rej(q.error);};});}
function fin(){document.getElementById('out').textContent=r.join(' ');}
(async function(){try{
 var d=await open('late',1,function(db){Promise.resolve().then(function(){db.createObjectStore('bn',{keyPath:'id'});});});
 r.push('late='+[].slice.call(d.objectStoreNames).join(','));
 var tx=d.transaction('bn','readwrite');tx.objectStore('bn').put({id:1});
 await new Promise(function(a,b){tx.oncomplete=a;tx.onabort=b;});r.push('put=ok');d.close();
 var e=await open('scope',1,function(db,t){db.createObjectStore('s',{keyPath:'id'});t.objectStore('s').createIndex('by','x');});
 r.push('idx='+e.transaction('s').objectStore('s').indexNames.contains('by'));
}catch(x){r.push('ERR='+(x&&x.message||x));}fin();})();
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
const CLAIMS: &[&str] = &["late=bn", "put=ok", "idx=true"];
