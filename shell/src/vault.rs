//! W7.H9: the human's password vault and autofill profile on disk. The at-rest key lives in the OS secret
//! store (Secret Service / Keychain / DPAPI via `keyring`), never beside the file; a machine with no secret
//! service gets NO vault (fail closed), not a plaintext one. Every fill goes through
//! `manuk_store::fill`, which needs a human gesture, so this module only opens, saves and lists.
//! Nothing here logs a username or password.

use std::path::PathBuf;

use anyhow::{Context, Result};
use manuk_store::fill::Profile;
use manuk_store::{signon_realm, Credential, PasswordStore};

const KEYRING_SERVICE: &str = "manuk";
const KEYRING_ACCOUNT: &str = "password-vault";

fn state_dir() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os("MANUK_STATE") {
        return Ok(PathBuf::from(d));
    }
    if let Some(d) = std::env::var_os("XDG_STATE_HOME") {
        return Ok(PathBuf::from(d).join("manuk"));
    }
    let home = std::env::var_os("HOME").context("no MANUK_STATE, XDG_STATE_HOME or HOME")?;
    Ok(PathBuf::from(home).join(".local/state/manuk"))
}

pub fn vault_path() -> Result<PathBuf> {
    Ok(state_dir()?.join("vault.bin"))
}

pub fn profile_path() -> Result<PathBuf> {
    Ok(state_dir()?.join("autofill-profile.json"))
}

/// Open the vault with its key from the OS secret store.
pub fn open() -> Result<PasswordStore> {
    let key = manuk_store::os_keyring::key(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .context("OS secret store unavailable: the password vault stays locked")?;
    PasswordStore::load_from(key, &vault_path()?)
}

/// Save `password` for the origin of `url` (replacing a saved entry for the same origin + username).
pub fn add(url: &str, username: &str, password: &str) -> Result<()> {
    let realm = signon_realm(url).context("only http(s) origins can have saved logins")?;
    let old = open()?;
    let mut fresh = PasswordStore::with_key(manuk_store::os_keyring::key(
        KEYRING_SERVICE,
        KEYRING_ACCOUNT,
    )?);
    for c in old.credentials() {
        if !(c.signon_realm == realm && c.username == username) {
            fresh.add(c.clone());
        }
    }
    fresh.add(Credential {
        signon_realm: realm,
        username: username.to_string(),
        password: password.to_string(),
    });
    let path = vault_path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    fresh.save_to(&path)
}

/// `(realm, username)` pairs, never passwords.
pub fn list() -> Result<Vec<(String, String)>> {
    Ok(open()?
        .credentials()
        .iter()
        .map(|c| (c.signon_realm.clone(), c.username.clone()))
        .collect())
}

/// The non-secret autofill profile: a JSON object of `autocomplete token -> value`.
pub fn load_profile() -> Profile {
    let mut p = Profile::default();
    if let Ok(path) = profile_path() {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(m) = serde_json::from_str::<std::collections::BTreeMap<String, String>>(&raw)
            {
                p.fields = m;
            }
        }
    }
    p
}

/// `manuk vault add <url> <username>` (password on stdin, never argv) | `manuk vault list`.
pub fn cmd(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("add") if args.len() == 3 => {
            let mut pw = String::new();
            std::io::stdin().read_line(&mut pw)?;
            let pw = pw.trim_end_matches(['\n', '\r']);
            anyhow::ensure!(!pw.is_empty(), "empty password on stdin");
            add(&args[1], &args[2], pw)?;
            println!(
                "saved login for {}",
                signon_realm(&args[1]).unwrap_or_default()
            );
            Ok(())
        }
        Some("list") => {
            for (realm, user) in list()? {
                println!("{realm}\t{user}");
            }
            Ok(())
        }
        _ => anyhow::bail!(
            "usage: manuk vault add <url> <username>   (password on stdin) | manuk vault list"
        ),
    }
}
