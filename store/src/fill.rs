//! W7.H9: the fill layer — find a login form or an autofill-able field in a page and type a saved value
//! into it, the way a person's password manager does, behind the consent model:
//!
//! * every fill needs a [`HumanActivation`] (a real key press or click, minted only by the shell's winit
//!   loop). An agent driver, a page script or a timer has none, so it gets [`FillError::NoHumanGesture`].
//! * the vault is read for the page's own origin only: exact `scheme://host:port` fills silently on the
//!   human gesture; a related-domain match is returned as a *suggestion* the human must pick.
//! * payment-card (`cc-*`) and one-time-code fields are never autofilled.
//! * the password joins `manuk_net::secrets` (origin-bound, redacted from every tool result) and nothing
//!   here logs a value: reports carry node ids and counts, `Debug` of a [`Credential`] is redacted.

use std::collections::BTreeMap;

use manuk_consent::HumanActivation;
use manuk_dom::{Dom, NodeId};
use manuk_page::Page;
use manuk_text::FontContext;

use crate::{Credential, Match, PasswordStore, Suggestion};

#[derive(Debug, PartialEq, Eq)]
pub struct LoginForm {
    pub username: Option<NodeId>,
    pub password: NodeId,
}

#[derive(Debug)]
pub enum FillError {
    /// No human gesture in scope: the agent / a page script / a timer asked.
    NoHumanGesture,
    NoLoginForm,
    NoCredential,
    /// Only related-domain credentials exist: show these to the human, who picks one.
    NeedsPick(Vec<Suggestion>),
}

impl std::fmt::Display for FillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FillError::NoHumanGesture => write!(f, "fill refused: no human gesture"),
            FillError::NoLoginForm => write!(f, "no login form on this page"),
            FillError::NoCredential => write!(f, "no saved credential for this origin"),
            FillError::NeedsPick(s) => {
                write!(f, "{} related-domain suggestion(s): pick one", s.len())
            }
        }
    }
}

/// What was filled. Counts and ids only; never a value.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FillReport {
    pub username_filled: bool,
    pub password_filled: bool,
    pub fields_filled: usize,
}

fn attr<'a>(dom: &'a Dom, n: NodeId, name: &str) -> Option<&'a str> {
    dom.element(n).and_then(|e| e.attr(name))
}

fn input_type(dom: &Dom, n: NodeId) -> String {
    attr(dom, n, "type").unwrap_or("text").to_ascii_lowercase()
}

fn fillable(dom: &Dom, n: NodeId) -> bool {
    dom.tag_name(n) == Some("input")
        && attr(dom, n, "disabled").is_none()
        && attr(dom, n, "readonly").is_none()
}

/// The first visible-by-markup password input and the text-like input just before it in the same form
/// (or the same document when it has no form).
pub fn find_login_form(dom: &Dom) -> Option<LoginForm> {
    let all: Vec<NodeId> = dom
        .descendants(dom.root())
        .filter(|&n| dom.tag_name(n) == Some("input"))
        .collect();
    let pw = *all
        .iter()
        .find(|&&n| fillable(dom, n) && input_type(dom, n) == "password")?;
    let form_of = |n: NodeId| {
        let mut cur = dom.parent(n);
        while let Some(p) = cur {
            if dom.tag_name(p) == Some("form") {
                return Some(p);
            }
            cur = dom.parent(p);
        }
        None
    };
    let pw_form = form_of(pw);
    let mut username = None;
    for &n in &all {
        if n == pw {
            break;
        }
        if fillable(dom, n)
            && form_of(n) == pw_form
            && matches!(input_type(dom, n).as_str(), "text" | "email" | "tel")
        {
            username = Some(n); // keep the LAST text-like input before the password field
        }
    }
    Some(LoginForm {
        username,
        password: pw,
    })
}

fn set_value(page: &mut Page, node: NodeId, value: &str, fonts: &FontContext, vw: f32) {
    page.dispatch_input(node, value, fonts, vw);
}

