//! FL.H1.10.d: what bing.com needs after `load` — a request started by a `load` handler is performed by
//! the post-load settle, and a detached `new Image()` fetches, fires `load`/`error` and resolves `decode()`.
#![cfg(feature = "spidermonkey")]

use manuk_page::Page;
use manuk_text::FontContext;
use std::time::Duration;

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn settled(html: &str) -> Page {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let mut page = Page::load(html, "https://t.test/", &fonts, 800.0);
        page.settle_async(&fonts, 800.0, Duration::from_secs(8))
            .await;
        page
    })
}

fn text(page: &Page) -> String {
    page.visible_text()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// One #[test]: a second test thread tearing down its own SpiderMonkey runtime aborts the binary.
#[test]
fn post_load_requests_and_detached_images() {
    a_detached_image_loads_errors_and_decodes();
    a_request_started_by_a_load_handler_is_performed_by_the_next_settle();
}

fn a_detached_image_loads_errors_and_decodes() {
    let html = format!(
        r#"<body><div id=o></div><script>
        function say(w) {{ document.getElementById('o').textContent += w + ' '; }}
        onload = function () {{
          var ok = new Image(); ok.onload = function () {{ say('ok-load'); }}; ok.src = '{PNG}';
          var bad = new Image(); bad.onerror = function () {{ say('bad-error'); }}; bad.src = 'data:image/png;base64,AAAA';
          var d = new Image(); d.src = '{PNG}';
          d.decode().then(function () {{ say('decoded'); }}, function () {{ say('rejected'); }});
        }};
        </script>"#
    );
    let got = text(&settled(&html));
    for want in ["ok-load", "bad-error", "decoded"] {
        assert!(got.contains(want), "missing {want}: {got:?}");
    }
    assert!(!got.contains("rejected"), "{got:?}");
}

fn a_request_started_by_a_load_handler_is_performed_by_the_next_settle() {
    let html = r#"<body><div id=o>waiting</div><script>
        onload = function () {
          var x = new XMLHttpRequest();
          x.open('GET', 'data:text/plain,arrived');
          x.onload = function () { document.getElementById('o').textContent = x.responseText; };
          x.send();
        };
        </script>"#;
    assert_eq!(text(&settled(html)), "arrived");
}
