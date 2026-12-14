//! W7.H5.3.a.a — `mask: var(--un-icon) no-repeat` (unocss/tailwind icon sets, crates.io's i-mdi:*)
//! must paint the background THROUGH the mask, not as a solid square. The minimal cascade has no
//! custom properties, so the `var()` is substituted from Stylo's computed custom-property set.
#![cfg(feature = "stylo")]
use manuk_text::FontContext;

const SVG: &str = "url(\"data:image/svg+xml;utf8,%3Csvg viewBox='0 0 24 24' width='1em' height='1em' xmlns='http://www.w3.org/2000/svg' %3E%3Cpath fill='black' d='M12 2L1 21h22'/%3E%3C/svg%3E\")";

fn masked(css: &str) -> usize {
    let html = format!("<style>{css}</style><span class=i></span>");
    let fonts = FontContext::new();
    let page = manuk_page::Page::load(&html, "https://example.test/", &fonts, 400.0);
    // The mask bitmap is fetched later (fetch_and_apply_masks); the cascade's job is to
    // surface the URL on the computed style so that fetch happens at all.
    page.styles_map()
        .values()
        .filter(|s| {
            s.mask_image
                .as_deref()
                .is_some_and(|u| u.starts_with("data:image/svg"))
        })
        .count()
}

#[test]
fn var_mask_shorthand_is_applied() {
    let var = format!(".i{{--un-icon:{SVG};-webkit-mask:var(--un-icon) no-repeat;mask:var(--un-icon) no-repeat;background-color:red;width:50px;height:50px;display:inline-block}}");
    assert_eq!(masked(&var), 1, "var() mask must produce a mask_image");
}

#[test]
fn literal_mask_still_applied() {
    let lit = format!(".i{{mask:{SVG} no-repeat;background-color:red;width:50px;height:50px;display:inline-block}}");
    assert_eq!(masked(&lit), 1);
}

#[test]
fn undefined_var_mask_is_not_applied() {
    let none = ".i{mask:var(--nope) no-repeat;background-color:red;width:50px;height:50px;display:inline-block}";
    assert_eq!(masked(none), 0);
}