/// Fill the page's login form with the credential saved for its exact origin.
pub fn fill_login(
    page: &mut Page,
    store: &PasswordStore,
    activation: Option<&HumanActivation>,
    fonts: &FontContext,
    viewport_width: f32,
) -> Result<FillReport, FillError> {
    if activation.is_none() {
        return Err(FillError::NoHumanGesture);
    }
    let url = page.dom().document_url().to_string();
    let form = find_login_form(page.dom()).ok_or(FillError::NoLoginForm)?;
    let cred = credential_for(store, &url, activation)?;
    fill_credential(page, &cred, &form, activation, fonts, viewport_width)
}

/// The saved login for `url`'s exact origin; related-domain matches come back as `NeedsPick`.
pub fn credential_for(
    store: &PasswordStore,
    url: &str,
    activation: Option<&HumanActivation>,
) -> Result<Credential, FillError> {
    if activation.is_none() {
        return Err(FillError::NoHumanGesture);
    }
    let mut sugg = store.autofill(url);
    if sugg.is_empty() {
        return Err(FillError::NoCredential);
    }
    if sugg[0].kind != Match::Exact {
        return Err(FillError::NeedsPick(sugg));
    }
    Ok(sugg.swap_remove(0).credential)
}

/// Fill `form` with `cred` (also the entry point after a human picked a related-domain suggestion).
pub fn fill_credential(
    page: &mut Page,
    cred: &Credential,
    form: &LoginForm,
    activation: Option<&HumanActivation>,
    fonts: &FontContext,
    viewport_width: f32,
) -> Result<FillReport, FillError> {
    if activation.is_none() {
        return Err(FillError::NoHumanGesture);
    }
    let url = page.dom().document_url().to_string();
    // Origin-bind the secret BEFORE typing it: redaction and the egress check cover it from this instant.
    let label = format!("vault:{}", cred.signon_realm);
    if manuk_net::secrets::register(&label, &cred.password, &url).is_err() {
        return Err(FillError::NoCredential);
    }
    let mut rep = FillReport::default();
    if let Some(u) = form.username {
        set_value(page, u, &cred.username, fonts, viewport_width);
        rep.username_filled = true;
        rep.fields_filled += 1;
    }
    set_value(page, form.password, &cred.password, fonts, viewport_width);
    rep.password_filled = true;
    rep.fields_filled += 1;
    Ok(rep)
}

/// Non-secret personal details for form autofill, keyed by the HTML `autocomplete` token
/// (`name`, `email`, `tel`, `street-address`, `postal-code`, `country-name` …).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub fields: BTreeMap<String, String>,
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Profile({} fields)", self.fields.len())
    }
}

/// Tokens that are never autofilled, whatever the profile holds.
fn never_fill(token: &str) -> bool {
    token.starts_with("cc-")
        || matches!(
            token,
            "current-password" | "new-password" | "one-time-code" | "password"
        )
}

/// Fill every input whose `autocomplete` token the profile knows. Needs a human gesture.
pub fn fill_profile(
    page: &mut Page,
    profile: &Profile,
    activation: Option<&HumanActivation>,
    fonts: &FontContext,
    viewport_width: f32,
) -> Result<FillReport, FillError> {
    if activation.is_none() {
        return Err(FillError::NoHumanGesture);
    }
    let mut todo: Vec<(NodeId, String)> = Vec::new();
    {
        let dom = page.dom();
        for n in dom.descendants(dom.root()) {
            if !fillable(dom, n) || matches!(input_type(dom, n).as_str(), "password" | "hidden") {
                continue;
            }
            let ac = attr(dom, n, "autocomplete").unwrap_or("");
            let tokens: Vec<&str> = ac.split_whitespace().collect();
            if tokens.iter().any(|t| never_fill(t)) {
                continue;
            }
            if let Some(v) = tokens.iter().rev().find_map(|t| profile.fields.get(*t)) {
                todo.push((n, v.clone()));
            }
        }
    }
    let mut rep = FillReport::default();
    for (n, v) in todo {
        set_value(page, n, &v, fonts, viewport_width);
        rep.fields_filled += 1;
    }
    if rep.fields_filled == 0 {
        return Err(FillError::NoLoginForm);
    }
    Ok(rep)
}
