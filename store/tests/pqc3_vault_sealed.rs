//! PQC.3: a canary credential saved through the vault's normal path is not in plaintext on disk; wrong key fails closed.
use manuk_store::{Credential, PasswordStore};

#[test]
fn canary_credential_is_not_plaintext_on_disk() {
    let dir = std::env::temp_dir().join(format!("pqc3-vault-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vault.bin");
    let mut s = PasswordStore::with_key([5u8; 32]);
    s.add(Credential {
        signon_realm: "https://bank.test".into(),
        username: "CANARY_USER_9a8b".into(),
        password: "CANARY_PASS_7c6d".into(),
    });
    s.save_to(&path).unwrap();
    let raw = std::fs::read(&path).unwrap();
    for n in ["CANARY_USER_9a8b", "CANARY_PASS_7c6d", "bank.test"] {
        assert!(
            !raw.windows(n.len()).any(|w| w == n.as_bytes()),
            "{n} in plaintext"
        );
    }
    assert_eq!(
        PasswordStore::load_from([5u8; 32], &path)
            .unwrap()
            .credentials()
            .len(),
        1
    );
    assert!(PasswordStore::load_from([6u8; 32], &path).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
