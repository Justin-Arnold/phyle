//! Removing secrets from the keyring only after the database stops using
//! them, and retrying the removals that fail.

use std::sync::Arc;

use super::{count_rows, open, raw, read_meta, MemoryKeyring, Scratch};
use crate::db::remotes::REMOTES;
use crate::db::Db;
use crate::error::ErrorKind;
use crate::remote::RemoteConfig;

fn remotes_json(store: &Db) -> Option<String> {
    read_meta(store, REMOTES.key)
}

fn with_password(id: &str, password: &str) -> RemoteConfig {
    RemoteConfig {
        id: id.to_string(),
        name: format!("Remote {id}"),
        scheme: "webdav".to_string(),
        root: None,
        options: [("password".to_string(), password.to_string())].into(),
    }
}

fn set_read_only(store: &Db, read_only: bool) {
    let pragma = if read_only {
        "PRAGMA query_only = ON"
    } else {
        "PRAGMA query_only = OFF"
    };
    raw(store)
        .execute_batch(pragma)
        .expect("switch test database writes");
}

#[test]
fn a_failed_save_keeps_the_old_secret_reference() {
    let scratch = Scratch::new("remote-credential-db-rollback");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let mut config = with_password("transactional_remote", "test-only-first-password");
    config
        .options
        .insert("endpoint".to_string(), "https://dav.test".to_string());
    store
        .save_remote(config.clone())
        .expect("the first save should succeed");
    let saved_json = remotes_json(&store).expect("initial metadata");
    assert_eq!(keyring.secrets().len(), 1);

    set_read_only(&store, true);
    config.options.insert(
        "password".to_string(),
        "test-only-replacement-password".to_string(),
    );
    let error = store
        .save_remote(config)
        .expect_err("a read-only database should refuse the save");
    assert_eq!(error.kind, ErrorKind::Db);
    set_read_only(&store, false);

    assert_eq!(remotes_json(&store).as_deref(), Some(saved_json.as_str()));
    assert_eq!(keyring.secrets().len(), 1);
    let loaded = store
        .remote_configs()
        .expect("the saved config should still load");
    assert_eq!(
        loaded[0].options.get("password").map(String::as_str),
        Some("test-only-first-password")
    );
}

#[test]
fn a_replaced_secret_is_committed_before_the_old_one_is_removed_and_retried() {
    let scratch = Scratch::new("remote-credential-replacement-cleanup");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let mut config = with_password("replaced_remote", "test-only-earlier-password");
    store
        .save_remote(config.clone())
        .expect("the first secret should save");

    keyring.fail_removes(true);
    config
        .options
        .insert("password".to_string(), "test-only-new-password".to_string());
    store
        .save_remote(config)
        .expect("the replacement should commit before the cleanup");
    assert_eq!(keyring.secrets().len(), 2);
    let loaded = store
        .remote_configs()
        .expect("the new reference should already be in use");
    assert_eq!(
        loaded[0].options.get("password").map(String::as_str),
        Some("test-only-new-password")
    );

    keyring.fail_removes(false);
    drop(store);
    let reopened = open(&scratch, keyring.clone());
    assert_eq!(keyring.secrets().len(), 1);
    assert_eq!(
        reopened
            .remote_configs()
            .expect("the replacement should survive the retried cleanup")[0]
            .options
            .get("password")
            .map(String::as_str),
        Some("test-only-new-password")
    );
}

#[test]
fn a_deleted_remote_is_committed_before_its_secrets_are_removed_and_retried() {
    let scratch = Scratch::new("remote-credential-delete-retry");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    store
        .save_remote(with_password(
            "removed_remote",
            "test-only-removed-password",
        ))
        .expect("remote should save");
    assert_eq!(keyring.secrets().len(), 1);

    keyring.fail_removes(true);
    assert!(store
        .delete_remote("removed_remote")
        .expect("deleting the remote should not wait on the keyring"));
    assert_eq!(remotes_json(&store).as_deref(), Some("[]"));
    assert_eq!(keyring.secrets().len(), 1);
    assert_eq!(count_rows(&store, "secret_cleanup"), 1);

    keyring.fail_removes(false);
    drop(store);
    let reopened = open(&scratch, keyring.clone());
    assert!(keyring.secrets().is_empty());
    assert_eq!(count_rows(&reopened, "secret_cleanup"), 0);
    assert!(reopened
        .remote_configs()
        .expect("the deleted remote should stay deleted")
        .is_empty());
}

