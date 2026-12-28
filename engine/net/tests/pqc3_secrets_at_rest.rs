//! PQC.3 gate: a canary cookie written through the normal persistence path (`set_document_cookie` +
//! `save_cookies`) is not findable by grep in the profile dir; the right key round-trips; a wrong or missing
//! key fails closed. One process-global jar, so this is one test.
use manuk_net::{cookies::CookieJar, seal};

const CANARY: &str = "CANARY_COOKIE_f00dfeed1234";

fn grep_dir(dir: &std::path::Path, needle: &str) -> usize {
    let mut hits = 0;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            hits += grep_dir(&p, needle);
        } else if std::fs::read(&p)
            .unwrap()
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
        {
            hits += 1;
        }
    }
    hits
}

#[test]
fn canary_cookie_is_sealed_on_disk_and_fails_closed() {
    let dir = std::env::temp_dir().join(format!("pqc3-profile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let key_hex = "11".repeat(32);
    std::env::set_var("MANUK_STATE", &dir);
    std::env::set_var("MANUK_STATE_KEY", &key_hex);

    let t0 = std::time::Instant::now();
    assert!(manuk_net::set_document_cookie(
        "https://example.com/",
        &format!("sid={CANARY}; Max-Age=1209600; Path=/")
    ));
    manuk_net::save_cookies();
    eprintln!(
        "PQC3_STARTUP_MS jar-init+save {:.2}",
        t0.elapsed().as_secs_f64() * 1e3
    );

    let path = manuk_net::cookie_store_path();
    assert!(path.exists(), "sealed cookie store was not written");
    assert_eq!(
        grep_dir(&dir, CANARY),
        0,
        "canary found in plaintext under the profile dir"
    );
    assert_eq!(grep_dir(&dir, "sid="), 0);

    // Right key round-trips.
    let key = seal::state_key().unwrap();
    let jar = CookieJar::load_sealed(&path, &key).unwrap();
    let u = url::Url::parse("https://example.com/").unwrap();
    assert_eq!(jar.cookie_header(&u), Some(format!("sid={CANARY}")));

    // Wrong key fails closed (an error, not an empty jar, not plaintext).
    assert!(CookieJar::load_sealed(&path, &[0x22; 32]).is_err());
    // Missing key: no persistence path exists.
    std::env::remove_var("MANUK_STATE_KEY");
    std::env::set_var("MANUK_STATE_KEY", "nothex");
    assert!(seal::state_key().is_err());
    let before = std::fs::read(&path).unwrap();
    manuk_net::save_cookies();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "a keyless save touched the store"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
