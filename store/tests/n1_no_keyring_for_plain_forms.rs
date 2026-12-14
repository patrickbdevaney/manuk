//! GUI.1 N1: a form without a typed password must not need the vault (OS keyring) at all.
//! Red-able: make `wants_save_offer` return true unconditionally and the plain-form asserts fail.
use manuk_consent::test_mint;
use manuk_page::Page;
use manuk_store::prompt::wants_save_offer;
use manuk_text::FontContext;

#[test]
fn only_a_typed_password_wants_the_vault() {
    let fonts = FontContext::new();
    let human = test_mint::activation();
    let plain = Page::load(
        r#"<form action=/s><input name=q value=hi></form>"#,
        "https://a.example/",
        &fonts,
        800.0,
    );
    assert!(!wants_save_offer(plain.dom(), Some(&human)), "search form");
    let mut login = Page::load(
        r#"<form method=post><input id=u autocomplete=username><input id=p type=password></form>"#,
        "https://a.example/l",
        &fonts,
        800.0,
    );
    let d = login.dom();
    let p = d.get_element_by_id(d.root(), "p").unwrap();
    assert!(
        !wants_save_offer(login.dom(), Some(&human)),
        "empty password"
    );
    login.dispatch_input(p, "pw", &fonts, 800.0);
    assert!(wants_save_offer(login.dom(), Some(&human)));
    assert!(!wants_save_offer(login.dom(), None), "agent submit");
}
