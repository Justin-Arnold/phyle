//! Saved remotes: reloading them, and keeping their secrets in the keyring.

use std::collections::HashMap;
use std::sync::Arc;

use super::{file_contains, open, raw, read_meta, write_meta, MemoryKeyring, Scratch};
use crate::db::remotes::REMOTES;
use crate::db::Db;
use crate::error::ErrorKind;
use crate::remote::RemoteConfig;

fn remotes_json(store: &Db) -> Option<String> {
    read_meta(store, REMOTES.key)
}

fn webdav(id: &str, options: &[(&str, &str)]) -> RemoteConfig {
    RemoteConfig {
        id: id.to_string(),
        name: format!("Remote {id}"),
        scheme: "webdav".to_string(),
        root: None,
        options: options
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
    }
}

/// Saves `config` as JSON with its secrets in plain text, as if the
/// keyring had never been used.
fn write_plaintext(store: &Db, config: &RemoteConfig) -> String {
    let json = serde_json::to_string(&vec![config.clone()]).expect("serialize plaintext config");
    write_meta(store, REMOTES.key, &json);
    json
}

#[test]
fn saved_remotes_reload_and_delete() {
    let scratch = Scratch::new("remote-volumes");
    let keyring = Arc::new(MemoryKeyring::default());
    let config = RemoteConfig {
        id: "remote_one".to_string(),
        name: "Remote One".to_string(),
        scheme: "fs".to_string(),
        root: Some("/tmp/remote-one".to_string()),
        options: HashMap::from([("custom".to_string(), "value".to_string())]),
    };

    {
        let store = open(&scratch, keyring.clone());
        store
            .save_remote(config.clone())
            .expect("remote config should save");
        let configs = store.remote_configs().expect("remote configs should list");
        assert_eq!(configs.len(), 1);
        assert_eq!(configs[0].id, config.id);
        assert_eq!(configs[0].name, config.name);
        assert_eq!(configs[0].scheme, config.scheme);
        assert_eq!(configs[0].root, config.root);
        assert_eq!(configs[0].options, config.options);
    }

    let store = open(&scratch, keyring);
    assert_eq!(
        store
            .remote_configs()
            .expect("remote configs should reload")
            .len(),
        1
    );
    assert!(store
        .delete_remote(&config.id)
        .expect("remote config should remove"));
    assert!(store
        .remote_configs()
        .expect("remote configs should list after removal")
        .is_empty());
}

