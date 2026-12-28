//! PQC.4: post-quantum signatures for agent identity and action receipts.
//!
//! * **Hybrid** (`HybridKey`): Ed25519 + ML-DSA-65 (FIPS 204). A signature is `ed25519(64) || ml-dsa-65(3309)`,
//!   and [`HybridPublic::verify`] accepts only when BOTH halves verify, so it is as strong as the stronger half.
//!   Both halves sign `LABEL || message` (and ML-DSA also takes `LABEL` as its FIPS 204 context), so a half cannot
//!   be lifted out and replayed as a plain Ed25519 / ML-DSA signature over the bare message.
//! * **Root** (`RootKey`): SLH-DSA-SHA2-128s (FIPS 205), hash-based, for the rarely-used long-lived root that
//!   certifies hybrid public keys ([`RootKey::certify`]). Slow to sign (measured in the PQC.4 journal line), tiny key.
//!
//! Primitives are libcrux-ml-dsa (formally verified family, as PQC.1's ML-KEM) and RustCrypto slh-dsa; Ed25519 is ring.

use anyhow::{bail, Result};
use libcrux_ml_dsa::ml_dsa_65 as mldsa;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};
use slh_dsa::signature::Keypair;
use slh_dsa::Sha2_128s;

/// Domain-separation label for every hybrid signature (also the ML-DSA context string).
pub const LABEL: &[u8] = b"manuk-hybrid-sig-v1";
pub const ED_SIG: usize = 64;
pub const MLDSA_SIG: usize = 3309;
pub const MLDSA_PK: usize = 1952;
pub const HYBRID_SIG: usize = ED_SIG + MLDSA_SIG;
const ROOT_CTX: &[u8] = b"manuk-root-cert-v1";

fn rand<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).expect("system RNG");
    b
}

fn labelled(msg: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(LABEL.len() + msg.len());
    v.extend_from_slice(LABEL);
    v.extend_from_slice(msg);
    v
}

/// Hybrid signing identity: an Ed25519 seed and an ML-DSA-65 key derived from it.
pub struct HybridKey {
    ed: Ed25519KeyPair,
    ml: mldsa::MLDSA65KeyPair,
}

impl HybridKey {
    /// The ML-DSA-65 half is derived deterministically from the Ed25519 seed (SHA-256 of a label and the seed), so a
    /// deployment keeps ONE secret and the existing `--agent-key` JWK is enough to enable the hybrid form.
    pub fn from_ed25519_seed(seed: &[u8]) -> Result<Self> {
        let ed = Ed25519KeyPair::from_seed_unchecked(seed)
            .map_err(|_| anyhow::anyhow!("bad Ed25519 seed"))?;
        let mut h = Sha256::new();
        h.update(b"manuk-mldsa65-from-ed25519-seed-v1");
        h.update(seed);
        let ml = mldsa::generate_key_pair(h.finalize().into());
        Ok(Self { ed, ml })
    }

    pub fn generate() -> Result<Self> {
        Self::from_ed25519_seed(&rand::<32>())
    }

    pub fn public(&self) -> HybridPublic {
        HybridPublic {
            ed: self.ed.public_key().as_ref().try_into().expect("32 bytes"),
            ml: self.ml.verification_key.as_ref().to_vec(),
        }
    }

    /// `ed25519(64) || ml-dsa-65(3309)`, fresh ML-DSA randomness per signature (hedged).
    pub fn sign(&self, msg: &[u8]) -> Result<Vec<u8>> {
        let m = labelled(msg);
        let mut out = self.ed.sign(&m).as_ref().to_vec();
        let ml = mldsa::sign(&self.ml.signing_key, &m, LABEL, rand())
            .map_err(|e| anyhow::anyhow!("ML-DSA sign: {e:?}"))?;
        out.extend_from_slice(ml.as_ref());
        Ok(out)
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HybridPublic {
    pub ed: [u8; 32],
    pub ml: Vec<u8>,
}

impl HybridPublic {
    /// True only if BOTH the Ed25519 half and the ML-DSA-65 half verify over `msg`.
    pub fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
        if sig.len() != HYBRID_SIG {
            return false;
        }
        let m = labelled(msg);
        let ed_ok = UnparsedPublicKey::new(&ED25519, &self.ed)
            .verify(&m, &sig[..ED_SIG])
            .is_ok();
        let ml_ok = match (
            <[u8; MLDSA_PK]>::try_from(self.ml.as_slice()),
            <[u8; MLDSA_SIG]>::try_from(&sig[ED_SIG..]),
        ) {
            (Ok(pk), Ok(s)) => mldsa::verify(
                &mldsa::MLDSA65VerificationKey::new(pk),
                &m,
                LABEL,
                &mldsa::MLDSA65Signature::new(s),
            )
            .is_ok(),
            _ => false,
        };
        // Evaluate both unconditionally (no early-out timing difference between the halves), then AND.
        ed_ok & ml_ok
    }

    /// Canonical bytes a root certifies: `ed25519 pk || ml-dsa-65 pk`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = self.ed.to_vec();
        v.extend_from_slice(&self.ml);
        v
    }
}

/// Long-lived root: SLH-DSA-SHA2-128s.
pub struct RootKey(slh_dsa::SigningKey<Sha2_128s>);

pub const ROOT_SIG: usize = 7856;

impl RootKey {
    pub fn generate() -> Self {
        let (a, b, c) = (rand::<16>(), rand::<16>(), rand::<16>());
        Self(slh_dsa::SigningKey::<Sha2_128s>::slh_keygen_internal(
            &a, &b, &c,
        ))
    }

    pub fn public(&self) -> Vec<u8> {
        self.0.verifying_key().to_vec()
    }

    /// Secret key bytes (64 for SHA2-128s), for the root file the CLI writes.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.to_vec()
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        slh_dsa::SigningKey::<Sha2_128s>::try_from(b)
            .map(Self)
            .map_err(|_| anyhow::anyhow!("malformed SLH-DSA root secret key"))
    }

    /// Certificate = SLH-DSA signature over the hybrid public key bytes (hedged signing).
    pub fn certify(&self, p: &HybridPublic) -> Result<Vec<u8>> {
        let sig = self
            .0
            .try_sign_with_context(&p.to_bytes(), ROOT_CTX, Some(&rand::<16>()))
            .map_err(|e| anyhow::anyhow!("SLH-DSA sign: {e}"))?;
        Ok(sig.to_vec())
    }
}

/// Verify a root certificate over a hybrid public key.
pub fn verify_cert(root_pk: &[u8], p: &HybridPublic, cert: &[u8]) -> Result<bool> {
    let Ok(vk) = slh_dsa::VerifyingKey::<Sha2_128s>::try_from(root_pk) else {
        bail!("malformed SLH-DSA root public key");
    };
    let Ok(sig) = slh_dsa::Signature::<Sha2_128s>::try_from(cert) else {
        return Ok(false);
    };
    Ok(vk
        .try_verify_with_context(&p.to_bytes(), ROOT_CTX, &sig)
        .is_ok())
}
