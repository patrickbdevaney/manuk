//! W7.H9.b gate: save-on-submit prompt (human-only), related-domain picker, vault entries list.
//! One #[test] (SpiderMonkey: one runtime per process; log capture is process-global).
//!
//! Red-able: delete `activation?;` in `offer_save` and step 1 fails; delete the `is_none()` check in
//! `SavePrompt::accept` and step 3 fails; add a password to `EntryRow` / log it and the capture asserts fail.

use std::sync::{Arc, Mutex};

use manuk_consent::test_mint;
use manuk_page::Page;
use manuk_store::fill::{fill_login, FillError};
use manuk_store::prompt::{offer_save, vault_entries, Picker};
use manuk_store::{Credential, PasswordStore};
use manuk_text::FontContext;

const NEWPW: &str = "brand-new-w7h9b-pw";
const OLDPW: &str = "vault-w7h9b-pw";

const LOGIN: &str = r#"<html><body><form id=f action=/login method=post>
  <input id=u type=email name=user autocomplete="username">
  <input id=p type=password name=pw>
</form></body></html>"#;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Capture {
        self.clone()
    }
}

fn val(page: &Page, id: &str) -> String {
    let n = page.dom().get_element_by_id(page.dom().root(), id).unwrap();
    page.dom()
        .element(n)
        .and_then(|e| e.attr("value"))
        .unwrap_or("")
        .to_string()
}

#[test]
fn save_prompt_picker_and_entries_behind_consent() {
    let log = Capture::default();
    let sub = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(log.clone())
        .finish();
    let _g = tracing::subscriber::set_default(sub);
    let fonts = FontContext::new();
    let human = test_mint::activation();

    // A login form on www.bank.example, a human types a NEW password and submits.
    let mut page = Page::load(LOGIN, "https://www.bank.example/login", &fonts, 800.0);
    let u = page
        .dom()
        .get_element_by_id(page.dom().root(), "u")
        .unwrap();
    let p = page
        .dom()
        .get_element_by_id(page.dom().root(), "p")
        .unwrap();
    page.dispatch_input(u, "alice", &fonts, 800.0);
    page.dispatch_input(p, NEWPW, &fonts, 800.0);

    let mut store = PasswordStore::with_key([9u8; 32]);

    // 1. agent / script submit (no activation): never a prompt.
    assert!(
        offer_save(page.dom(), &store, None).is_none(),
        "agent submit must not prompt"
    );

    // 2. human submit: prompt appears; Debug is redacted.
    let prompt = offer_save(page.dom(), &store, Some(&human)).expect("human submit prompts");
    assert_eq!(prompt.realm, "https://www.bank.example:443");
    assert!(!prompt.is_update);
    assert!(!format!("{prompt:?}").contains(NEWPW));
    assert!(!format!("{prompt:?}").contains("alice"));

    // 3. accept needs a gesture too; with one, the credential comes back to be saved.
    let again = offer_save(page.dom(), &store, Some(&human)).unwrap();
    assert!(matches!(again.accept(None), Err(FillError::NoHumanGesture)));
    let cred = prompt.accept(Some(&human)).unwrap();
    assert_eq!(cred.password, NEWPW);
    store.add(cred);
    // already saved unchanged -> no re-prompt
    assert!(offer_save(page.dom(), &store, Some(&human)).is_none());
    // changed password -> update prompt
    page.dispatch_input(p, "changed-w7h9b", &fonts, 800.0);
    assert!(
        offer_save(page.dom(), &store, Some(&human))
            .unwrap()
            .is_update
    );

    // 4. picker: a credential saved for a sibling host is only a suggestion; a pick fills.
    let mut vault = PasswordStore::with_key([9u8; 32]);
    vault.add(Credential {
        signon_realm: "https://accounts.bank.example:443".into(),
        username: "alice".into(),
        password: OLDPW.into(),
    });
    let mut page2 = Page::load(LOGIN, "https://www.bank.example/login", &fonts, 800.0);
    let err = fill_login(&mut page2, &vault, Some(&human), &fonts, 800.0).unwrap_err();
    let picker = Picker::from_fill_error(err).expect("related domain -> picker");
    let rows = picker.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].realm, "https://accounts.bank.example:443");
    assert!(matches!(
        picker.pick(0, &mut page2, None, &fonts, 800.0),
        Err(FillError::NoHumanGesture)
    ));
    assert_eq!(val(&page2, "p"), "", "refused pick typed nothing");
    picker
        .pick(0, &mut page2, Some(&human), &fonts, 800.0)
        .unwrap();
    assert_eq!(val(&page2, "p"), OLDPW);
    assert_eq!(val(&page2, "u"), "alice");

    // 5. entries list: realm + username, no password anywhere.
    let list = vault_entries(&vault);
    assert_eq!(list.len(), 1);
    assert!(!format!("{list:?}").contains(OLDPW));

    // 6. no credential in the log capture; none in the a11y/redacted view of the tool result.
    let logged = String::from_utf8_lossy(&log.0.lock().unwrap()).to_string();
    for s in [NEWPW, OLDPW, "changed-w7h9b"] {
        assert!(!logged.contains(s), "secret leaked into log");
        assert!(
            !manuk_net::secrets::redact(&format!("x {s} y")).contains(s),
            "not redacted: {s}"
        );
    }
}
