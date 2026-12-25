//! USABLE.1.b.a.a.a.c — apnews spun ~131 s in `changeBtnStyle`: a MutationObserver on `style`
//! whose callback re-assigns `el.style.x = <same value>`. Blink's CSSOM setter records nothing when
//! the declaration is unchanged; ours rewrote the attribute every time, queued a record, and the
//! observer re-fired forever in one microtask drain.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body>
<div id="out">-</div><button id="b"></button>
<script>
  var n = 0;
  var b = document.getElementById('b');
  var mo = new MutationObserver(function () {
    n++;
    if (n > 200) { mo.disconnect(); return; }   // safety valve so a regression fails, not hangs
    b.style.color = 'red';
    b.style.display = 'none';
    b.style.opacity = '';          // removing an absent property is also a no-op
  });
  mo.observe(b, { attributes: true, attributeFilter: ['style'] });
  b.style.color = 'red';
</script>
<script>
  // report from a timer task: the observer's microtask drain (and any feedback loop in it) has finished
  setTimeout(function () {
    document.getElementById('out').textContent = 'calls:' + n + ';style:' + b.getAttribute('style');
  }, 0);
</script></body></html>"##;

#[test]
fn reassigning_an_unchanged_style_value_queues_no_mutation() {
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://sv.test/", &fonts, 800.0);
    let root = page.dom().root();
    let out = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    let got = page.dom().text_content(out);
    let calls: u32 = got
        .split("calls:")
        .nth(1)
        .and_then(|s| s.split(';').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(9999);
    assert!(calls <= 3, "style observer feedback loop: {got}");
    assert!(got.contains("color: red"), "{got}");
}
