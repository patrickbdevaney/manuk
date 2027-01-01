//! W7.H9.b: the human-facing halves of the password manager — the save-on-submit prompt, the
//! related-domain picker and the vault entries list. Pure state + the consent checks; the shell only
//! draws them.
//!
//! * a save prompt is offered ONLY for a submit a person made (a [`HumanActivation`]); an agent-driven or
//!   script-driven submit gets `None`, so nothing is ever prompted or saved without a human;
//! * accepting needs a fresh activation too (the click on "Save");
//! * the picker lists related-domain suggestions by realm + username; a pick fills via `fill_credential`;
//! * entries lists carry no password field at all; `Debug` of a prompt is redacted; the pending password
//!   is origin-bound in `manuk_net::secrets` so it is redacted from every tool result while it waits.

use manuk_consent::HumanActivation;
use manuk_dom::Dom;
use manuk_page::Page;
use manuk_text::FontContext;

use crate::fill::{fill_credential, find_login_form, FillError, FillReport};
use crate::{signon_realm, Credential, PasswordStore, Suggestion};

/// A pending "Save password for this site?" offer.
pub struct SavePrompt {
    pub realm: String,
    pub username: String,
    /// true when an entry for this realm + username exists with a different password.
    pub is_update: bool,
    password: String,
}

impl std::fmt::Debug for SavePrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavePrompt")
            .field("realm", &self.realm)
            .field("username", &"<redacted>")
            .field("password", &"<redacted>")
            .field("is_update", &self.is_update)
            .finish()
    }
}

fn value(dom: &Dom, n: manuk_dom::NodeId) -> String {
    dom.element(n)
        .and_then(|e| e.attr("value"))
        .unwrap_or("")
        .to_string()
}

/// Cheap, keyring-free precheck: does this page hold a human-submitted login form with a non-empty
/// password? The shell must call this BEFORE opening the vault, so a form without a password field
/// (search box, comment form) never touches the OS keyring (N1: a locked keyring blocked the UI thread).
pub fn wants_save_offer(dom: &Dom, activation: Option<&HumanActivation>) -> bool {
    if activation.is_none() {
        return false;
    }
    match find_login_form(dom) {
        Some(f) => !value(dom, f.password).is_empty(),
        None => false,
    }
}

/// Called when a login form is submitted. Returns a prompt only for a human submit with a non-empty
/// password that the vault does not already hold unchanged.
pub fn offer_save(
    dom: &Dom,
    store: &PasswordStore,
    activation: Option<&HumanActivation>,
) -> Option<SavePrompt> {
    activation?;
    let form = find_login_form(dom)?;
    let username = form.username.map(|u| value(dom, u)).unwrap_or_default();
    offer_save_values(
        &dom.document_url().to_string(),
        username,
        value(dom, form.password),
        store,
        activation,
    )
}

/// [`offer_save`] for a submit whose page is not in this process (an isolated tab).
pub fn offer_save_values(
    url: &str,
    username: String,
    password: String,
    store: &PasswordStore,
    activation: Option<&HumanActivation>,
) -> Option<SavePrompt> {
    activation?;
    let realm = signon_realm(url)?;
    if password.is_empty() {
        return None;
    }
    let mut is_update = false;
    for c in store.credentials() {
        if c.signon_realm == realm && c.username == username {
            if c.password == password {
                return None; // already saved, nothing to ask
            }
            is_update = true;
        }
    }
    // Origin-bind the pending secret so it is redacted from tool results while the prompt is open.
    let _ = manuk_net::secrets::register(&format!("pending:{realm}"), &password, url);
    Some(SavePrompt {
        realm,
        username,
        is_update,
        password,
    })
}

impl SavePrompt {
    /// The human clicked "Save": hand back the credential to persist. Refused without an activation.
    pub fn accept(self, activation: Option<&HumanActivation>) -> Result<Credential, FillError> {
        if activation.is_none() {
            return Err(FillError::NoHumanGesture);
        }
        Ok(Credential {
            signon_realm: self.realm,
            username: self.username,
            password: self.password,
        })
    }
}

/// One row of the picker / vault list: where and who, never the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    pub realm: String,
    pub username: String,
}

/// The vault entries list (what the "saved passwords" screen shows).
pub fn vault_entries(store: &PasswordStore) -> Vec<EntryRow> {
    store
        .credentials()
        .iter()
        .map(|c| EntryRow {
            realm: c.signon_realm.clone(),
            username: c.username.clone(),
        })
        .collect()
}

/// The related-domain picker: the human chooses which saved login to type.
#[derive(Debug)]
pub struct Picker {
    suggestions: Vec<Suggestion>,
}

impl Picker {
    /// Build from the `NeedsPick` outcome of `fill_login`.
    pub fn from_fill_error(e: FillError) -> Option<Picker> {
        match e {
            FillError::NeedsPick(suggestions) if !suggestions.is_empty() => {
                Some(Picker { suggestions })
            }
            _ => None,
        }
    }

    pub fn rows(&self) -> Vec<EntryRow> {
        self.suggestions
            .iter()
            .map(|s| EntryRow {
                realm: s.credential.signon_realm.clone(),
                username: s.credential.username.clone(),
            })
            .collect()
    }

    /// Suggestion `idx` itself, for a page in another process. Needs the human's activation.
    pub fn credential(
        &self,
        idx: usize,
        activation: Option<&HumanActivation>,
    ) -> Result<Credential, FillError> {
        if activation.is_none() {
            return Err(FillError::NoHumanGesture);
        }
        self.suggestions
            .get(idx)
            .map(|s| s.credential.clone())
            .ok_or(FillError::NoCredential)
    }

    /// Fill the page's login form with suggestion `idx`. Needs the human's activation (the click).
    pub fn pick(
        &self,
        idx: usize,
        page: &mut Page,
        activation: Option<&HumanActivation>,
        fonts: &FontContext,
        viewport_width: f32,
    ) -> Result<FillReport, FillError> {
        if activation.is_none() {
            return Err(FillError::NoHumanGesture);
        }
        let cred = &self
            .suggestions
            .get(idx)
            .ok_or(FillError::NoCredential)?
            .credential;
        let form = find_login_form(page.dom()).ok_or(FillError::NoLoginForm)?;
        fill_credential(page, cred, &form, activation, fonts, viewport_width)
    }
}
