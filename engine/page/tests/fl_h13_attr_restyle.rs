//! **FL.H1.3: a class written by the `load` handler of a late-inserted image reaches the cascade.**
//! openstreetmap.org painted no map: Leaflet keeps a tile `visibility:hidden` until its `load` handler
//! adds `leaflet-tile-loaded`. `Page::relayout` restyled only when the node count or the style sources
//! changed, then cleared the dirty bits, so the class never reached the cascade. Red control:
//! `MANUK_NO_ATTR_RESTYLE=1`.

#![cfg(feature = "spidermonkey")]

use manuk_css::Visibility;
use manuk_text::FontContext;
use std::time::Duration;

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAX0lEQVR4nO3PQQ0AIBDAsAPlSEcEj4ZkVbCtOfO1rQNeNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaA1oDWgNaBdYVwBALVjUB8AAAAASUVORK5CYII=";

#[tokio::test(flavor = "current_thread")]
async fn attribute_writes_from_load_handlers_are_restyled() {
    let fonts = FontContext::new();
    let html = format!(
        r#"<!doctype html><style>.t{{visibility:hidden}}.l{{visibility:inherit}}</style>
<div id=host></div>
<script>setTimeout(function(){{var i=document.createElement("img");i.id="tile";i.className="t";
i.onload=function(){{i.className="t l"}};document.getElementById("host").appendChild(i);i.src="{PNG}"}},900)</script>"#
    );
    let mut page = manuk_page::Page::load_async(&html, "http://fixture.test/", &fonts, 800.0).await;
    page.settle_async(&fonts, 800.0, Duration::from_secs(4))
        .await;
    page.fire_lifecycle("load", &fonts, 800.0);
    let root = page.dom().root();
    let n = manuk_css::query_selector_all(page.dom(), root, "#tile")[0];
    assert_eq!(
        page.dom().element(n).and_then(|e| e.attr("class")),
        Some("t l"),
        "the handler did not run"
    );
    assert_eq!(
        page.styles_of(n).map(|s| s.visibility),
        Some(Visibility::Visible),
        "a class written by a load handler was never restyled"
    );
}
