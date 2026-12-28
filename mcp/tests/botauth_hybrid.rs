//! PQC.4.a gate: `manuk-mcp --botauth-mint-root` mints an SLH-DSA root; with MANUK_BOTAUTH_HYBRID=1,
//! `--print-key-directory --botauth-root` serves the ML-DSA-65 key beside the Ed25519 JWK with the root's
//! certificate. A verifier that has only the pinned root public key and the directory document checks the
//! request signature (both halves) and the cert. Mutants: a cert for another key, a flipped ML-DSA half.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as B};
use base64::Engine;
use manuk_net::pqsig::{verify_cert, HybridPublic};
use serde_json::Value;
use std::process::Command;

const D: &str = "n4Ni-HpISpVObnQMW0wOhCKROaIKqKtW_2ZYb2p9KcU";
const D2: &str = "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A";

fn mcp(args: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"))
        .args(args)
        .env("MANUK_BOTAUTH_HYBRID", "1")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

fn jwk(d: &str) -> String {
    format!(r#"{{"kty":"OKP","crv":"Ed25519","d":"{d}"}}"#)
}

fn directory(d: &str, root: &str) -> Value {
    serde_json::from_str(&mcp(&[
        "--agent-key",
        &jwk(d),
        "--signature-agent",
        "https://agent.test",
        "--print-key-directory",
        "--botauth-root",
        root,
    ]))
    .unwrap()
}

/// What a verifier does with only the directory and the pinned root public key.
fn dir_public(dir: &Value) -> (HybridPublic, Vec<u8>) {
    let keys = dir["keys"].as_array().unwrap();
    let ed = B.decode(keys[0]["x"].as_str().unwrap()).unwrap();
    assert_eq!(keys[1]["kty"], "AKP");
    assert_eq!(keys[1]["alg"], "ML-DSA-65");
    let ml = B.decode(keys[1]["pub"].as_str().unwrap()).unwrap();
    let cert = B
        .decode(keys[1]["x-manuk-cert"]["sig"].as_str().unwrap())
        .unwrap();
    (
        HybridPublic {
            ed: ed.try_into().unwrap(),
            ml,
        },
        cert,
    )
}

#[test]
fn directory_cert_and_request_signature_verify_end_to_end() {
    let tmp = std::env::temp_dir().join(format!("pqc4a-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let (r1, r2) = (tmp.join("root1"), tmp.join("root2"));
    let root_pk = B
        .decode(mcp(&["--botauth-mint-root", r1.to_str().unwrap()]))
        .unwrap();
    mcp(&["--botauth-mint-root", r2.to_str().unwrap()]);
    // minting refuses to overwrite an existing root
    assert!(!Command::new(env!("CARGO_BIN_EXE_manuk-mcp"))
        .args(["--botauth-mint-root", r1.to_str().unwrap()])
        .output()
        .unwrap()
        .status
        .success());

    let dir = directory(D, r1.to_str().unwrap());
    let (public, cert) = dir_public(&dir);
    assert!(
        verify_cert(&root_pk, &public, &cert).unwrap(),
        "cert verifies"
    );

    // A real request signature from the same identity, verified with the DIRECTORY's public key.
    std::env::set_var("MANUK_BOTAUTH_HYBRID", "1");
    manuk_net::botauth::configure(&jwk(D), "https://agent.test").unwrap();
    let url = url::Url::parse("https://example.com/x").unwrap();
    let h = manuk_net::botauth::sign(&url, b"a=1");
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
    assert!(
        public.verify(base.as_bytes(), &sig),
        "request signature verifies"
    );

    // Mutant 1: the cert minted for ANOTHER agent key (same root) does not certify this one.
    let (_, other_cert) = dir_public(&directory(D2, r1.to_str().unwrap()));
    assert!(
        !verify_cert(&root_pk, &public, &other_cert).unwrap(),
        "swapped cert must fail"
    );
    // ...and a cert from a different root fails against the pinned root.
    let (_, foreign) = dir_public(&directory(D, r2.to_str().unwrap()));
    assert!(
        !verify_cert(&root_pk, &public, &foreign).unwrap(),
        "foreign-root cert must fail"
    );
    // Mutant 2: one flipped bit in the served ML-DSA half breaks both the cert and the signature.
    let mut bad = public.clone();
    bad.ml[100] ^= 1;
    assert!(
        !verify_cert(&root_pk, &bad, &cert).unwrap(),
        "flipped ML-DSA key vs cert"
    );
    assert!(
        !bad.verify(base.as_bytes(), &sig),
        "flipped ML-DSA key vs signature"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn flag_off_directory_is_the_plain_ed25519_jwks() {
    let o = Command::new(env!("CARGO_BIN_EXE_manuk-mcp"))
        .args([
            "--agent-key",
            &jwk(D),
            "--signature-agent",
            "https://agent.test",
            "--print-key-directory",
        ])
        .env_remove("MANUK_BOTAUTH_HYBRID")
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["keys"].as_array().unwrap().len(), 1);
}
