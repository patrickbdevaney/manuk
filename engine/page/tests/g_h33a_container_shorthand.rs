//! FL.H3.3.a — the `container` shorthand (`container: aside / inline-size`, what Tailwind v4's
//! `@container/aside` emits) must declare a query container, or every `@xl/aside:*` rule below it never
//! matches. proton.me/mail's trust row stayed a column in manuk and is a row in Chrome 145.
use manuk_text::FontContext;

fn height(html: &str, id: &str) -> f32 {
    let p = manuk_page::Page::load(html, "https://example.test/", &FontContext::new(), 1280.0);
    let n = p
        .dom()
        .flat_descendants(p.dom().root())
        .into_iter()
        .find(|&n| p.dom().element(n).and_then(|e| e.attr("id")) == Some(id))
        .expect("id");
    p.node_rects()[&n].height
}

fn doc(decl: &str, attr: &str) -> String {
    format!(
        "<style>body{{margin:0}}#r{{display:flex;flex-direction:column}}#r>div{{width:100px;height:40px}}\
         .c{{{decl}}}@container aside (width>=36rem){{#r{{flex-direction:row}}}}</style>\
         <div class=c {attr}><div id=r><div></div><div></div><div></div></div></div>"
    )
}

#[test]
fn shorthand_makes_a_named_inline_size_container() {
    assert_eq!(
        height(&doc("container:aside/inline-size", ""), "r"),
        40.0,
        "row: 1280px >= 36rem"
    );
}

#[test]
fn longhands_still_work_and_shorthand_inline_style_too() {
    assert_eq!(
        height(
            &doc("container-type:inline-size;container-name:aside", ""),
            "r"
        ),
        40.0
    );
    assert_eq!(
        height(&doc("", "style='container:aside/inline-size'"), "r"),
        40.0,
        "style= attribute"
    );
}

#[test]
fn no_container_means_the_query_stays_off() {
    assert_eq!(
        height(&doc("container:other/inline-size", ""), "r"),
        120.0,
        "wrong name: column"
    );
    assert_eq!(height(&doc("", ""), "r"), 120.0, "no container: column");
}

#[test]
fn escaped_quote_in_an_earlier_selector_does_not_hide_container_rules() {
    // Tailwind emits `.before\:content-\[\"\"\]:before{…}` ahead of its `@container` rules in a minified sheet.
    let html = doc("container-type:inline-size;container-name:aside", "").replacen(
        "<style>",
        "<style>.before\\:content-\\[\\\"\\\"\\]:before{content:\"\"}",
        1,
    );
    assert_eq!(height(&html, "r"), 40.0);
}
