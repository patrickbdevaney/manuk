//! PQC.2: one TLS handshake with manuk's real provider, printing what was negotiated.
//!   crypto_probe [--ring-only] host[:port]     -> `host<TAB>group<TAB>suite<TAB>sigscheme`
//!   crypto_probe [--ring-only] --local-classical -> same, against an in-process server with NO hybrid group
//! `--ring-only` swaps in the pre-PQC.1 provider (the red mutant for scripts/crypto-inventory.sh).
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme};
use std::io::Write;
use std::sync::{Arc, Mutex};

/// Delegates to `inner` (None = accept any, local server only) and records the signature scheme.
#[derive(Debug)]
struct Recording {
    inner: Option<Arc<dyn ServerCertVerifier>>,
    scheme: Mutex<Option<SignatureScheme>>,
}
impl ServerCertVerifier for Recording {
    fn verify_server_cert(
        &self,
        e: &CertificateDer<'_>,
        i: &[CertificateDer<'_>],
        n: &ServerName<'_>,
        o: &[u8],
        t: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        match &self.inner {
            Some(v) => v.verify_server_cert(e, i, n, o, t),
            None => Ok(ServerCertVerified::assertion()),
        }
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        *self.scheme.lock().unwrap() = Some(d.scheme);
        match &self.inner {
            Some(v) => v.verify_tls12_signature(m, c, d),
            None => Ok(HandshakeSignatureValid::assertion()),
        }
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        *self.scheme.lock().unwrap() = Some(d.scheme);
        match &self.inner {
            Some(v) => v.verify_tls13_signature(m, c, d),
            None => Ok(HandshakeSignatureValid::assertion()),
        }
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn local_cert() -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
    let d = std::env::temp_dir().join(format!("manuk-probe-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |a: &[&str]| {
        let ok = std::process::Command::new("openssl")
            .current_dir(&d)
            .args(a)
            .output()
            .expect("openssl")
            .status
            .success();
        assert!(ok, "openssl {a:?} failed");
    };
    run(&[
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
    ]);
    run(&["x509", "-in", "c.pem", "-outform", "DER", "-out", "c.der"]);
    run(&[
        "pkcs8", "-topk8", "-nocrypt", "-in", "k.pem", "-outform", "DER", "-out", "k.der",
    ]);
    let c = CertificateDer::from(std::fs::read(d.join("c.der")).unwrap());
    let k = PrivateKeyDer::try_from(std::fs::read(d.join("k.der")).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    (c, k)
}

fn main() {
    let mut ring_only = false;
    let mut local = false;
    let mut target = None;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--ring-only" => ring_only = true,
            "--local-classical" => local = true,
            _ => target = Some(a),
        }
    }
    let provider = Arc::new(manuk_net::pq::provider_with(!ring_only));

    let (addr, name, inner): (String, String, Option<Arc<dyn ServerCertVerifier>>) = if local {
        let (c, k) = local_cert();
        // A classical-only server: plain ring provider, no hybrid group.
        let scfg = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![c], k)
        .unwrap();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let scfg = Arc::new(scfg);
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = l.accept() {
                let mut sc = rustls::ServerConnection::new(scfg).unwrap();
                let _ = sc.complete_io(&mut s);
                let _ = sc.writer().write_all(b"x");
                let _ = sc.complete_io(&mut s);
            }
        });
        (format!("127.0.0.1:{port}"), "localhost".into(), None)
    } else {
        let t = target.expect("usage: crypto_probe [--ring-only] host[:port] | --local-classical");
        let host = t.split(':').next().unwrap().to_string();
        let addr = if t.contains(':') {
            t
        } else {
            format!("{t}:443")
        };
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let v = rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            provider.clone(),
        )
        .build()
        .unwrap();
        (addr, host, Some(v as Arc<dyn ServerCertVerifier>))
    };

    let rec = Arc::new(Recording {
        inner,
        scheme: Mutex::new(None),
    });
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(rec.clone())
        .with_no_client_auth();
    let mut conn =
        ClientConnection::new(Arc::new(cfg), ServerName::try_from(name.clone()).unwrap()).unwrap();
    let mut tcp = std::net::TcpStream::connect(&addr).unwrap_or_else(|e| {
        eprintln!("connect {addr}: {e}");
        std::process::exit(3)
    });
    tcp.set_read_timeout(Some(std::time::Duration::from_secs(15)))
        .ok();
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut tcp) {
            eprintln!("handshake {addr}: {e}");
            std::process::exit(4);
        }
    }
    let group = conn
        .negotiated_key_exchange_group()
        .map(|g| format!("{:?}", g.name()))
        .unwrap_or("?".into());
    let suite = conn
        .negotiated_cipher_suite()
        .map(|s| format!("{:?}", s.suite()))
        .unwrap_or("?".into());
    let sig = rec
        .scheme
        .lock()
        .unwrap()
        .map(|s| format!("{s:?}"))
        .unwrap_or("?".into());
    println!("{name}\t{group}\t{suite}\t{sig}");
}
