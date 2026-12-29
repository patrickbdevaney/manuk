//! FL.H1.6 — which style sheets reach the document.
//!
//! * developer.chrome.com ships its dark theme as `<link rel=stylesheet disabled>`; it was applied and
//!   the whole page painted dark.
//! * pypi.org's donation widget styles `.banner` inside a shadow root (`adoptedStyleSheets`); once the
//!   page's external sheets arrived, that rule also hit the page's own `.banner` and moved the hero away.

use std::collections::HashMap;

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><head>
<link rel="stylesheet" href="base.css">
<link rel="stylesheet" href="dark.css" disabled>
<link rel="alternate stylesheet" href="alt.css" title="Alt">
<link rel="stylesheet" href="late.css" id="late" disabled>
</head><body style="margin:0">
<div id="off">x</div><div id="alt">x</div><div id="late-target">x</div>
<div class="banner" id="light">x</div>
<div id="host"></div><div id="adopter"></div>
<script>
  document.getElementById('late').disabled = false;
  var a = document.getElementById('host').attachShadow({mode:'open'});
  a.innerHTML = '<style>.banner { width: 11px }</style><div class="banner" id="in">x</div>';
  var b = document.getElementById('adopter').attachShadow({mode:'open'});
  var s = new CSSStyleSheet(); s.replaceSync('.banner { height: 77px }');
  b.innerHTML = '<div class="banner">x</div>';
  b.adoptedStyleSheets = [s];
</script></body></html>"##;

#[test]
fn disabled_and_shadow_sheets_do_not_style_the_document() {
    let fonts = FontContext::new();
    let base = "https://fl-h16.test/";
    let mut page = manuk_page::Page::load(HTML, base, &fonts, 800.0);
    let external: HashMap<String, String> = [
        ("base.css", "div { line-height: 20px }"),
        ("dark.css", "#off { width: 12px }"),
        ("alt.css", "#alt { width: 13px }"),
        ("late.css", "#late-target { width: 14px }"),
    ]
    .iter()
    .map(|(u, c)| (format!("{base}{u}"), c.to_string()))
    .collect();
    page.apply_stylesheets(&external, &fonts, 800.0);
    let rects = page.node_rects();
    let rect =
        |sel: &str| rects[&manuk_css::query_selector_all(page.dom(), page.dom().root(), sel)[0]];
    assert_eq!(rect("#off").width, 800.0, "a disabled sheet applied");
    assert_eq!(rect("#alt").width, 800.0, "an alternate sheet applied");
    assert_eq!(
        rect("#late-target").width,
        14.0,
        "link.disabled = false must enable the sheet"
    );
    assert_eq!(
        (rect("#light").width, rect("#light").height),
        (800.0, 20.0),
        "a shadow root's rules reached the document"
    );
    let mut inner: Vec<(f32, f32)> = page
        .dom()
        .all_shadow_roots()
        .into_iter()
        .flat_map(|root| page.dom().descendants(root))
        .filter(|n| page.dom().tag_name(*n) == Some("div"))
        .map(|n| (rects[&n].width, rects[&n].height))
        .collect();
    inner.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        inner,
        [(11.0, 20.0), (800.0, 77.0)],
        "a shadow root lost its own rule"
    );
}
