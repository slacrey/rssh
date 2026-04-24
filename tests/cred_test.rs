use rssh::cred::aes_store::{self, AesStore};
use rssh::cred::CredentialStore;
use std::path::PathBuf;

#[test]
fn test_aes_store_full_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    let mut store = AesStore::new();
    store.path = path.clone();
    store.set_master_password("test-master-password").unwrap();
    assert!(store.is_unlocked());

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
    store.set_master_password("master").unwrap();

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
    store.set_master_password("master").unwrap();

    store.store("server1", "pwd1").unwrap();
    store.store("server2", "pwd2").unwrap();
    store.store("server3", "pwd3").unwrap();

    assert_eq!(store.retrieve("server1").unwrap(), "pwd1");
    assert_eq!(store.retrieve("server2").unwrap(), "pwd2");
    assert_eq!(store.retrieve("server3").unwrap(), "pwd3");
}

#[test]
fn test_aes_unlock_with_correct_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    // First session: create and store
    let mut store1 = AesStore::new();
    store1.path = path.clone();
    store1.set_master_password("correct-password").unwrap();
    store1.store("server", "secret").unwrap();

    // Second session: unlock with same password
    let mut store2 = AesStore::new();
    store2.path = path.clone();
    store2.unlock("correct-password").unwrap();

    let password = store2.retrieve("server").unwrap();
    assert_eq!(password, "secret");
}

#[test]
fn test_aes_unlock_with_wrong_password() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    // First session: create and store
    let mut store1 = AesStore::new();
    store1.path = path.clone();
    store1.set_master_password("correct-password").unwrap();
    store1.store("server", "secret").unwrap();

    // Second session: try wrong password
    let mut store2 = AesStore::new();
    store2.path = path.clone();
    assert!(store2.unlock("wrong-password").is_err());
    assert!(!store2.is_unlocked());
}

#[test]
fn test_aes_delete_nonexistent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("credentials.enc");

    let mut store = AesStore::new();
    store.path = path.clone();
    store.set_master_password("master").unwrap();

    assert!(store.delete("nonexistent").is_err());
}

#[test]
fn test_key_derivation_deterministic() {
    let salt = b"saltvalue1234567"; // 16 bytes
    let key1 = aes_store::derive_key(b"password", salt).unwrap();
    let key2 = aes_store::derive_key(b"password", salt).unwrap();
    assert_eq!(key1, key2);
}

#[test]
fn test_key_derivation_different_inputs() {
    let salt = b"saltvalue1234567"; // 16 bytes
    let key1 = aes_store::derive_key(b"password1", salt).unwrap();
    let key2 = aes_store::derive_key(b"password2", salt).unwrap();
    assert_ne!(key1, key2);
}
