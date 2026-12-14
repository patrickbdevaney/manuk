//! W7.H5.3.a.b — a well-formed namespaced XML feed (crates.io's Rust-blog Atom feed) must not
//! parse to a `parsererror`. Cause: xml5ever closes an element by comparing the end tag's
//! (namespace, local) with the sink's `elem_name` of each open element; the arena sink answered
//! "html" for every non-SVG/MathML element, so with `xmlns="…Atom"` nothing ever matched, `</x>`
//! popped nothing and the next end tag reported "Current node doesn't match tag".
use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body><div id="out">-</div><script>
var feed = '<?xml version="1.0" encoding="utf-8"?>' +
 '<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en"><title>T</title>' +
 '<link href="https://x/" rel="self" type="application/atom+xml" />' +
 '<author><name>N</name></author>' +
 '<entry><title>One</title><link rel="alternate" href="https://x/1"/><content type="html" xml:base="https://x/1">&lt;p&gt;hi&lt;/p&gt;</content></entry>' +
 '<entry><title>Two</title><link rel="alternate" href="https://x/2"/></entry></feed>';
var d = new DOMParser().parseFromString(feed, 'application/xml');
var R = [];
R.push('perr:' + d.querySelectorAll('parsererror').length);
R.push('root:' + d.documentElement.localName);
R.push('entries:' + d.querySelectorAll(':root > entry').length);
R.push('t1:' + d.querySelectorAll('entry')[0].querySelector('title').textContent);
// genuinely malformed input must STILL be a parsererror
var bad = new DOMParser().parseFromString('<a xmlns="urn:x"><b></c></a>', 'application/xml');
R.push('badperr:' + bad.querySelectorAll('parsererror').length);
document.getElementById('out').textContent = R.join(' ');
</script></body></html>"##;

#[test]
fn namespaced_atom_feed_is_well_formed() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://feed.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    for c in ["perr:0", "root:feed", "entries:2", "t1:One", "badperr:1"] {
        assert!(got.contains(c), "expected `{c}`, got: {got}");
    }
}