#[test]
fn a_failed_delete_keeps_the_remote_and_its_secrets() {
    let scratch = Scratch::new("remote-credential-delete-db-failure");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    store
        .save_remote(with_password(
            "removed_remote",
            "test-only-retained-password",
        ))
        .expect("remote should save");
    let saved_json = remotes_json(&store).expect("saved remote metadata");

    set_read_only(&store, true);
    let error = store
        .delete_remote("removed_remote")
        .expect_err("a database failure should keep the secrets");
    assert_eq!(error.kind, ErrorKind::Db);
    set_read_only(&store, false);

    assert_eq!(remotes_json(&store).as_deref(), Some(saved_json.as_str()));
    assert_eq!(keyring.secrets().len(), 1);
    assert_eq!(count_rows(&store, "secret_cleanup"), 0);
}

/// Two remotes saved under one id, each with its own secret in the keyring,
/// as an old version could leave them.
fn twice_saved(store: &Db, keyring: &MemoryKeyring) {
    let json = serde_json::to_string(&vec![
        with_password("twin", "test-only-first-twin"),
        with_password("twin", "test-only-second-twin"),
    ])
    .expect("serialize twins");
    super::write_meta(store, REMOTES.key, &json);
    store.remote_configs().expect("seal the twins' secrets");
    assert_eq!(keyring.secrets().len(), 2);
}

#[test]
fn saving_a_repeated_id_keeps_one_remote_and_drops_every_copy_s_secrets() {
    let scratch = Scratch::new("remote-credential-repeated-save");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    twice_saved(&store, &keyring);

    store
        .save_remote(with_password("twin", "test-only-new-twin"))
        .expect("save over the twins");

    let saved = store.remote_configs().expect("reload");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].options["password"], "test-only-new-twin");
    assert_eq!(
        keyring.secrets().into_values().collect::<Vec<_>>(),
        ["test-only-new-twin"]
    );
    assert_eq!(count_rows(&store, "secret_cleanup"), 0);
}

#[test]
fn deleting_a_repeated_id_drops_every_copy_s_secrets() {
    let scratch = Scratch::new("remote-credential-repeated-delete");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    twice_saved(&store, &keyring);

    assert!(store.delete_remote("twin").expect("delete the twins"));

    assert!(store.remote_configs().expect("reload").is_empty());
    assert!(keyring.secrets().is_empty());
    assert_eq!(count_rows(&store, "secret_cleanup"), 0);
}

#[test]
fn a_keyring_failure_partway_through_sealing_leaves_nothing_in_the_keyring() {
    let scratch = Scratch::new("remote-credential-seal-partway");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let json = serde_json::to_string(&vec![
        with_password("first", "test-only-first"),
        with_password("second", "test-only-second"),
    ])
    .expect("serialize plain remotes");
    super::write_meta(&store, REMOTES.key, &json);
    keyring.fail_puts_after(1);

    // Loading keeps working on the plain secrets, and so does a save that
    // has to seal them first.
    assert_eq!(store.remote_configs().expect("load").len(), 2);
    assert!(keyring.secrets().is_empty());
    assert!(store
        .save_remote(with_password("third", "test-only-third"))
        .is_err());
    assert!(keyring.secrets().is_empty());
    assert_eq!(remotes_json(&store).as_deref(), Some(json.as_str()));
}

#[test]
fn a_failed_database_write_after_sealing_takes_the_sealed_secrets_back_out() {
    let scratch = Scratch::new("remote-credential-seal-then-fail");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let json = serde_json::to_string(&vec![with_password("plain", "test-only-plain")])
        .expect("serialize a plain remote");
    super::write_meta(&store, REMOTES.key, &json);
    set_read_only(&store, true);

    assert_eq!(store.remote_configs().expect("load").len(), 1);
    assert!(keyring.secrets().is_empty());
    assert!(store
        .save_remote(with_password("other", "test-only-other"))
        .is_err());
    assert!(keyring.secrets().is_empty());
    set_read_only(&store, false);
}
