//! **G_ATTR_SELECTOR_ESCAPES — an attribute selector's value honours CSS escapes.**
//! (USABLE.1.a.a; login.yahoo.com painted a 0 px page until this.)
//!
//! Yahoo's CMP asks `head.querySelector('[name=oath\:guce\:consent-host]')`. The engine kept the
//! backslashes in the unquoted value, so the lookup matched nothing, the CMP reported "Required
//! oath:guce:consent-host meta tag is not present", and the page's React root never committed.
//! The hex form (`\3a `, whose terminating space belongs to the escape) used to throw SyntaxError.
//!
//! **To watch it go RED:** revert `parse_attr_value` in engine/css/src/lib.rs to take the value verbatim.
use manuk_text::FontContext;

#[test]
fn escaped_attribute_selector_values_match() {
    let fonts = FontContext::new();
    let html = r##"<!doctype html><html><head><meta name="oath:guce:consent-host" content="g.y.com"></head>
<body><div id="out">unset</div><script>
var r = [];
function t(n, f) { try { r.push(n + '=' + f()); } catch (e) { r.push(n + '=THROW ' + e.name); } }
t('unquoted-escaped-colon', function () { return !!document.head.querySelector('[name=oath\\:guce\\:consent-host]'); });
t('hex-escape-with-space', function () { return !!document.querySelector('meta[name=oath\\3a guce\\3a consent-host]'); });
t('quoted-plain', function () { return !!document.querySelector('[name="oath:guce:consent-host"]'); });
t('quoted-escaped-colon', function () { return !!document.querySelector('[name="oath\\:guce\\:consent-host"]'); });
t('matches', function () { return document.querySelector('meta').matches('[name=oath\\:guce\\:consent-host]'); });
t('flag-after-escape', function () { return !!document.querySelector('[name=OATH\\:GUCE\\:CONSENT-HOST i]'); });
t('negative', function () { return !!document.querySelector('[name=oath\\:guce\\:other]'); });
document.getElementById('out').textContent = r.join(' ');
</script></body></html>"##;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(html, "http://127.0.0.1:9/index.html", &fonts, 800.0)
                .await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });
    let root = page.dom().root();
    let n = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    assert_eq!(
        page.dom().text_content(n),
        "unquoted-escaped-colon=true hex-escape-with-space=true quoted-plain=true \
         quoted-escaped-colon=true matches=true flag-after-escape=true negative=false"
    );
}
