//! PQC.3.a gate: a canary token written via localStorage, IndexedDB and CacheStorage is not greppable in the
//! profile dir after flush; the right key round-trips; a wrong/missing key fails closed. One process-global
//! state, so one test.
use manuk_net::{cachestorage, idb, seal, webstorage};

const CANARY: &str = "CANARY_WEBSTORE_c0ffee5eed99";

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
fn canary_in_web_storage_is_sealed_on_disk_and_fails_closed() {
    let dir = std::env::temp_dir().join(format!("pqc3a-profile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("MANUK_STATE", &dir);
    std::env::set_var("MANUK_STATE_KEY", "11".repeat(32));
    let o = "https://example.com";

    let t0 = std::time::Instant::now();
    assert!(webstorage::set(webstorage::Area::Local, o, "tok", CANARY));
    idb::commit_upgrade(
        o,
        "db",
        1,
        vec![("s".into(), String::new(), false, Default::default())],
    );
    idb::put(o, "db", "s", "k", "\"k\"", &format!("\"{CANARY}\""), false);
    cachestorage::open(o, "c");
    cachestorage::put(
        o,
        "c",
        cachestorage::Entry {
            url: "https://example.com/a".into(),
            method: "GET".into(),
            status: 200,
            status_text: "OK".into(),
            headers: vec![],
            vary: vec![],
            body: CANARY.into(),
            body_b64: false,
        },
    );
    webstorage::save();
    idb::save();
    cachestorage::save();
    eprintln!(
        "PQC3A_STARTUP_MS set+3saves {:.2}",
        t0.elapsed().as_secs_f64() * 1e3
    );

    for f in ["localstorage.json", "indexeddb.json", "cachestorage.json"] {
        let p = manuk_net::cookie_store_path().with_file_name(f);
        if p.exists() {
            assert!(
                seal::is_sealed(&std::fs::read(&p).unwrap()),
                "{f} not sealed"
            );
        }
    }
    assert!(
        idb::store_path().exists()
            && cachestorage::store_path().exists()
            && webstorage::store_path().exists()
    );
    assert_eq!(
        grep_dir(&dir, CANARY),
        0,
        "canary found in plaintext under the profile dir"
    );

    // Right key round-trips.
    for p in [
        webstorage::store_path(),
        idb::store_path(),
        cachestorage::store_path(),
    ] {
        match seal::read_state(&p) {
            seal::StateRead::Data { text, legacy } => {
                assert!(!legacy);
                assert!(text.contains(CANARY));
            }
            _ => panic!("right key must open {p:?}"),
        }
    }
    // Wrong key: Locked, and write_state refuses to overwrite.
    let wp = webstorage::store_path();
    let before = std::fs::read(&wp).unwrap();
    std::env::set_var("MANUK_STATE_KEY", "22".repeat(32));
    assert!(matches!(seal::read_state(&wp), seal::StateRead::Locked(_)));
    assert!(seal::write_state(&wp, "{}").is_err());
    // Missing/invalid key: nothing is written.
    std::env::set_var("MANUK_STATE_KEY", "nothex");
    let other = dir.join("fresh.json");
    assert!(seal::write_state(&other, CANARY).is_err());
    assert!(!other.exists());
    assert_eq!(std::fs::read(&wp).unwrap(), before);
}
