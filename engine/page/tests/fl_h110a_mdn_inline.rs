//! FL.H1.10.a — developer.mozilla.org paragraphs. A padded inline (`<a><code>`) that wrapped to the
//! next line left an empty fragment behind on the previous one, so its rect spanned both lines and
//! the whole paragraph width: the element an agent would click was not where its words are.

use manuk_text::FontContext;

#[test]
fn a_wrapped_padded_inline_has_no_fragment_on_the_line_it_left() {
    let links: String = (0..40)
        .map(|i| format!("<a id=a{i} href=#><code>&lt;element{i}&gt;</code></a>, "))
        .collect();
    let html = format!(
        r##"<!doctype html><html><head><style>
  body {{ margin:0; width:600px; font:16px/28px monospace }}
  code {{ padding:.125rem .25rem; background:#eee }}
</style></head><body><p>HTML markup includes special elements such as {links} and more.</p>
<pre id=out></pre><script>
  var bad = [];
  for (var i = 0; i < 40; i++) {{
    var r = document.getElementById('a' + i).getBoundingClientRect();
    if (r.height > 40 || r.width > 200) bad.push(i + ':' + r.x + ',' + r.y + ' ' + r.width + 'x' + r.height);
  }}
  document.getElementById('out').textContent = 'BAD ' + bad.length + ' ' + bad.join(' | ') + ' END';
</script></body></html>"##
    );
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html, "https://fl-h110a.test/", &fonts, 800.0);
    let text = page.visible_text();
    let report = &text[text.find("BAD ").expect("the script ran")..];
    assert!(report.starts_with("BAD 0 "), "{report}");
}
