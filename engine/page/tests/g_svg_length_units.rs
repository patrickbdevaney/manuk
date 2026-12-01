//! **G_SVG_LENGTH_UNITS — `<svg width="1em" height="1em" viewBox>` is an em-sized icon, not a box
//! that fills its container.** (W7.A1.b, traced from udriver-7: manuk 0/3 vs Playwright 3/3.)
//!
//! An `<svg>`'s `width`/`height` attributes are SVG `<length>`s (`em`, `rem`, `pt`, …), not HTML
//! dimension attributes (`px`, `%`, bare numbers). Only the HTML grammar was read, so `1em` fell
//! through as "no width"; the viewBox then gave the svg a ratio and it FILLED its container. Inside
//! a `width:max-content` flex pill (every MUI category chip on the udriver /trips page) the fill is
//! the 1e6 intrinsic probe width, so the whole page laid out ~3,000,000px wide, "Show more trips"
//! sat at x≈2.5M, its text was withheld as offscreen and its name read back as "a".
//!
//! Chrome 145.0.7632.116, measured on exactly this markup (body font-size 20px):
//! `a=20x20 b=40x30 c=16x16 d=16x16 e=200x200 f=20x10 g=20x20`, and the pill `w=38x15 s=12x12`.
use manuk_text::FontContext;

const HTML: &str = r#"<!doctype html><html><body style="margin:0;font-size:20px">
 <div style="width:400px"><svg id="a" width="1em" height="1em" viewBox="0 0 24 24"></svg></div>
 <div style="width:400px"><svg id="b" width="2em" height="1.5em" viewBox="0 0 24 24"></svg></div>
 <div style="width:400px"><svg id="c" width="1rem" height="1rem" viewBox="0 0 24 24"></svg></div>
 <div style="width:400px"><svg id="d" width="12pt" height="12pt"></svg></div>
 <div style="width:400px"><svg id="e" width="50%" viewBox="0 0 24 24"></svg></div>
 <div style="width:400px"><svg id="f" width="1em" viewBox="0 0 24 12"></svg></div>
 <div style="width:300px;display:flex"><svg id="g" width="1em" height="1em" viewBox="0 0 24 24"></svg><span style="flex:1 1 0">x</span></div>
 <div style="font-size:12px"><div id="w" style="width:max-content"><div id="p" style="display:flex;width:100%"><div style="display:flex"><svg id="s" width="1em" height="1em" viewBox="0 0 24 24"></svg><div style="flex:1 1 0%;width:fit-content;overflow:hidden"></div></div><div>Book</div></div></div></div>
</body></html>"#;

fn sizes(page: &manuk_page::Page, ids: &[&str]) -> String {
    let rects = page.root_box.node_rects(page.dom());
    let root = page.dom().root();
    ids.iter()
        .map(|id| {
            let hits = manuk_css::query_selector_all(page.dom(), root, &format!("#{id}"));
            match hits.first().and_then(|n| rects.get(n)) {
                Some(r) => format!("{id}={}x{}", r.width.round(), r.height.round()),
                None => format!("{id}=NO-BOX"),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn an_svg_with_em_rem_pt_dimension_attributes_is_that_size_not_the_container_width() {
    let fonts = FontContext::new();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p = manuk_page::Page::load_async(HTML, "https://svglen.test/", &fonts, 800.0).await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });
    let got = sizes(&page, &["a", "b", "c", "d", "e", "f", "g", "w", "p", "s"]);
    println!("SVG-LENGTH-UNITS {got}");
    let has = |s: &str| got.contains(s);
    assert!(
        has("a=20x20") && has("b=40x30") && has("c=16x16") && has("d=16x16") && has("f=20x10"),
        "svg width/height in em/rem/pt are lengths — Chrome 20x20 40x30 16x16 16x16 20x10 — got {got:?}"
    );
    assert!(
        has("e=200x200"),
        "svg width=50% of a 400px block is 200x200 — got {got:?}"
    );
    assert!(
        has("g=20x20"),
        "an em-sized svg as a flex item stays 20x20 — got {got:?}"
    );
    // The udriver shape: a max-content pill holding an em-sized icon must not blow up to the 1e6 probe.
    assert!(
        has("s=12x12") && has("w=38x"),
        "an em-sized icon inside a width:max-content flex pill is 12x12 in a 38px pill (Chrome), \
         not the 1,000,000px probe width — got {got:?}"
    );
}
