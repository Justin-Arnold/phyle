//! Open-with defaults: saving them trimmed, reading them by exact key, and
//! clearing them.

use super::{fresh, Scratch};
use crate::error::ErrorKind;

#[test]
fn a_default_app_is_saved_trimmed_and_survives_reopening() {
    let scratch = Scratch::new("open-with-round-trip");

    {
        let store = fresh(&scratch);
        assert!(store
            .default_app("ext:txt")
            .expect("read default")
            .is_none());
        store
            .set_default_app("  ext:txt ", " org.example.TextEditor.desktop ", " Text ")
            .expect("save default");
    }

    let reopened = fresh(&scratch);
    let saved = reopened
        .default_app("ext:txt")
        .expect("read default")
        .expect("default should be saved");
    assert_eq!(saved.file_type_key, "ext:txt");
    assert_eq!(saved.app_id, "org.example.TextEditor.desktop");
    assert_eq!(saved.app_name, "Text");
    assert!(saved.updated_at > 0);
}

#[test]
fn reading_a_default_app_trims_the_key() {
    let scratch = Scratch::new("open-with-read-untrimmed");
    let store = fresh(&scratch);
    store
        .set_default_app("ext:txt", "editor.desktop", "Editor")
        .expect("save default");

    assert_eq!(
        store
            .default_app(" ext:txt ")
            .expect("read padded key")
            .map(|app| app.app_id),
        Some("editor.desktop".to_string())
    );
}

#[test]
fn an_incomplete_default_app_is_refused() {
    let scratch = Scratch::new("open-with-incomplete");
    let store = fresh(&scratch);

    for (key, app_id, app_name) in [
        ("  ", "editor.desktop", "Editor"),
        ("ext:txt", " ", "Editor"),
        ("ext:txt", "editor.desktop", ""),
    ] {
        let error = store
            .set_default_app(key, app_id, app_name)
            .expect_err("incomplete default should be refused");
        assert_eq!(error.kind, ErrorKind::InvalidInput);
        assert_eq!(
            error.message,
            "Unable to save an incomplete open-with default."
        );
    }

    assert!(store
        .default_app("ext:txt")
        .expect("read default")
        .is_none());
}

#[test]
fn saving_a_default_app_again_replaces_it() {
    let scratch = Scratch::new("open-with-replace");
    let store = fresh(&scratch);
    store
        .set_default_app("ext:txt", "first.desktop", "First")
        .expect("save first");
    store
        .set_default_app("ext:txt", "second.desktop", "Second")
        .expect("save second");

    let saved = store
        .default_app("ext:txt")
        .expect("read default")
        .expect("default should be saved");
    assert_eq!(saved.app_id, "second.desktop");
    assert_eq!(saved.app_name, "Second");
}

#[test]
fn clearing_a_default_app_trims_the_key_and_ignores_unknown_or_blank_keys() {
    let scratch = Scratch::new("open-with-clear");
    let store = fresh(&scratch);
    store
        .set_default_app("ext:txt", "editor.desktop", "Editor")
        .expect("save txt");
    store
        .set_default_app("ext:md", "editor.desktop", "Editor")
        .expect("save md");

    store.clear_default_app("   ").expect("clear blank key");
    store
        .clear_default_app("ext:missing")
        .expect("clear unknown key");
    store
        .clear_default_app("  ext:txt  ")
        .expect("clear padded key");

    assert!(store.default_app("ext:txt").expect("read txt").is_none());
    assert!(store.default_app("ext:md").expect("read md").is_some());
}
