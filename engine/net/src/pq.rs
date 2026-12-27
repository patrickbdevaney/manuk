//! PQC.1: hybrid post-quantum key exchange for every manuk TLS client.
//!
//! `ring` has no ML-KEM, so the rustls `ring` provider offers classical groups only and every connection is
//! harvest-now-decrypt-later exposed. This module keeps `ring` for everything else and prepends the
//! `X25519MLKEM768` group (draft-ietf-tls-ecdhe-mlkem / RFC 10024: ML-KEM part FIRST in shares and secret),
//! built from the formally verified, pure-Rust `libcrux-ml-kem` plus `ring`'s X25519. Never PQ-only: the
//! X25519 half stays, so a lattice break alone cannot expose traffic. Group order matches Chrome:
//! X25519MLKEM768, x25519, secp256r1, secp384r1.
//!
//! `install_default()` is the ONE call site (lib.rs, proxy.rs, aia tests all use it).
use libcrux_ml_kem::mlkem768;
use ring::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::crypto::{
    ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SharedSecret, SupportedKxGroup,
};
use rustls::{Error, NamedGroup, PeerMisbehaved};

const EK_LEN: usize = 1184;
const DK_LEN: usize = 2400;
const CT_LEN: usize = 1088;
const X_LEN: usize = 32;

fn bad_share() -> Error {
    Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare)
}

fn rand<const N: usize>() -> Result<[u8; N], Error> {
    let mut b = [0u8; N];
    SystemRandom::new()
        .fill(&mut b)
        .map_err(|_| Error::FailedToGetRandomBytes)?;
    Ok(b)
}

fn x25519_start() -> Result<(EphemeralPrivateKey, [u8; X_LEN]), Error> {
    let sk = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new())
        .map_err(|_| Error::FailedToGetRandomBytes)?;
    let pk = sk
        .compute_public_key()
        .map_err(|_| Error::FailedToGetRandomBytes)?;
    let mut out = [0u8; X_LEN];
    out.copy_from_slice(pk.as_ref());
    Ok((sk, out))
}

fn x25519_agree(sk: EphemeralPrivateKey, peer: &[u8]) -> Result<Vec<u8>, Error> {
    if peer.len() != X_LEN {
        return Err(bad_share());
    }
    agree_ephemeral(sk, &UnparsedPublicKey::new(&X25519, peer), |s| s.to_vec())
        .map_err(|_| bad_share())
}

/// ML-KEM-768 encapsulation to `ek` (FIPS 203 7.2 key check first): returns (ciphertext, shared secret).
pub fn mlkem768_encaps(ek: &[u8]) -> Result<(Vec<u8>, [u8; 32]), Error> {
    let ek: [u8; EK_LEN] = ek.try_into().map_err(|_| bad_share())?;
    let ek = mlkem768::MlKem768PublicKey::from(ek);
    if !mlkem768::validate_public_key(&ek) {
        return Err(bad_share());
    }
    let (ct, ss) = mlkem768::encapsulate(&ek, rand::<32>()?);
    Ok((ct.as_ref().to_vec(), ss))
}

#[derive(Debug)]
struct HybridGroup;

struct ActiveHybrid {
    dk: Vec<u8>,
    x_sk: EphemeralPrivateKey,
    share: Vec<u8>,
}

/// The hybrid group. Client share = ek(1184) || X25519(32); server share = ct(1088) || X25519(32);
/// secret = ML-KEM ss(32) || X25519 ss(32).
pub static X25519MLKEM768: &dyn SupportedKxGroup = &HybridGroup;

