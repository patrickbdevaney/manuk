//! **FL.H3.1.a — `<iframe src="javascript:;">` has an initial about:blank browsing context.**
//!
//! Kasada's fingerprint frame (Twitch) is created as `div.innerHTML = '<iframe src="javascript:;">'`,
//! appended, and then reads `iframe.contentWindow.TextEncoder`. We built no document for a `javascript:`
//! `src`, so `contentWindow` was null and the script threw `e(...) is null`, stalling the page.
//! Red proof: restore the `!src.starts_with("javascript:")` exclusion and `js-src-cw` reads `false`.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body>
<div id="out">-</div>
<script>
var r = []; document.getElementById('out').textContent='started';
try {
  var d = document.createElement('div'); d.innerHTML = '<iframe src="javascript:;">' + '</' + 'iframe>';
  var f = d.children[0]; document.body.appendChild(d);
  r.push('inner-cw:' + (f.contentWindow !== null));
  r.push('inner-te:' + (f.contentWindow && typeof f.contentWindow.TextEncoder));
  var h = document.createElement('iframe'); h.src = 'javascript:;'; document.body.appendChild(h);
  r.push('js-src-cw:' + (h.contentWindow !== null));
  r.push('js-src-doc:' + (h.contentDocument !== null));
} catch (e) { r.push('THREW:' + e); }
document.getElementById('out').textContent = r.join(' ');
</script></body></html>"##;

#[test]
fn javascript_url_iframe_has_a_blank_browsing_context() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://jsurl.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    for claim in [
        "inner-cw:true",
        "inner-te:function",
        "js-src-cw:true",
        "js-src-doc:true",
    ] {
        assert!(
            got.contains(claim),
            "FL.H3.1.a: expected `{claim}`, got: {got}"
        );
    }
}
