//! **FL.A1.a.a — a same-origin iframe's `parent.postMessage` reaches the parent's `message` listener.**
//! Full-browser flow F06: a button in the frame calls `parent.postMessage('hi-6620','*')`; the parent
//! listener writes it into its page. This test covers the engine half without a click: a same-origin
//! (srcdoc) frame posts to `'/'` while it loads, and the parent's listener must see it. The click path
//! itself is gated by the F06 flow (bench/agent-tasks/full-browser/run.py --only F06).

#![cfg(feature = "spidermonkey")]

use manuk_text::FontContext;
use std::time::Duration;

#[tokio::test(flavor = "current_thread")]
async fn same_origin_frame_post_reaches_parent_listener() {
    let fonts = FontContext::new();
    let html = r#"<!doctype html><p id=o>quiet</p>
<iframe srcdoc="<button id=b onclick=&quot;parent.postMessage('hi-6620','*')&quot;>Tell parent</button><script>parent.postMessage('early','/')</script>" width=300 height=100></iframe>
<script>addEventListener('message',function(e){document.getElementById('o').textContent+=' got '+e.data})</script>"#;
    let mut page = manuk_page::Page::load_async(html, "http://embedder.test/", &fonts, 800.0).await;
    page.settle_async(&fonts, 800.0, Duration::from_secs(4))
        .await;
    let root = page.dom().root();
    let o = manuk_css::query_selector_all(page.dom(), root, "#o")[0];
    let got = page.dom().text_content(o);
    assert!(
        got.contains("got early"),
        "load-time post to '/' not delivered: {got}"
    );
}