impl SupportedKxGroup for HybridGroup {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let kp = mlkem768::generate_key_pair(rand::<64>()?);
        let (x_sk, x_pk) = x25519_start()?;
        let mut share = kp.public_key().as_ref().to_vec();
        share.extend_from_slice(&x_pk);
        Ok(Box::new(ActiveHybrid {
            dk: kp.private_key().as_ref().to_vec(),
            x_sk,
            share,
        }))
    }

    /// Server half (used by the loopback test server).
    fn start_and_complete(&self, peer: &[u8]) -> Result<CompletedKeyExchange, Error> {
        if peer.len() != EK_LEN + X_LEN {
            return Err(bad_share());
        }
        let (ek, x_peer) = peer.split_at(EK_LEN);
        let (mut pub_key, k) = mlkem768_encaps(ek)?;
        let (x_sk, x_pk) = x25519_start()?;
        let x_ss = x25519_agree(x_sk, x_peer)?;
        pub_key.extend_from_slice(&x_pk);
        let mut secret = k.to_vec();
        secret.extend_from_slice(&x_ss);
        Ok(CompletedKeyExchange {
            group: NamedGroup::X25519MLKEM768,
            pub_key,
            secret: SharedSecret::from(secret),
        })
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}

impl ActiveKeyExchange for ActiveHybrid {
    fn complete(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        if peer.len() != CT_LEN + X_LEN {
            return Err(bad_share());
        }
        let (ct, x_peer) = peer.split_at(CT_LEN);
        let dk: [u8; DK_LEN] = self
            .dk
            .as_slice()
            .try_into()
            .map_err(|_| Error::General("mlkem: dk length".into()))?;
        let ct: [u8; CT_LEN] = ct.try_into().map_err(|_| bad_share())?;
        let k = mlkem768::decapsulate(
            &mlkem768::MlKem768PrivateKey::from(dk),
            &mlkem768::MlKem768Ciphertext::from(ct),
        );
        let x_ss = x25519_agree(self.x_sk, x_peer)?;
        let mut secret = k.to_vec();
        secret.extend_from_slice(&x_ss);
        Ok(SharedSecret::from(secret))
    }
    /// Chrome sends the hybrid share AND a plain x25519 share (the same X25519 key as the hybrid's
    /// second half), so a classical-only server answers in one round trip instead of a HelloRetryRequest.
    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        Some((NamedGroup::X25519, &self.share[EK_LEN..]))
    }
    fn complete_hybrid_component(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        Ok(SharedSecret::from(x25519_agree(self.x_sk, peer)?))
    }
    fn pub_key(&self) -> &[u8] {
        &self.share
    }
    fn group(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}

/// ring's provider with the hybrid group in front. `hybrid = false` is the red-mutant / classical-only form.
pub fn provider_with(hybrid: bool) -> CryptoProvider {
    let mut p = rustls::crypto::ring::default_provider();
    if hybrid {
        let mut groups: Vec<&'static dyn SupportedKxGroup> = vec![X25519MLKEM768];
        groups.extend(p.kx_groups.iter().copied());
        p.kx_groups = groups;
    }
    p
}

pub fn provider() -> CryptoProvider {
    provider_with(true)
}

