//! W3.19: Web Bot Auth (draft-meunier-web-bot-auth-architecture, RFC 9421 HTTP Message Signatures).
//!
//! The operator hands the browser an Ed25519 key (`--agent-key <jwk>`) and the URL of the key
//! directory they host (`--signature-agent <url>`). Every request the browser makes on a page's
//! behalf then carries `Signature-Agent`, `Signature-Input` and `Signature` (and `Content-Digest`
//! when it has a body), so a site that verifies Web Bot Auth can tell who is asking. The identity is
//! the operator's, not manuk's. Nothing here evades anything: an unsigned request is still sent
//! exactly as before when no key is configured.
//!
//! Covered components: `@authority`, `signature-agent;key="sig1"`, and `content-digest` for bodies.

use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};
use url::Url;

struct Identity {
    key: Ed25519KeyPair,
    /// RFC 7638 thumbprint of the public JWK (the `keyid`).
    keyid: String,
    x: String,
    agent: String,
    /// PQC.4: hybrid Ed25519 + ML-DSA-65 key, present only when `MANUK_BOTAUTH_HYBRID=1` (default off).
    hybrid: Option<crate::pqsig::HybridKey>,
}

static IDENTITY: OnceLock<Identity> = OnceLock::new();

/// Install the signing identity from a JWK (`{"kty":"OKP","crv":"Ed25519","d":..,"x":..}`; a file
/// path or the JSON itself) and the operator's `Signature-Agent` URL. Once per process.
pub fn configure(jwk: &str, signature_agent: &str) -> Result<()> {
    let text = if jwk.trim_start().starts_with('{') {
        jwk.to_string()
    } else {
        std::fs::read_to_string(jwk).with_context(|| format!("reading --agent-key {jwk}"))?
    };
    let v: serde_json::Value = serde_json::from_str(&text).context("--agent-key is not JSON")?;
    if v["kty"] != "OKP" || v["crv"] != "Ed25519" {
        bail!("--agent-key must be an Ed25519 JWK (kty OKP, crv Ed25519)");
    }
    let d = URL_SAFE_NO_PAD
        .decode(
            v["d"]
                .as_str()
                .context("--agent-key has no private part `d`")?,
        )
        .context("bad `d`")?;
    let key =
        Ed25519KeyPair::from_seed_unchecked(&d).map_err(|_| anyhow::anyhow!("bad Ed25519 seed"))?;
    let x = URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
    if let Some(given) = v["x"].as_str() {
        if given != x {
            bail!("--agent-key: `x` does not match `d`");
        }
    }
    let u = Url::parse(signature_agent).context("--signature-agent is not a URL")?;
    if u.scheme() != "https" && u.scheme() != "http" {
        bail!("--signature-agent must be an http(s) URL");
    }
    let keyid = thumbprint(&x);
    let hybrid = if std::env::var("MANUK_BOTAUTH_HYBRID").as_deref() == Ok("1") {
        Some(crate::pqsig::HybridKey::from_ed25519_seed(&d)?)
    } else {
        None
    };
    IDENTITY
        .set(Identity {
            key,
            keyid,
            x,
            agent: signature_agent.to_string(),
            hybrid,
        })
        .map_err(|_| anyhow::anyhow!("Web Bot Auth identity already configured"))
}

fn thumbprint(x: &str) -> String {
    let canon = format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#);
    URL_SAFE_NO_PAD.encode(Sha256::digest(canon.as_bytes()))
}

pub fn active() -> bool {
    IDENTITY.get().is_some()
}

/// The JWKS the operator publishes at `<signature-agent>/.well-known/http-message-signatures-directory`.
pub fn key_directory() -> Option<String> {
    let id = IDENTITY.get()?;
    Some(serde_json::json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "x": id.x}]}).to_string())
}

/// The hybrid public key (`MANUK_BOTAUTH_HYBRID=1` only).
pub fn hybrid_public() -> Option<crate::pqsig::HybridPublic> {
    IDENTITY.get()?.hybrid.as_ref().map(|h| h.public())
}

