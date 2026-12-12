//! **W7.H1.a.a.b — the two faults that made bbc.com/news unreadable in the human view.**
//!
//! 1. The "News" wordmark, `h1{display:grid;height:26px} svg{width:auto;height:100%}` on a viewBox-only
//!    `<svg>`, was laid out as wide as the page and ~4x as tall, black, over the headlines. Chrome 145
//!    draws it 100x26. Red without the fix: `400x104`.
//! 2. Every photo sits under a grey placeholder that the page removes on the `<img>`'s `load`. Images
//!    arrive after the script passes, and nothing dispatched their `load`: `complete` stayed false and
//!    the placeholder stayed. Red without the fix: `loads:0 placeholder:1`.

use manuk_text::FontContext;

#[test]
fn a_viewbox_svg_with_percent_height_in_a_grid_takes_the_grid_height() {
    const HTML: &str = r#"<!doctype html><style>
      body{margin:0;width:400px}
      .h{display:grid;place-items:center;height:26px;margin:0 0 10px}
      .plain{display:grid;height:26px}
      .auto{display:grid;place-items:center}
      svg{display:block;width:auto;height:100%}
    </style>
    <h1 class="h"><svg id="a" viewBox="0 0 104 27"></svg></h1>
    <div class="plain"><svg id="b" viewBox="0 0 104 27"></svg></div>
    <div class="auto"><svg id="c" viewBox="0 0 104 27"></svg></div>"#;
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 400.0);
    let rects = page.node_rects();
    let size = |id: &str| {
        let dom = page.dom();
        let n = manuk_css::query_selector_all(dom, dom.root(), id)[0];
        let r = rects[&n];
        (r.x.round(), r.width.round(), r.height.round())
    };
    // Measured in Chrome 145: centred, at the start under `normal` alignment, and, with no definite
    // grid height, still filling the width (the control the fix must not move).
    assert_eq!(size("#a"), (150.0, 100.0, 26.0), "centred wordmark");
    assert_eq!(size("#b"), (0.0, 100.0, 26.0), "normal alignment");
    assert_eq!(size("#c"), (0.0, 400.0, 104.0), "auto-height grid");
}

#[test]
fn an_image_that_arrives_after_the_scripts_fires_load() {
    const HTML: &str = r#"<!doctype html><div id="ph">placeholder</div><img id="i" src="p.png">
    <script>
      window.__loads = 0;
      document.getElementById('i').addEventListener('load', function () {
        window.__loads++;
        // A framework does not remove the placeholder inside the handler; it schedules a render.
        setTimeout(function () { var p = document.getElementById('ph'); if (p) p.remove(); }, 0);
      });
    </script>"#;
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(HTML, "https://t.test/", &fonts, 400.0);
    let images = std::collections::HashMap::from([(
        "https://t.test/p.png".to_string(),
        manuk_paint::DecodedImage {
            width: 4,
            height: 4,
            rgba: vec![255; 64],
        },
    )]);
    page.apply_images_by_url(images, &fonts, 400.0);
    page.eval_for_test(
        "var o = document.createElement('p'); o.id = 'o'; document.body.appendChild(o);\
         o.textContent = 'complete:' + document.getElementById('i').complete + ' loads:' + __loads + \
         ' placeholder:' + document.querySelectorAll('#ph').length;",
    );
    let dom = page.dom();
    let o = manuk_css::query_selector_all(dom, dom.root(), "#o")[0];
    assert_eq!(dom.text_content(o), "complete:true loads:1 placeholder:0");
}
