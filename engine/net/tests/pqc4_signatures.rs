//! PQC.4 gate: NIST ACVP known-answer vectors for ML-DSA-65 and SLH-DSA-SHA2-128s, the both-halves rule of the
//! hybrid signature (corrupt either half => reject), the SLH-DSA root certificate, and recorded sizes/costs.
//! `PQC4_KAT=<path>` swaps in another vector file (used to prove the KAT can go red).

use libcrux_ml_dsa::ml_dsa_65 as mldsa;
use manuk_net::pqsig::*;
use serde_json::Value;
use slh_dsa::{Sha2_128s, Signature, SigningKey, VerifyingKey};
use std::time::Instant;

fn kat() -> Value {
    let p = std::env::var("PQC4_KAT").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/pqc4-acvp-kat.json").into()
    });
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}
fn hx(v: &Value, k: &str) -> Vec<u8> {
    let s = v[k].as_str().unwrap();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn acvp_ml_dsa_65_keygen_siggen_sigver() {
    let k = kat();
    for t in k["ml_keygen"].as_array().unwrap() {
        let kp = mldsa::generate_key_pair(hx(t, "seed").try_into().unwrap());
        assert_eq!(
            kp.verification_key.as_ref().to_vec(),
            hx(t, "pk"),
            "ML-DSA-65 keyGen pk"
        );
        assert_eq!(
            kp.signing_key.as_ref().to_vec(),
            hx(t, "sk"),
            "ML-DSA-65 keyGen sk"
        );
    }
    for t in k["ml_siggen"].as_array().unwrap() {
        let sk = mldsa::MLDSA65SigningKey::new(hx(t, "sk").try_into().unwrap());
        let sig = mldsa::sign(&sk, &hx(t, "msg"), &hx(t, "ctx"), [0u8; 32]).unwrap(); // deterministic: rnd = 0^32
        assert_eq!(sig.as_ref().to_vec(), hx(t, "sig"), "ML-DSA-65 sigGen");
    }
    let (mut pass, mut fail) = (0, 0);
    for t in k["ml_sigver"].as_array().unwrap() {
        let got = match (hx(t, "pk").try_into(), hx(t, "sig").try_into()) {
            (Ok(pk), Ok(s)) => mldsa::verify(
                &mldsa::MLDSA65VerificationKey::new(pk),
                &hx(t, "msg"),
                &hx(t, "ctx"),
                &mldsa::MLDSA65Signature::new(s),
            )
            .is_ok(),
            _ => false,
        };
        assert_eq!(got, t["ok"].as_bool().unwrap(), "ML-DSA-65 sigVer");
        if got {
            pass += 1
        } else {
            fail += 1
        }
    }
    assert!(
        pass >= 3 && fail >= 3,
        "KAT set must exercise both outcomes ({pass}/{fail})"
    );
}

#[test]
fn acvp_slh_dsa_sha2_128s_keygen_siggen_sigver() {
    let k = kat();
    for t in k["slh_keygen"].as_array().unwrap() {
        let sk = SigningKey::<Sha2_128s>::slh_keygen_internal(
            &hx(t, "sk_seed"),
            &hx(t, "sk_prf"),
            &hx(t, "pk_seed"),
        );
        assert_eq!(sk.to_vec(), hx(t, "sk"), "SLH-DSA keyGen sk");
        assert_eq!(
            slh_dsa::signature::Keypair::verifying_key(&sk).to_vec(),
            hx(t, "pk"),
            "SLH-DSA keyGen pk"
        );
    }
    for t in k["slh_siggen"].as_array().unwrap() {
        let sk = SigningKey::<Sha2_128s>::try_from(hx(t, "sk").as_slice()).unwrap();
        let sig = sk
            .try_sign_with_context(&hx(t, "msg"), &hx(t, "ctx"), None)
            .unwrap();
        assert_eq!(sig.to_vec(), hx(t, "sig"), "SLH-DSA sigGen (deterministic)");
    }
    let (mut pass, mut fail) = (0, 0);
    for t in k["slh_sigver"].as_array().unwrap() {
        let got = match (
            VerifyingKey::<Sha2_128s>::try_from(hx(t, "pk").as_slice()),
            Signature::<Sha2_128s>::try_from(hx(t, "sig").as_slice()),
        ) {
            (Ok(vk), Ok(s)) => vk
                .try_verify_with_context(&hx(t, "msg"), &hx(t, "ctx"), &s)
                .is_ok(),
            _ => false,
        };
        assert_eq!(got, t["ok"].as_bool().unwrap(), "SLH-DSA sigVer");
        if got {
            pass += 1
        } else {
            fail += 1
        }
    }
    assert!(
        pass >= 2 && fail >= 2,
        "KAT set must exercise both outcomes ({pass}/{fail})"
    );
}

#[test]
fn hybrid_verifies_only_when_both_halves_verify() {
    let key = HybridKey::generate().unwrap();
    let pubk = key.public();
    let msg = b"action receipt: GET https://example.test/ -> 200";
    let sig = key.sign(msg).unwrap();
    assert_eq!(sig.len(), HYBRID_SIG);
    assert!(
        pubk.verify(msg, &sig),
        "intact hybrid signature must verify"
    );
    assert!(!pubk.verify(b"another message", &sig));

    let mut bad_ed = sig.clone();
    bad_ed[3] ^= 1; // corrupt the Ed25519 half only
    assert!(
        !pubk.verify(msg, &bad_ed),
        "ML-DSA half intact but Ed25519 corrupt must FAIL"
    );
    let mut bad_ml = sig.clone();
    bad_ml[ED_SIG + 100] ^= 1; // corrupt the ML-DSA half only
    assert!(
        !pubk.verify(msg, &bad_ml),
        "Ed25519 half intact but ML-DSA corrupt must FAIL"
    );
    assert!(
        !pubk.verify(msg, &sig[..ED_SIG]),
        "Ed25519-only (stripped ML-DSA half) must FAIL"
    );
    assert!(
        !pubk.verify(msg, &sig[..sig.len() - 1]),
        "truncated must FAIL"
    );

    // A different key's ML-DSA half with our Ed25519 half (splice) must fail.
    let other = HybridKey::generate().unwrap().sign(msg).unwrap();
    let mut spliced = sig[..ED_SIG].to_vec();
    spliced.extend_from_slice(&other[ED_SIG..]);
    assert!(!pubk.verify(msg, &spliced));
    // The ML-DSA public key must be the right length; a wrong-length key never verifies.
    let mut short = pubk.clone();
    short.ml.pop();
    assert!(!short.verify(msg, &sig));
}

#[test]
fn hybrid_halves_are_domain_separated_from_bare_signatures() {
    // The Ed25519 half signs LABEL||msg, so it is not a valid plain Ed25519 signature over msg.
    let key = HybridKey::generate().unwrap();
    let msg = b"m";
    let sig = key.sign(msg).unwrap();
    let pk = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key.public().ed);
    assert!(pk.verify(msg, &sig[..ED_SIG]).is_err());
}