/// The single install site (idempotent).
pub fn install_default() {
    let _ = provider().install_default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_is_chrome_like() {
        let names: Vec<NamedGroup> = provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(names[0], NamedGroup::X25519MLKEM768);
        assert_eq!(names[1], NamedGroup::X25519);
        assert_eq!(names[2], NamedGroup::secp256r1);
    }

    #[test]
    fn hybrid_round_trip_and_bad_share() {
        let c = X25519MLKEM768.start().unwrap();
        let done = X25519MLKEM768.start_and_complete(c.pub_key()).unwrap();
        assert_eq!(c.pub_key().len(), EK_LEN + X_LEN);
        assert_eq!(done.pub_key.len(), CT_LEN + X_LEN);
        let cs = c.complete(&done.pub_key).unwrap();
        assert_eq!(cs.secret_bytes(), done.secret.secret_bytes());
        assert_eq!(cs.secret_bytes().len(), 64);
        assert!(X25519MLKEM768.start_and_complete(&[0u8; 100]).is_err());
    }

    // ---- loopback handshake gate: negotiated kx group against servers with/without the hybrid ----
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, SignatureScheme};
    use std::sync::Arc;

    #[derive(Debug)]
    struct AcceptAny;
    impl ServerCertVerifier for AcceptAny {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            rustls::crypto::ring::default_provider()
                .signature_verification_algorithms
                .supported_schemes()
        }
    }

    fn cert() -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
        let d = std::env::temp_dir().join(
            format!(
                "manuk-pq-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            )
            .replace(['(', ')'], ""),
        );
        std::fs::create_dir_all(&d).unwrap();
        let ok = std::process::Command::new("openssl")
            .current_dir(&d)
            .args([
                "req",
                "-x509",
                "-newkey",
                "ec",
                "-pkeyopt",
                "ec_paramgen_curve:prime256v1",
                "-nodes",
                "-keyout",
                "k.pem",
                "-out",
                "c.pem",
                "-days",
                "2",
                "-subj",
                "/CN=localhost",
                "-addext",
                "subjectAltName=DNS:localhost",
            ])
            .output()
            .unwrap()
            .status
            .success()
            && std::process::Command::new("openssl")
                .current_dir(&d)
                .args(["x509", "-in", "c.pem", "-outform", "DER", "-out", "c.der"])
                .output()
                .unwrap()
                .status
                .success()
            && std::process::Command::new("openssl")
                .current_dir(&d)
                .args([
                    "pkcs8", "-topk8", "-nocrypt", "-in", "k.pem", "-outform", "DER", "-out",
                    "k.der",
                ])
                .output()
                .unwrap()
                .status
                .success();
        assert!(ok, "openssl failed");
        let c = CertificateDer::from(std::fs::read(d.join("c.der")).unwrap());
        let k = PrivateKeyDer::try_from(std::fs::read(d.join("k.der")).unwrap()).unwrap();
        let _ = std::fs::remove_dir_all(&d);
        (c, k)
    }

    /// Returns (client-negotiated group, server-negotiated group, bytes the client sent first).
    fn handshake(client_hybrid: bool, server_hybrid: bool) -> NamedGroup {
        let (c, k) = cert();
        let sp = Arc::new(provider_with(server_hybrid));
        let scfg = Arc::new(
            rustls::ServerConfig::builder_with_provider(sp)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![c], k)
                .unwrap(),
        );
        let cp = Arc::new(provider_with(client_hybrid));
        let ccfg = Arc::new(
            rustls::ClientConfig::builder_with_provider(cp)
                .with_safe_default_protocol_versions()
                .unwrap()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptAny))
                .with_no_client_auth(),
        );
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut conn = rustls::ServerConnection::new(scfg).unwrap();
            conn.complete_io(&mut s).unwrap();
            conn.negotiated_key_exchange_group().unwrap().name()
        });
        let mut cs = std::net::TcpStream::connect(addr).unwrap();
        let mut cc =
            rustls::ClientConnection::new(ccfg, ServerName::try_from("localhost").unwrap())
                .unwrap();
        cc.complete_io(&mut cs).unwrap();
        let g = cc.negotiated_key_exchange_group().unwrap().name();
        assert_eq!(t.join().unwrap(), g);
        // Hybrid-first client + classical server must NOT cost a HelloRetryRequest round trip.
        let hrr = cc.handshake_kind() == Some(rustls::HandshakeKind::FullWithHelloRetryRequest);
        assert!(
            !hrr || !client_hybrid,
            "HelloRetryRequest used: x25519 share missing"
        );
        g
    }

    #[test]
    fn hybrid_negotiated_with_hybrid_server() {
        assert_eq!(handshake(true, true), NamedGroup::X25519MLKEM768);
    }

    #[test]
    fn classical_only_server_connects_without_hello_retry_request() {
        // The client also sends an x25519 share, so a classical-only server answers in one round trip (handshake() asserts no HRR).
        assert_eq!(handshake(true, false), NamedGroup::X25519);
    }

    /// RED MUTANT: a client provider without the hybrid group never reaches X25519MLKEM768 (the kex gate fails).
    #[test]
    fn mutant_classical_client_does_not_get_hybrid() {
        assert_ne!(handshake(false, true), NamedGroup::X25519MLKEM768);
    }
}
