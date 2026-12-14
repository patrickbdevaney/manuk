//! **G_CONTAINER_RESTYLE_IS_NOT_A_TRANSITION — W7.H1.a.a.a (npr.org, 40 s to render).**
//!
//! A restyle of a `@container` page ran an unsized pass (container rules held off) and then a sized one,
//! and treated the difference between them as a style change: every rule the query gates restarted a
//! `transition` on every restyle. The element was sampled mid-flight (wrong computed value), and a
//! running transition held incremental restyle off for the whole document. Separately, the restyle
//! after blocking scripts dropped the already-fetched external CSS, so applying it again read as a
//! change on every element.
//!
//! Red without each fix: `opacity` reads 1 (the value it "transitions from") instead of 0.

use manuk_text::FontContext;

fn opacity(page: &manuk_page::Page, id: &str) -> f32 {
    let n = manuk_css::query_selector_all(page.dom(), page.dom().root(), id)[0];
    page.styles_of(n).expect("style").opacity
}

const CQ: &str = r#"<!doctype html><html><head><style>
  #c { container-type: inline-size; width: 400px }
  .credit { transition: opacity 30s; }
  @container (min-width: 300px) { .credit { opacity: 0 } }
  @container (max-width: 299px) { .credit { height: 7px } }
</style></head><body><div id="c"><div class="credit" id="k">photo</div></div><script>window.ok = 1;</script></body></html>"#;

fn a_container_re_pass_starts_no_transition_and_follows_a_resize() {
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(CQ, "https://cq.test/", &fonts, 900.0);
    for i in 0..3 {
        page.eval_for_test(&format!(
            "var d = document.createElement('div'); document.body.appendChild(d); window.h{i} = d.offsetHeight;"
        ));
        page.relayout(&fonts, 900.0);
    }
    assert_eq!(
        opacity(&page, "#k"),
        0.0,
        "the container rule, not a sample on the way to it"
    );
    assert!(
        !manuk_css::transition::any_running_realtime(),
        "a restyle that changed no computed value must start no transition"
    );
    // The last sizes are only a first guess: a container that moved must be re-queried.
    page.eval_for_test(
        "document.getElementById('c').style.width = '200px'; window.h = document.getElementById('k').offsetHeight;\
         var o = document.createElement('p'); o.id = 'o'; o.textContent = String(window.h); document.body.appendChild(o);",
    );
    let o = manuk_css::query_selector_all(page.dom(), page.dom().root(), "#o")[0];
    assert_eq!(
        page.dom().text_content(o),
        "7",
        "the narrowed container's rule"
    );
}

fn the_restyle_after_blocking_scripts_keeps_the_fetched_css() {
    let url = "https://css.test/";
    let html = r#"<!doctype html><html><head><link rel="stylesheet" href="https://css.test/a.css"></head>
<body><div id="k">x</div><script>document.body.appendChild(document.createElement('div'));</script></body></html>"#;
    let dom = manuk_html::parse(html);
    let script = manuk_css::query_selector_all(&dom, dom.root(), "script")[0];
    let pre = manuk_page::Prefetched {
        dom,
        final_url: url.to_string(),
        csp: Default::default(),
        csp_authorized_scripts: vec![script],
        external_scripts: Vec::new(),
        css: [(
            "https://css.test/a.css".to_string(),
            "#k { opacity: 0; transition: opacity 30s }".to_string(),
        )]
        .into(),
        images: Default::default(),
        masks: Default::default(),
        module_graph_sources: Default::default(),
        module_node_bases: Default::default(),
        import_map: Default::default(),
    };
    let fonts = FontContext::new();
    let page = manuk_page::Page::from_prefetched_blocking_only(pre, &fonts, 900.0);
    assert_eq!(opacity(&page, "#k"), 0.0);
}

/// A running transition re-walks its own element; it does not send the restyle back to a full pass.
/// RED: in `cascade_via_stylo_sized`, abort the incremental pass when a transition samples.
fn a_running_transition_keeps_the_restyle_incremental() {
    let html = r#"<!doctype html><html><head><style>
  #k { opacity: 1; transition: opacity 30s } #k.on { opacity: 0 }
</style></head><body><div id="k">x</div><div id="o">y</div>
<script>var k = document.getElementById('k'); k.offsetHeight; k.className = 'on'; k.offsetHeight;</script></body></html>"#;
    let fonts = FontContext::new();
    let mut page = manuk_page::Page::load(html, "https://run.test/", &fonts, 900.0);
    assert!(
        manuk_css::transition::any_running_realtime(),
        "the fixture must have a transition running"
    );
    // Warm-up: the first mutation here settles the root scrollbar, a new width and so a full pass.
    page.eval_for_test(
        "document.getElementById('o').textContent = 'w'; document.body.offsetHeight;",
    );
    let before = manuk_css::incr::incr_stats();
    for i in 0..3 {
        page.eval_for_test(&format!(
            "document.getElementById('o').textContent = 'r{i}'; document.body.offsetHeight;"
        ));
    }
    let after = manuk_css::incr::incr_stats();
    assert_eq!(after.1, before.1, "no full pass while a transition runs");
    assert!(after.0 >= before.0 + 3, "three incremental passes");
}

/// One `#[test]`: two SpiderMonkey runtimes on parallel test threads segfault.
#[test]
fn a_restyle_is_not_a_style_change() {
    a_container_re_pass_starts_no_transition_and_follows_a_resize();
    the_restyle_after_blocking_scripts_keeps_the_fetched_css();
    a_running_transition_keeps_the_restyle_incremental();
}
