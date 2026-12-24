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

#[test]
fn merges_formats_once_and_reset_cannot_restore_legacy_preferences() {
    let scratch = Scratch::new("merge-apps");
    let db = fresh(&scratch);
    for (key, id) in [
        ("ext:jpg", "older"),
        ("ext:jpeg", "winner"),
        ("mime:image/jpeg", "removed"),
        ("ext:unknown", "other"),
    ] {
        db.set_default_app(key, id, id).unwrap();
    }
    db.conn.lock().unwrap().execute("UPDATE default_apps SET updated_at=CASE app_id WHEN 'removed' THEN 30 WHEN 'winner' THEN 20 ELSE 10 END", []).unwrap();
    let upgrade = |db: &crate::db::Db| {
        db.merge_default_apps(
            |key| match key {
                "ext:jpg" | "ext:jpeg" => "mime:image/jpeg".into(),
                _ => key.into(),
            },
            |id| id != "removed",
        )
        .unwrap()
    };
    upgrade(&db);
    drop(db);
    let db = fresh(&scratch);
    upgrade(&db);
    let merged = db.default_app("mime:image/jpeg").unwrap().unwrap();
    assert_eq!((merged.app_id.as_str(), merged.updated_at), ("winner", 20));
    assert!(db.default_app("ext:jpg").unwrap().is_none());
    assert!(db.default_app("ext:jpeg").unwrap().is_none());
    db.clear_default_app("mime:image/jpeg").unwrap();
    upgrade(&db);
    assert!(db.default_app("mime:image/jpeg").unwrap().is_none());
    assert_eq!(
        db.default_app("ext:unknown").unwrap().unwrap().app_id,
        "other"
    );
}

#[test]
fn failed_conversion_rolls_back_and_tied_timestamps_use_stable_key_order() {
    let scratch = Scratch::new("merge-apps-rollback");
    let db = fresh(&scratch);
    db.set_default_app("ext:jpg", "b", "B").unwrap();
    db.set_default_app("ext:jpeg", "a", "A").unwrap();
    db.conn.lock().unwrap().execute_batch("UPDATE default_apps SET updated_at=42;
        CREATE TEMP TRIGGER fail_conversion BEFORE INSERT ON default_apps BEGIN SELECT RAISE(ABORT,'test'); END;").unwrap();
    let merge = || db.merge_default_apps(|_| "mime:image/jpeg".into(), |_| true);
    assert!(merge().is_err());
    assert!(db.default_app("ext:jpg").unwrap().is_some());
    assert!(db.default_app("ext:jpeg").unwrap().is_some());
    db.conn
        .lock()
        .unwrap()
        .execute_batch("DROP TRIGGER fail_conversion")
        .unwrap();
    merge().unwrap();
    assert_eq!(
        db.default_app("mime:image/jpeg").unwrap().unwrap().app_id,
        "a"
    );
}