/// The directory a hybrid agent publishes: the Ed25519 JWK (what today's verifiers read) plus, beside it, the
/// ML-DSA-65 public key as a JOSE `AKP` key whose `x-manuk-cert` is the SLH-DSA root's certificate over
/// `ed25519 pk || ml-dsa-65 pk`. Without the hybrid flag this is exactly [`key_directory`].
pub fn key_directory_certified(root: Option<&crate::pqsig::RootKey>) -> Result<Option<String>> {
    let Some(id) = IDENTITY.get() else {
        return Ok(None);
    };
    let Some(h) = &id.hybrid else {
        return Ok(key_directory());
    };
    let mut ml = serde_json::json!({
        "kty": "AKP", "alg": "ML-DSA-65", "kid": id.keyid,
        "pub": URL_SAFE_NO_PAD.encode(&h.public().ml),
    });
    if let Some(r) = root {
        ml["x-manuk-cert"] = serde_json::json!({
            "alg": "SLH-DSA-SHA2-128s",
            "sig": URL_SAFE_NO_PAD.encode(r.certify(&h.public())?),
        });
    }
    Ok(Some(
        serde_json::json!({"keys": [{"kty": "OKP", "crv": "Ed25519", "x": id.x}, ml]}).to_string(),
    ))
}

/// RFC 9421 `@authority`: lowercase host, port only when not the scheme default.
fn authority(u: &Url) -> String {
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    match u.port() {
        Some(p) => format!("{host}:{p}"),
        None => host,
    }
}

