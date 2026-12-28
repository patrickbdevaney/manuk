//! PQC.3: secrets at rest. Everything manuk persists that grants access (the cookie jar today) is sealed with
//! XChaCha20-Poly1305 under a 256-bit key. Blob layout: `MKS1 || nonce(24) || ciphertext+tag`; the magic is
//! also the AAD. The key comes from `MANUK_STATE_KEY` (64 hex chars: headless/CI) or from the provider the
//! front-end registers (the shell registers the OS keyring). **No key => no persistence** (fail closed); a wrong
//! key or a tampered blob is an error, never a silent fallback to plaintext or to an empty jar that overwrites it.
use chacha20poly1305::aead::{Aead, KeyInit, OsRng, Payload};
use chacha20poly1305::{AeadCore, Key, XChaCha20Poly1305, XNonce};

pub const MAGIC: &[u8; 4] = b"MKS1";

pub type KeyProvider = fn() -> Result<[u8; 32], String>;
static PROVIDER: std::sync::OnceLock<KeyProvider> = std::sync::OnceLock::new();
static CACHED: std::sync::OnceLock<[u8; 32]> = std::sync::OnceLock::new();

/// Register the at-rest key source (once per process; the shell passes its OS-keyring lookup).
pub fn set_key_provider(p: KeyProvider) {
    let _ = PROVIDER.set(p);
}

fn parse_hex_key(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut k = [0u8; 32];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(k)
}

/// The 256-bit state key, or why there is none.
pub fn state_key() -> Result<[u8; 32], String> {
    if let Ok(v) = std::env::var("MANUK_STATE_KEY") {
        return parse_hex_key(&v)
            .ok_or_else(|| "MANUK_STATE_KEY must be 64 hex characters".to_string());
    }
    if let Some(k) = CACHED.get() {
        return Ok(*k);
    }
    let p = PROVIDER.get().ok_or_else(|| {
        "no state key (set MANUK_STATE_KEY or use the shell's OS keyring)".to_string()
    })?;
    let k = p()?;
    let _ = CACHED.set(k);
    Ok(k)
}

pub fn seal(key: &[u8; 32], plaintext: &[u8]) -> Vec<u8> {
    let c = XChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let ct = c
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad: MAGIC,
            },
        )
        .expect("XChaCha20-Poly1305 encrypt cannot fail for in-memory input");
    let mut out = Vec::with_capacity(4 + 24 + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

pub fn is_sealed(blob: &[u8]) -> bool {
    blob.starts_with(MAGIC)
}

pub fn open(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, String> {
    if !is_sealed(blob) || blob.len() < 4 + 24 + 16 {
        return Err("not a sealed blob".into());
    }
    let c = XChaCha20Poly1305::new(Key::from_slice(key));
    c.decrypt(
        XNonce::from_slice(&blob[4..28]),
        Payload {
            msg: &blob[28..],
            aad: MAGIC,
        },
    )
    .map_err(|_| "AEAD open failed (wrong key or tampered file)".to_string())
}

/// Write `blob` mode 0600 via temp file + rename.
pub fn write_private(path: &std::path::Path, blob: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(blob)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_wrong_key_and_tamper() {
        let k = [7u8; 32];
        let b = seal(&k, b"canary");
        assert!(!b.windows(6).any(|w| w == b"canary"));
        assert_eq!(open(&k, &b).unwrap(), b"canary");
        assert!(open(&[8u8; 32], &b).is_err());
        let mut t = b.clone();
        *t.last_mut().unwrap() ^= 1;
        assert!(open(&k, &t).is_err());
    }
}
