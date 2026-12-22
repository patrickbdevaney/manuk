//! FL.A1.f — (1) an empty `required` field blocks submission (no `submit` event, no navigation);
//! (2) an `<input>` labelled by a `<label>` inside a shadow root has that label as its accessible name.
//! One test: two SpiderMonkey contexts in one binary segfault nondeterministically.
use manuk_text::FontContext;

fn find(
    a: &manuk_a11y::A11yNode,
    pred: &dyn Fn(&manuk_a11y::A11yNode) -> bool,
    out: &mut Vec<String>,
) {
    if pred(a) {
        out.push(a.name.clone());
    }
    for c in &a.children {
        find(c, pred, out);
    }
}

#[test]
fn required_blocks_submit_and_shadow_label_names_input() {
    let fonts = FontContext::new();
    let html = r#"<!doctype html><body>
      <form id=f><input id=n name=name required><button>Send</button></form>
      <form id=g novalidate><input name=name required></form>
      <div id=h></div>
      <script>var r=document.getElementById('h').attachShadow({mode:'open'});
      r.innerHTML="<label>Shadow field <input></label>";</script></body>"#;
    let mut page = manuk_page::Page::load(html, "https://t.test/", &fonts, 800.0);
    let root = page.dom().root();
    let q = |p: &manuk_page::Page, s: &str| manuk_css::query_selector_all(p.dom(), root, s)[0];
    let (f, g, n) = (q(&page, "#f"), q(&page, "#g"), q(&page, "#n"));
    assert!(
        !page.dispatch_submit(f, &fonts, 800.0),
        "empty required field must block"
    );
    assert!(
        page.dispatch_submit(g, &fonts, 800.0),
        "novalidate opts out"
    );
    page.dispatch_type(n, "Linus", &fonts, 800.0);
    assert!(
        page.dispatch_submit(f, &fonts, 800.0),
        "filled required field must allow"
    );

    let mut names = Vec::new();
    find(
        &page.a11y_tree(),
        &|a| a.name.contains("Shadow field") || a.role == manuk_a11y::Role::TextBox,
        &mut names,
    );
    assert!(
        names.iter().any(|n| n.trim() == "Shadow field"),
        "names: {names:?}"
    );
}
