//! W7.H3 gate (page level): with human-mode blocking ON, EasyList-style cosmetic rules hide
//! ad containers in a real `Page` (display:none), generic + site-specific; with it OFF (agent mode)
//! nothing is hidden. Each assertion can go red: flipping `set_enabled` or the list breaks it.
//! Process-global switch ⇒ a single test.

use manuk_text::FontContext;

const HTML: &str = r##"<!doctype html><html><body>
  <div id="sponsored-box">ad</div><div class="ad-slot">ad</div>
  <div class="promo-banner">promo</div><p class="content">real article</p>
</body></html>"##;

fn hidden(page: &manuk_page::Page, sel: &str) -> bool {
    let dom = page.dom();
    let n = manuk_css::query_selector_all(dom, dom.root(), sel)[0];
    page.styles_of(n).map(|s| s.display) == Some(manuk_css::Display::None)
}

#[test]
fn cosmetic_filtering_hides_ads_only_in_human_mode() {
    let fonts = FontContext::new();
    manuk_net::humanblock::set_list(Some(
        "###sponsored-box\nexample.org##.promo-banner\n##.ad-slot\n".into(),
    ));
    manuk_net::humanblock::set_enabled(true);
    let p = manuk_page::Page::load(HTML, "https://example.org/a", &fonts, 1280.0);
    assert!(hidden(&p, "#sponsored-box"), "id rule");
    assert!(hidden(&p, ".ad-slot"), "generic class rule");
    assert!(hidden(&p, ".promo-banner"), "site-specific rule");
    assert!(!hidden(&p, ".content"), "article text must stay visible");
    // Site-specific rule must NOT leak onto other sites.
    let q = manuk_page::Page::load(HTML, "https://other.net/a", &fonts, 1280.0);
    assert!(
        !hidden(&q, ".promo-banner"),
        "example.org rule leaked to other.net"
    );
    assert!(hidden(&q, ".ad-slot"));
    // Agent mode: off.
    manuk_net::humanblock::set_enabled(false);
    let r = manuk_page::Page::load(HTML, "https://example.org/a", &fonts, 1280.0);
    assert!(!hidden(&r, ".ad-slot"), "agent mode must not hide anything");
    manuk_net::humanblock::set_list(None);
}