#[test]
fn derived_key_is_deterministic_from_the_ed25519_seed() {
    let a = HybridKey::from_ed25519_seed(&[9u8; 32]).unwrap().public();
    let b = HybridKey::from_ed25519_seed(&[9u8; 32]).unwrap().public();
    let c = HybridKey::from_ed25519_seed(&[10u8; 32]).unwrap().public();
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn root_certificate_binds_the_hybrid_public_key() {
    let root = RootKey::generate();
    let agent = HybridKey::generate().unwrap().public();
    let cert = root.certify(&agent).unwrap();
    assert_eq!(cert.len(), ROOT_SIG);
    assert!(verify_cert(&root.public(), &agent, &cert).unwrap());
    let other = HybridKey::generate().unwrap().public();
    assert!(
        !verify_cert(&root.public(), &other, &cert).unwrap(),
        "cert must not cover another key"
    );
    let mut bad = cert.clone();
    bad[10] ^= 1;
    assert!(!verify_cert(&root.public(), &agent, &bad).unwrap());
    let other_root = RootKey::generate();
    assert!(!verify_cert(&other_root.public(), &agent, &cert).unwrap());
}

/// Records sizes and per-op cost (release numbers go in the journal; run with --release --nocapture).
#[test]
fn record_sizes_and_costs() {
    let t = |f: &mut dyn FnMut(), n: u32| {
        let s = Instant::now();
        for _ in 0..n {
            f();
        }
        s.elapsed().as_secs_f64() * 1e3 / n as f64
    };
    let key = HybridKey::generate().unwrap();
    let p = key.public();
    let msg = [7u8; 256];
    let sig = key.sign(&msg).unwrap();
    let ed = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[1u8; 32]).unwrap();
    let ed_sign = t(
        &mut || {
            let _ = ed.sign(&msg);
        },
        200,
    );
    let h_sign = t(&mut || drop(key.sign(&msg).unwrap()), 50);
    let h_ver = t(&mut || assert!(p.verify(&msg, &sig)), 50);
    let root = RootKey::generate();
    let r_sign = t(&mut || drop(root.certify(&p).unwrap()), 1);
    let cert = root.certify(&p).unwrap();
    let r_ver = t(
        &mut || assert!(verify_cert(&root.public(), &p, &cert).unwrap()),
        5,
    );
    println!(
        "PQC4_COST ed25519_sign_ms={ed_sign:.4} hybrid_sign_ms={h_sign:.3} hybrid_verify_ms={h_ver:.3} slh_sign_ms={r_sign:.1} slh_verify_ms={r_ver:.2} \
         sizes: ed_sig=64 hybrid_sig={} hybrid_pk={} slh_sig={} slh_pk={}",
        sig.len(),
        p.to_bytes().len(),
        cert.len(),
        root.public().len()
    );
    assert_eq!(sig.len(), 3373);
}
