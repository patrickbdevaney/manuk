//! **FL.H1.10.c — a `url()` in a linked stylesheet resolves against the sheet, not the page.**
//!
//! maps.apple.com's logo is `.mw-brand:lang(en-US){background-image:url(images/…-en-US.svg)}` in
//! `/static/maps-app-web-client/_common.css`. Resolved against the page it asked for
//! `/images/…`, a 404, and the logo was blank. The same holds for `@import`ed sheets, masks and
//! `::before` backgrounds.
//!
//! RED, run: make `css_urls::rebase` in `engine/page/src/css_urls.rs` return the text unchanged.
use manuk_text::FontContext;
use std::collections::HashMap;

const HTML: &str = r#"<html lang="en-US"><head>
  <link rel="stylesheet" href="/static/app/common.css">
  <style>#inline { background-image: url(inline.png) }</style>
</head><body>
  <a class="brand" lang="en-US"></a><div id="inline">a</div><div id="imported">b</div>
  <div id="icon">c</div><div id="gen">d</div><script>window.booted = 1;</script>
</body></html>"#;

#[test]
fn a_linked_sheets_relative_urls_are_fetched_from_beside_the_sheet() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://maps.test/", &fonts, 800.0);
    let sheets = HashMap::from([
        (
            "https://maps.test/static/app/common.css".to_string(),
            r#"@import "more/imported.css";
               .brand:lang(en-US) { display: block; width: 71px; height: 30px;
                                    background-image: url(images/logo.svg) }
               #icon { mask-image: url('../icons/i.svg'); background: red }
               #gen::before { content: ""; display: block; width: 9px; height: 9px;
                              background-image: url("g.png") }"#
                .to_string(),
        ),
        (
            "https://maps.test/static/app/more/imported.css".to_string(),
            "#imported { background-image: url(deep.png) }".to_string(),
        ),
    ]);
    page.apply_stylesheets(&sheets, &fonts, 800.0);
    let want = [
        "https://maps.test/inline.png",
        "https://maps.test/static/app/g.png",
        "https://maps.test/static/app/images/logo.svg",
        "https://maps.test/static/app/more/deep.png",
        "https://maps.test/static/icons/i.svg",
    ];
    let mut got = page.pending_background_urls();
    got.sort();
    assert_eq!(got, want);

    // The script-forced reflow and the CSSOM read the same rebased sheets.
    #[cfg(feature = "spidermonkey")]
    {
        page.eval_for_test(
            "var a = document.querySelector('.brand'); a.style.width = '72px'; a.offsetWidth; \
             a.setAttribute('data-bg', getComputedStyle(a).backgroundImage);",
        );
        let n = manuk_css::query_selector_all(page.dom(), page.dom().root(), ".brand")[0];
        assert_eq!(
            page.dom().element(n).and_then(|e| e.attr("data-bg")),
            Some(r#"url("https://maps.test/static/app/images/logo.svg")"#)
        );
    }
}