/// The headers to add to a request. Empty when no identity is configured. `body` non-empty adds a
/// `Content-Digest` (sha-256) that the signature covers.
pub fn sign(url: &Url, body: &[u8]) -> Vec<(String, String)> {
    match IDENTITY.get() {
        Some(id) => sign_with(id, &authority(url), body, now_secs()),
        None => Vec::new(),
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sign_with(id: &Identity, authority: &str, body: &[u8], created: u64) -> Vec<(String, String)> {
    let mut nonce = [0u8; 64];
    let _ = SystemRandom::new().fill(&mut nonce);
    sign_with_nonce(id, authority, body, created, &nonce)
}

fn sign_with_nonce(
    id: &Identity,
    authority: &str,
    body: &[u8],
    created: u64,
    nonce: &[u8; 64],
) -> Vec<(String, String)> {
    let agent_member = format!("sig1=\"{}\"", id.agent);
    let mut covered = String::from("\"@authority\" \"signature-agent\";key=\"sig1\"");
    let mut lines = vec![
        format!("\"@authority\": {authority}"),
        format!("\"signature-agent\";key=\"sig1\": \"{}\"", id.agent),
    ];
    let mut out = vec![("Signature-Agent".to_string(), agent_member)];
    if !body.is_empty() {
        let digest = format!("sha-256=:{}:", STANDARD.encode(Sha256::digest(body)));
        covered.push_str(" \"content-digest\"");
        lines.push(format!("\"content-digest\": {digest}"));
        out.push(("Content-Digest".to_string(), digest));
    }
    let alg = if id.hybrid.is_some() {
        "ed25519+ml-dsa-65"
    } else {
        "ed25519"
    };
    let params = format!(
        "({covered});created={created};keyid=\"{}\";alg=\"{alg}\";expires={};nonce=\"{}\";tag=\"web-bot-auth\"",
        id.keyid,
        created + 300,
        STANDARD.encode(nonce)
    );
    lines.push(format!("\"@signature-params\": {params}"));
    let base = lines.join("\n");
    let sig_bytes = match &id.hybrid {
        Some(h) => h.sign(base.as_bytes()).unwrap_or_default(),
        None => id.key.sign(base.as_bytes()).as_ref().to_vec(),
    };
    out.push(("Signature-Input".to_string(), format!("sig1={params}")));
    out.push((
        "Signature".to_string(),
        format!("sig1=:{}:", STANDARD.encode(&sig_bytes)),
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ED25519};

    // RFC 9421 Appendix B.1.4 test key.
    const D: &str = "n4Ni-HpISpVObnQMW0wOhCKROaIKqKtW_2ZYb2p9KcU";
    const X: &str = "JrQLj5P_89iXES9-vFgrIy29clF9CC_oPPsw3c5D0bs";

    fn id() -> Identity {
        let key = Ed25519KeyPair::from_seed_unchecked(&URL_SAFE_NO_PAD.decode(D).unwrap()).unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(key.public_key().as_ref()), X);
        Identity {
            key,
            keyid: thumbprint(X),
            x: X.into(),
            agent: "https://agent.test".into(),
            hybrid: None,
        }
    }

    #[test]
    fn signature_verifies_over_the_base_and_not_over_another_authority() {
        let id = id();
        let h = sign_with(&id, "example.com", b"a=1", 1_700_000_000);
        let get = |n: &str| h.iter().find(|(k, _)| k == n).unwrap().1.clone();
        assert!(get("Content-Digest").starts_with("sha-256=:"));
        let params = get("Signature-Input")
            .strip_prefix("sig1=")
            .unwrap()
            .to_string();
        let base = |auth: &str| {
            format!(
                "\"@authority\": {auth}\n\"signature-agent\";key=\"sig1\": \"https://agent.test\"\n\"content-digest\": {}\n\"@signature-params\": {params}",
                get("Content-Digest")
            )
        };
        let sig = STANDARD
            .decode(
                get("Signature")
                    .strip_prefix("sig1=:")
                    .unwrap()
                    .trim_end_matches(':'),
            )
            .unwrap();
        let pk = UnparsedPublicKey::new(&ED25519, URL_SAFE_NO_PAD.decode(X).unwrap());
        assert!(pk.verify(base("example.com").as_bytes(), &sig).is_ok());
        assert!(pk.verify(base("evil.test").as_bytes(), &sig).is_err());
    }

    fn hdrs(h: &[(String, String)]) -> String {
        h.iter().map(|(k, v)| format!("{k}: {v}\n")).collect()
    }

    /// PQC.4: the flag-off (default) output is pinned byte for byte under a fixed nonce.
    #[test]
    fn default_ed25519_output_is_byte_identical() {
        let h = sign_with_nonce(&id(), "example.com", b"a=1", 1_700_000_000, &[7u8; 64]);
        let d = hex_sha256(hdrs(&h).as_bytes());
        assert!(hdrs(&h).contains("alg=\"ed25519\";"));
        assert_eq!(d, GOLDEN_DEFAULT, "default Web Bot Auth output changed");
    }

    fn hex_sha256(b: &[u8]) -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    }
    const GOLDEN_DEFAULT: &str = "5113ee7ba675a6beb975b788d6851dcd5b60eacf7680da0f290d7672011af506";

    #[test]
    fn hybrid_flag_emits_a_signature_that_needs_both_halves() {
        let mut idn = id();
        idn.hybrid = Some(
            crate::pqsig::HybridKey::from_ed25519_seed(&URL_SAFE_NO_PAD.decode(D).unwrap())
                .unwrap(),
        );
        let h = sign_with_nonce(&idn, "example.com", b"a=1", 1_700_000_000, &[7u8; 64]);
        let get = |n: &str| h.iter().find(|(k, _)| k == n).unwrap().1.clone();
        let params = get("Signature-Input")
            .strip_prefix("sig1=")
            .unwrap()
            .to_string();
        assert!(params.contains("alg=\"ed25519+ml-dsa-65\""));
        let base = format!(
            "\"@authority\": example.com\n\"signature-agent\";key=\"sig1\": \"https://agent.test\"\n\"content-digest\": {}\n\"@signature-params\": {params}",
            get("Content-Digest")
        );
        let sig = STANDARD
            .decode(
                get("Signature")
                    .strip_prefix("sig1=:")
                    .unwrap()
                    .trim_end_matches(':'),
            )
            .unwrap();
        let public = idn.hybrid.as_ref().unwrap().public();
        assert_eq!(public.ed.to_vec(), URL_SAFE_NO_PAD.decode(X).unwrap());
        assert!(public.verify(base.as_bytes(), &sig));
        let mut bad = sig.clone();
        bad[5] ^= 1;
        assert!(!public.verify(base.as_bytes(), &bad));
        let mut bad = sig.clone();
        bad[200] ^= 1;
        assert!(!public.verify(base.as_bytes(), &bad));
    }

    #[test]
    fn authority_keeps_nondefault_port_only() {
        assert_eq!(
            authority(&Url::parse("https://Example.com/x").unwrap()),
            "example.com"
        );
        assert_eq!(
            authority(&Url::parse("https://example.com:443/x").unwrap()),
            "example.com"
        );
        assert_eq!(
            authority(&Url::parse("http://127.0.0.1:8080/x").unwrap()),
            "127.0.0.1:8080"
        );
    }

    #[test]
    fn bodyless_request_has_no_digest() {
        let h = sign_with(&id(), "a.test", b"", 1);
        assert!(h.iter().all(|(k, _)| k != "Content-Digest"));
    }
}
