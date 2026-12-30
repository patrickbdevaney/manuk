//! FL.H1.10.a — a variable webfont (`font-weight: 100 900`, one file) draws the requested weight.
//! MDN's Inter is one such file, and every bold run on the page came out regular.
//! Uses Ubuntu's variable face where installed (the sprint and CI hosts run Ubuntu).

use manuk_text::{FontContext, FontKey};

#[test]
fn a_variable_webfont_is_bold_when_asked() {
    let path = "/usr/share/fonts/truetype/ubuntu/Ubuntu[wdth,wght].ttf";
    let Ok(data) = std::fs::read(path) else {
        eprintln!("SKIP: {path} is not installed");
        return;
    };
    let fonts = FontContext::new();
    fonts.register_named_font("fl-h110a-var", data, Some((100, 800)));
    let family = fonts.resolve_family(&["fl-h110a-var".to_string()]);
    let ink_and_width = |weight: u16| {
        let key = FontKey {
            family,
            weight,
            italic: false,
            pua_family: None,
        };
        let run = fonts.shape_bidi("Reference", key, 32.0, false);
        let ink: u64 = run
            .glyphs
            .iter()
            .filter_map(|g| {
                let wght = fonts.variation_weight(g.face, key);
                fonts.rasterize_styled(g.glyph_id, g.face, 32.0, g.x, false, wght)
            })
            .flat_map(|b| b.coverage.clone())
            .map(u64::from)
            .sum();
        assert!(
            !fonts.needs_synthetic_bold(key),
            "emboldened twice at {weight}"
        );
        (ink, run.width, fonts.measure("Reference", key, 32.0))
    };
    let (thin_ink, thin_w, thin_m) = ink_and_width(400);
    let (bold_ink, bold_w, bold_m) = ink_and_width(700);
    assert!(
        bold_ink * 10 > thin_ink * 13,
        "700 is not heavier than 400: {bold_ink} vs {thin_ink}"
    );
    assert!(bold_w > thin_w, "700 is not wider: {bold_w} vs {thin_w}");
    assert!(
        bold_m > thin_m,
        "measure ignores the weight: {bold_m} vs {thin_m}"
    );
}
