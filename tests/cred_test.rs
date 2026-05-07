use rssh::cred::aes_store::{self, AesStore};
use rssh::cred::CredentialStore;

#[test]
fn test_aes_store_full_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    let mut store = AesStore::new();
    store.path = path.clone();

    // Store a credential
    store.store("my-server", "s3cret").unwrap();

    // Retrieve it
    let password = store.retrieve("my-server").unwrap();
    assert_eq!(password, "s3cret");

    // Delete it
    store.delete("my-server").unwrap();

    // Verify deletion
    assert!(store.retrieve("my-server").is_err());
}

#[test]
fn test_aes_store_rename() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    let mut store = AesStore::new();
    store.path = path.clone();

    store.store("old-name", "password123").unwrap();
    store.rename("old-name", "new-name").unwrap();

    assert!(store.retrieve("old-name").is_err());
    let password = store.retrieve("new-name").unwrap();
    assert_eq!(password, "password123");
}

#[test]
fn test_aes_store_multiple_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    let mut store = AesStore::new();
    store.path = path.clone();

    store.store("server1", "pwd1").unwrap();
    store.store("server2", "pwd2").unwrap();
    store.store("server3", "pwd3").unwrap();

    assert_eq!(store.retrieve("server1").unwrap(), "pwd1");
    assert_eq!(store.retrieve("server2").unwrap(), "pwd2");
    assert_eq!(store.retrieve("server3").unwrap(), "pwd3");
}

#[test]
fn test_aes_persistence_across_instances() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    // First instance: store a credential
    let mut store1 = AesStore::new();
    store1.path = path.clone();
    store1.store("server", "secret").unwrap();

    // Second instance: read from same file (auto-unlocks with machine ID)
    let mut store2 = AesStore::new();
    store2.path = path.clone();

    let password = store2.retrieve("server").unwrap();
    assert_eq!(password, "secret");
}

#[test]
fn test_aes_delete_nonexistent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    let mut store = AesStore::new();
    store.path = path.clone();

    assert!(store.delete("nonexistent").is_err());
}

#[test]
fn test_sha256_known_vector() {
    // SHA-256("") = e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855
    let hash = aes_store::SimpleHash::hash(b"");
    assert_eq!(
        hex::encode(hash),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn test_sha256_abc() {
    // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
    let hash = aes_store::SimpleHash::hash(b"abc");
    assert_eq!(
        hex::encode(hash),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
