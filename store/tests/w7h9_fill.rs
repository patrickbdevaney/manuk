//! W7.H9 gate: the password manager + form autofill, behind the consent model.
//! One #[test]: SpiderMonkey allows one runtime per process and the log capture is process-global.
//!
//! Red-able: delete the `activation.is_none()` early return in `store/src/fill.rs` and step 1 fails; drop the
//! `secrets::register` call and the redaction / egress asserts fail; restore the derived `Debug` on
//! `Credential` and the debug-leak assert fails.

use std::sync::{Arc, Mutex};

use manuk_consent::test_mint;
use manuk_page::Page;
use manuk_store::fill::{
    fill_credential, fill_login, fill_profile, find_login_form, FillError, Profile,
};
use manuk_store::{Credential, PasswordStore};
use manuk_text::FontContext;

const PW: &str = "Tr0ub4dor&3-w7h9-pw";
const PW2: &str = "second-w7h9-pw";
const USER: &str = "alice@bank.example";

const LOGIN: &str = r#"<html><body>
<input id=q type=search name=q>
<form id=f action=/login method=get>
  <input id=u type=email name=user autocomplete="username">
  <input id=p type=password name=pw autocomplete="current-password">
  <input id=card type=text name=cc autocomplete="cc-number">
  <input id=mail type=text name=mail autocomplete="email">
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

fn store_with(realm: &str) -> PasswordStore {
    let mut s = PasswordStore::with_key([7u8; 32]);
    s.add(Credential {
        signon_realm: realm.into(),
        username: USER.into(),
        password: PW.into(),
    });
    s
}