#[test]
fn remote_secrets_are_saved_as_keyring_references_and_read_back() {
    let scratch = Scratch::new("remote-credential-storage");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let config = RemoteConfig {
        id: "secure_remote".to_string(),
        name: "Secure Remote".to_string(),
        scheme: "s3".to_string(),
        root: Some("documents".to_string()),
        options: HashMap::from([
            (
                "endpoint".to_string(),
                "https://test-user:test-only-url-password@storage.test".to_string(),
            ),
            ("access_key_id".to_string(), "TEST-KEY-ID".to_string()),
            (
                "secret_access_key".to_string(),
                "test-only-secret-access-value".to_string(),
            ),
            (
                "session_token".to_string(),
                "test-only-session-token-value".to_string(),
            ),
            ("custom".to_string(), "kept-in-sqlite".to_string()),
        ]),
    };

    store
        .save_remote(config.clone())
        .expect("secure remote should save");

    let json = remotes_json(&store).expect("remote metadata should exist");
    assert!(!json.contains("test-only-secret-access-value"));
    assert!(!json.contains("test-only-session-token-value"));
    assert!(!json.contains("test-only-url-password"));
    assert!(json.contains("secretRefs"));
    assert!(json.contains("conn-"));
    assert!(json.contains("kept-in-sqlite"));
    assert!(json.contains("TEST-KEY-ID"));

    let loaded = store.remote_configs().expect("secure remote should load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].options, config.options);
    assert_eq!(keyring.secrets().len(), 3);
}

#[test]
fn plaintext_secrets_move_to_the_keyring_and_reload_after_reopening() {
    let scratch = Scratch::new("remote-credential-migration");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let config = webdav(
        "plain_remote",
        &[
            ("endpoint", "https://dav.test"),
            ("password", "test-only-plain-password"),
            ("username", "phyle-test"),
        ],
    );
    write_plaintext(&store, &config);
    assert!(file_contains(&scratch.file, "test-only-plain-password"));

    let moved = store
        .remote_configs()
        .expect("plaintext remote should move");
    assert_eq!(moved[0].options, config.options);
    let json = remotes_json(&store).expect("moved metadata should exist");
    assert!(!json.contains("test-only-plain-password"));
    assert!(json.contains("secretRefs"));
    drop(store);
    assert!(!file_contains(&scratch.file, "test-only-plain-password"));

    let reopened = open(&scratch, keyring);
    let reloaded = reopened
        .remote_configs()
        .expect("moved remote should reload");
    assert_eq!(reloaded[0].options, config.options);
}

#[test]
fn a_keyring_failure_while_moving_plaintext_secrets_keeps_the_json_and_the_session_working() {
    let scratch = Scratch::new("remote-credential-migration-failure");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let config = webdav(
        "plain_remote",
        &[
            ("endpoint", "https://dav.test"),
            ("password", "test-only-degraded-password"),
            ("access_token", "test-only-degraded-token"),
            ("username", "phyle-test"),
        ],
    );
    let json = write_plaintext(&store, &config);
    keyring.fail_puts_after(1);

    let loaded = store
        .remote_configs()
        .expect("plaintext load should degrade without aborting startup");
    assert_eq!(loaded[0].options, config.options);
    assert_eq!(remotes_json(&store).as_deref(), Some(json.as_str()));
}

#[test]
fn a_failed_write_while_moving_plaintext_secrets_keeps_the_json_and_retries_cleanly() {
    let scratch = Scratch::new("remote-credential-migration-db-failure");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let config = webdav(
        "plain_remote",
        &[
            ("endpoint", "https://dav.test"),
            ("password", "test-only-db-failure-password"),
        ],
    );
    let json = write_plaintext(&store, &config);
    raw(&store)
        .execute_batch("PRAGMA query_only = ON")
        .expect("make test database read-only");

    let loaded = store
        .remote_configs()
        .expect("plaintext config should load after a failed write");
    assert_eq!(loaded[0].options, config.options);
    assert_eq!(remotes_json(&store).as_deref(), Some(json.as_str()));
    raw(&store)
        .execute_batch("PRAGMA query_only = OFF")
        .expect("restore test database writes");

    let retried = store
        .remote_configs()
        .expect("moving the secrets should retry");
    assert_eq!(retried[0].options, config.options);
    let moved_json = remotes_json(&store).expect("moved metadata");
    assert!(!moved_json.contains("test-only-db-failure-password"));
    assert_eq!(keyring.secrets().len(), 1);
}

#[test]
fn a_remote_whose_secrets_cannot_be_read_still_lists_its_other_settings() {
    let scratch = Scratch::new("remote-credential-degraded-load");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let config = webdav(
        "safe_remote",
        &[
            ("endpoint", "https://dav.test"),
            ("password", "test-only-unavailable-password"),
            ("username", "phyle-test"),
        ],
    );
    store
        .save_remote(config)
        .expect("secure remote should save");
    keyring.fail_gets(true);

    let loaded = store
        .remote_configs()
        .expect("the safe settings should remain visible");
    assert_eq!(loaded.len(), 1);
    assert_eq!(
        loaded[0].options.get("endpoint"),
        Some(&"https://dav.test".to_string())
    );
    assert_eq!(
        loaded[0].options.get("username"),
        Some(&"phyle-test".to_string())
    );
    assert!(!loaded[0].options.contains_key("password"));

    keyring.fail_gets(false);
    keyring.forget_all();
    let missing = store
        .remote_configs()
        .expect("a missing secret should not hide the remote");
    assert!(!missing[0].options.contains_key("password"));
}

#[test]
fn saving_while_the_keyring_is_locked_keeps_secrets_left_out() {
    let scratch = Scratch::new("remote-credential-locked-save");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let config = webdav(
        "locked_remote",
        &[
            ("endpoint", "https://dav.test"),
            ("password", "test-only-preserved-password"),
        ],
    );
    store
        .save_remote(config)
        .expect("secure remote should save");
    assert_eq!(keyring.secrets().len(), 1);

    keyring.fail_gets(true);
    let mut without_secrets = store
        .remote_configs()
        .expect("the safe settings should remain editable")
        .remove(0);
    assert!(!without_secrets.options.contains_key("password"));
    without_secrets.name = "Edited while locked".to_string();
    store
        .save_remote(without_secrets)
        .expect("unrelated changes should keep the hidden references");

    keyring.fail_gets(false);
    let reloaded = store
        .remote_configs()
        .expect("the secret should come back after unlocking");
    assert_eq!(reloaded[0].name, "Edited while locked");
    assert_eq!(
        reloaded[0].options.get("password").map(String::as_str),
        Some("test-only-preserved-password")
    );
    assert_eq!(keyring.secrets().len(), 1);

    let mut cleared = reloaded[0].clone();
    cleared
        .options
        .insert("password".to_string(), String::new());
    store
        .save_remote(cleared)
        .expect("an explicit empty secret should clear it");
    assert!(
        !store.remote_configs().expect("cleared config should load")[0]
            .options
            .contains_key("password")
    );
    assert!(keyring.secrets().is_empty());
}

#[test]
fn a_remote_without_secrets_never_needs_the_keyring() {
    let scratch = Scratch::new("remote-without-credentials");
    let keyring = Arc::new(MemoryKeyring::default());
    keyring.fail_puts(true);
    keyring.fail_gets(true);
    let store = open(&scratch, keyring);
    let config = RemoteConfig {
        id: "local_remote".to_string(),
        name: "Local Remote".to_string(),
        scheme: "fs".to_string(),
        root: Some("/tmp".to_string()),
        options: HashMap::from([("custom".to_string(), "value".to_string())]),
    };

    store
        .save_remote(config.clone())
        .expect("a remote without secrets should save");
    let loaded = store
        .remote_configs()
        .expect("a remote without secrets should load");
    assert_eq!(loaded[0].options, config.options);
}

#[test]
fn saving_a_secret_fails_closed_when_the_keyring_is_unavailable() {
    let scratch = Scratch::new("remote-credential-save-failure");
    let keyring = Arc::new(MemoryKeyring::default());
    keyring.fail_puts(true);
    let store = open(&scratch, keyring);
    let config = webdav(
        "failed_remote",
        &[("password", "test-only-unsaved-password")],
    );

    let error = store
        .save_remote(config)
        .expect_err("saving a secret should fail closed");
    assert_eq!(error.kind, ErrorKind::Keyring);
    assert!(remotes_json(&store).is_none());
}
