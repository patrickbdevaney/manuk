//! **W7.I1.b — reading `contentDocument` of a script-built `<iframe srcdoc>` that has its OWN
//! `<script>` must not abort the browser.**
//!
//! bbs.ruliweb.com and neutypechic.com did exactly this. The on-demand frame builder
//! (`frame_create_on_demand`) ran a child `Page::load` from inside the getter; the child's
//! `load_document` asked for the thread's JS runtime while the parent's script round still held
//! it → `RefCell already borrowed` → a panic inside an `extern "C"` frame → `abort()`, the whole
//! process gone (CRASH in every W7.I1 sweep run).
//!
//! RED before the fix: the test binary aborts (SIGABRT) during the load.

use manuk_text::FontContext;

const HTML: &str = r#"<!doctype html><html><body>
<div id="sync">-</div><div id="handler">-</div><div id="after">-</div><div id="late">-</div>
<script>
  var f = document.createElement('iframe');
  f.srcdoc = "<html><body><p id='inner'>x</p><script>window.ran = 1;<\/script></body></html>";
  document.body.appendChild(f);
  var d = f.contentDocument;
  document.getElementById('sync').textContent = d ? 'doc' : 'null';
  var g = document.createElement('iframe');
  g.srcdoc = "<body onload='window.h=1'><p>y</p></body>";
  document.body.appendChild(g);
  document.getElementById('handler').textContent = g.contentDocument ? 'doc' : 'null';
  document.getElementById('after').textContent = 'survived';
  window.addEventListener('load', function () {
    var dd = f.contentDocument;
    document.getElementById('late').textContent =
      dd ? (dd.getElementById('inner') ? 'inner' : 'no-inner') : 'null';
  });
</script>
</body></html>"#;

fn text(page: &manuk_page::Page, sel: &str) -> String {
    let root = page.dom().root();
    let hits = manuk_css::query_selector_all(page.dom(), root, sel);
    assert!(!hits.is_empty(), "{sel} must exist");
    page.dom().text_content(hits[0])
}

/// One test per binary: two SpiderMonkey contexts in one binary tear down messily (see `g_defer`).
#[test]
fn reading_a_scripted_srcdoc_frame_mid_script_does_not_abort() {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(HTML, "https://frames.test/i.html", &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });
    let (sync, handler, after, late) = (
        text(&page, "#sync"),
        text(&page, "#handler"),
        text(&page, "#after"),
        text(&page, "#late"),
    );
    println!("W7I1B-SRCDOC sync={sync} handler={handler} after={after} late={late}");
    // The script ran to its end: the process survived the read and the round continued.
    assert_eq!(
        after, "survived",
        "the page's script must continue past the contentDocument read"
    );
    // The honest mid-round answer for a scripted child is `null` (it cannot be built re-entrantly);
    // a later read gets the real document from the ordinary frame path.
    assert_eq!(
        sync, "null",
        "a scripted srcdoc frame is declined mid-round, not half-built"
    );
    assert_eq!(
        handler, "null",
        "an inline-handler srcdoc frame is declined mid-round too"
    );
}