#[test]
fn password_manager_and_autofill_behind_consent() {
    let log = Capture::default();
    let sub = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(log.clone())
        .finish();
    let _g = tracing::subscriber::set_default(sub);

    let fonts = FontContext::new();
    let human = test_mint::activation();
    let store = store_with(&manuk_store::signon_realm("https://bank.example/").unwrap());

    // The login form is the password input plus the text-like input before it IN ITS FORM (not the search box).
    let mut page = Page::load(LOGIN, "https://bank.example/login", &fonts, 1024.0);
    let form = find_login_form(page.dom()).expect("login form");
    let id_of = |p: &Page, n| p.dom().element(n).and_then(|e| e.id()).map(str::to_string);
    assert_eq!(id_of(&page, form.password).as_deref(), Some("p"));
    assert_eq!(id_of(&page, form.username.unwrap()).as_deref(), Some("u"));

    // 1. No human gesture (agent / timer / script): refused, nothing typed.
    let r = fill_login(&mut page, &store, None, &fonts, 1024.0);
    assert!(matches!(r, Err(FillError::NoHumanGesture)), "{r:?}");
    assert_eq!(val(&page, "p"), "");
    assert_eq!(val(&page, "u"), "");

    // 2. Human gesture, exact origin: both fields filled.
    let rep = fill_login(&mut page, &store, Some(&human), &fonts, 1024.0).expect("fill");
    assert!(rep.username_filled && rep.password_filled);
    assert_eq!(val(&page, "u"), USER);
    assert_eq!(val(&page, "p"), PW);

    // 3. Another origin: a related-domain credential is a suggestion, never a silent fill.
    // (A different password: a secret is bound to the first origin it fills, so PW itself fails closed
    // here, which is the point of the binding.)
    let mut store2 = PasswordStore::with_key([7u8; 32]);
    store2.add(Credential {
        signon_realm: manuk_store::signon_realm("https://bank.example/").unwrap(),
        username: USER.into(),
        password: PW2.into(),
    });
    let mut other = Page::load(LOGIN, "https://login.bank.example/", &fonts, 1024.0);
    let r = fill_login(&mut other, &store2, Some(&human), &fonts, 1024.0);
    assert!(
        matches!(r, Err(FillError::NeedsPick(ref s)) if s.len() == 1),
        "{r:?}"
    );
    assert_eq!(val(&other, "p"), "");
    // ...and the human's pick then fills it.
    let pick = match r {
        Err(FillError::NeedsPick(mut s)) => s.remove(0).credential,
        _ => unreachable!(),
    };
    let f2 = find_login_form(other.dom()).unwrap();
    fill_credential(&mut other, &pick, &f2, Some(&human), &fonts, 1024.0).unwrap();
    assert_eq!(val(&other, "p"), PW2);
    // PW is bound to bank.example: typing it on the related host is refused, fail closed.
    let f3 = find_login_form(other.dom()).unwrap();
    let bound = Credential {
        password: PW.into(),
        ..pick.clone()
    };
    assert!(fill_credential(&mut other, &bound, &f3, Some(&human), &fonts, 1024.0).is_err());

    // 4. Unrelated origin and a scheme downgrade get nothing.
    for url in ["https://evil.example/", "http://bank.example/login"] {
        let mut p = Page::load(LOGIN, url, &fonts, 1024.0);
        let r = fill_login(&mut p, &store, Some(&human), &fonts, 1024.0);
        assert!(matches!(r, Err(FillError::NoCredential)), "{url}: {r:?}");
        assert_eq!(val(&p, "p"), "");
    }

    // 5. The secret is registered: redacted from anything the tool layer returns, and origin-bound.
    let leaky = format!("value={PW} enc={}", PW.replace('&', "%26"));
    let red = manuk_net::secrets::redact(&leaky);
    assert!(!red.contains(PW) && !red.contains("%26"), "{red}");
    assert!(manuk_net::secrets::check(PW, "https://evil.example/x", "page request").is_err());

    // 6. Credentials never print: Debug of the credential / errors / reports, the sealed vault bytes, the
    //    page's accessibility tree (what an agent observes), and everything the log channel carried.
    let dbg = format!(
        "{:?} {:?} {:?} {:?}",
        store.credentials(),
        rep,
        pick,
        FillError::NoCredential
    );
    assert!(!dbg.contains(PW) && !dbg.contains(USER), "{dbg}");
    let sealed = store.seal().unwrap();
    assert!(!sealed.windows(PW.len()).any(|w| w == PW.as_bytes()));
    let tree = format!("{:?}", page.a11y_tree_with_focus(None));
    assert!(
        !tree.contains(PW),
        "password value leaked into the a11y tree"
    );

    // 7. Vault file: 0600, round-trips with the key, refuses another key.
    let dir = std::env::temp_dir().join(format!("manuk-w7h9-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault.bin");
    store.save_to(&path).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        PasswordStore::load_from([7u8; 32], &path)
            .unwrap()
            .credentials()
            .len(),
        1
    );
    assert!(PasswordStore::load_from([8u8; 32], &path).is_err());
    assert!(PasswordStore::load_from([7u8; 32], &dir.join("none.bin"))
        .unwrap()
        .credentials()
        .is_empty());
    let _ = std::fs::remove_dir_all(&dir);

    // 8. Profile autofill: needs the gesture; fills autocomplete=email; never cc-* nor passwords.
    let mut profile = Profile::default();
    profile.fields.insert("email".into(), "a@x.example".into());
    profile
        .fields
        .insert("cc-number".into(), "4111111111111111".into());
    profile
        .fields
        .insert("current-password".into(), "nope".into());
    let mut p3 = Page::load(LOGIN, "https://shop.example/", &fonts, 1024.0);
    assert!(matches!(
        fill_profile(&mut p3, &profile, None, &fonts, 1024.0),
        Err(FillError::NoHumanGesture)
    ));
    assert_eq!(val(&p3, "mail"), "");
    fill_profile(&mut p3, &profile, Some(&human), &fonts, 1024.0).unwrap();
    assert_eq!(val(&p3, "mail"), "a@x.example");
    assert_eq!(val(&p3, "card"), "");
    assert_eq!(val(&p3, "p"), "");

    // 9. The log channel carried none of it.
    let logged = String::from_utf8_lossy(&log.0.lock().unwrap()).to_string();
    for s in [PW, PW2, USER, "4111111111111111"] {
        assert!(!logged.contains(s), "log leaked a credential: {s}");
    }
}
