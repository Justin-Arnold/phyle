//! Settings, the window size and the keyed preferences: saving them whole,
//! tidying the size, and which keys the UI can reach.

use serde_json::Value;

use super::{fresh, read_meta, write_meta, Scratch};
use crate::db::prefs::{SETTINGS, WINDOW};
use crate::db::{now_secs, Db, PrefKey, WindowSize};
use crate::error::ErrorKind;

fn size(width: f64, height: f64, saved_at: i64) -> WindowSize {
    WindowSize {
        width,
        height,
        saved_at,
    }
}

fn saved_size(store: &Db) -> WindowSize {
    store
        .window_size()
        .expect("read window dimensions")
        .expect("dimensions should be saved")
}

#[test]
fn the_window_size_is_missing_until_saved() {
    let scratch = Scratch::new("window-missing");
    let store = fresh(&scratch);

    assert!(store
        .window_size()
        .expect("read window dimensions")
        .is_none());
}

#[test]
fn a_saved_window_size_is_rounded_and_survives_reopening() {
    let scratch = Scratch::new("window-round-trip");

    {
        let store = fresh(&scratch);
        store
            .save_window_size(size(1280.4, 800.6, 42))
            .expect("save window dimensions");
    }

    let saved = saved_size(&fresh(&scratch));
    assert_eq!(saved.width, 1280.0);
    assert_eq!(saved.height, 801.0);
    assert_eq!(saved.saved_at, 42);
}

#[test]
fn a_window_size_below_the_minimum_is_raised_to_960_by_640() {
    let scratch = Scratch::new("window-too-small");
    let store = fresh(&scratch);

    store
        .save_window_size(size(100.0, -50.0, 1))
        .expect("save small dimensions");

    let saved = saved_size(&store);
    assert_eq!((saved.width, saved.height), (960.0, 640.0));
}

#[test]
fn a_window_size_above_the_maximum_is_capped_at_10000() {
    let scratch = Scratch::new("window-too-large");
    let store = fresh(&scratch);

    store
        .save_window_size(size(20000.0, 15000.0, 1))
        .expect("save large dimensions");

    let saved = saved_size(&store);
    assert_eq!((saved.width, saved.height), (10000.0, 10000.0));
}

#[test]
fn a_window_size_that_is_not_finite_is_silently_skipped() {
    let scratch = Scratch::new("window-non-finite");
    let store = fresh(&scratch);
    store
        .save_window_size(size(1200.0, 900.0, 5))
        .expect("save valid dimensions");

    for (width, height) in [
        (f64::NAN, 900.0),
        (1200.0, f64::INFINITY),
        (f64::NEG_INFINITY, f64::NAN),
    ] {
        store
            .save_window_size(size(width, height, 6))
            .expect("non-finite dimensions are skipped without an error");
    }

    let saved = saved_size(&store);
    assert_eq!(
        (saved.width, saved.height, saved.saved_at),
        (1200.0, 900.0, 5)
    );
}

#[test]
fn a_window_size_without_a_positive_time_is_stamped_now() {
    let before = now_secs();

    for saved_at in [0, -5] {
        let tidied = size(1000.0, 700.0, saved_at)
            .tidied()
            .expect("finite dimensions are kept");
        assert!(tidied.saved_at >= before);
    }

    let kept = size(1000.0, 700.0, 42)
        .tidied()
        .expect("finite dimensions are kept");
    assert_eq!(kept.saved_at, 42);
}

#[test]
fn a_stored_window_size_is_tidied_again_when_read() {
    let scratch = Scratch::new("window-normalise-on-read");
    let store = fresh(&scratch);
    write_meta(
        &store,
        WINDOW.key,
        r#"{"width":5.0,"height":99999.0,"savedAt":7}"#,
    );

    let saved = saved_size(&store);
    assert_eq!(
        (saved.width, saved.height, saved.saved_at),
        (960.0, 10000.0, 7)
    );
}

#[test]
fn a_stored_window_size_that_does_not_parse_is_an_error() {
    let scratch = Scratch::new("window-unparseable");
    let store = fresh(&scratch);

    for raw in ["not json", r#"{"width":1000,"height":700}"#] {
        write_meta(&store, WINDOW.key, raw);
        let error = store
            .window_size()
            .expect_err("unparseable dimensions should fail");
        assert_eq!(error.kind, ErrorKind::Db);
        assert!(error
            .message
            .starts_with("Unable to parse saved window dimensions: "));
    }
}

#[test]
fn a_window_size_measured_now_is_stamped_with_the_current_time() {
    let before = now_secs();
    let measured = WindowSize::now(1024.5, 768.0);

    assert_eq!(measured.width, 1024.5);
    assert_eq!(measured.height, 768.0);
    assert!(measured.saved_at >= before);
}

#[test]
fn settings_round_trip_and_are_replaced_whole() {
    let scratch = Scratch::new("settings-round-trip");

    {
        let store = fresh(&scratch);
        assert_eq!(store.settings().expect("read settings"), None);
        store
            .save_settings(serde_json::json!({ "theme": "dark", "showHidden": true }))
            .expect("save settings");
        store
            .save_settings(serde_json::json!({ "fontSize": 13 }))
            .expect("replace settings");
    }

    let reopened = fresh(&scratch);
    assert_eq!(
        reopened.settings().expect("read settings"),
        Some(serde_json::json!({ "fontSize": 13 }))
    );
}

#[test]
fn null_settings_read_back_as_some_null() {
    let scratch = Scratch::new("settings-null");
    let store = fresh(&scratch);

    store
        .save_settings(Value::Null)
        .expect("save null settings");

    assert_eq!(store.settings().expect("read settings"), Some(Value::Null));
}

#[test]
fn stored_settings_that_do_not_parse_are_an_error() {
    let scratch = Scratch::new("settings-unparseable");
    let store = fresh(&scratch);
    write_meta(&store, SETTINGS.key, "{broken");

    let error = store
        .settings()
        .expect_err("unparseable settings should fail");

    assert_eq!(error.kind, ErrorKind::Db);
    assert!(error
        .message
        .starts_with("Unable to parse saved app settings: "));
}

const PREF_KEYS: [(PrefKey, &str); 3] = [
    (PrefKey::UiSettings, "ui:settings"),
    (PrefKey::UiSession, "ui:session"),
    (PrefKey::UiChoice, "ui:choice"),
];

#[test]
fn each_pref_key_round_trips_and_is_replaced_whole() {
    let scratch = Scratch::new("prefs-round-trip");

    {
        let store = fresh(&scratch);
        for (key, _) in PREF_KEYS {
            assert_eq!(store.pref(key).expect("read pref"), None);
            store
                .save_pref(key, serde_json::json!({ "first": true }))
                .expect("save pref");
            store
                .save_pref(key, serde_json::json!({ "key": format!("{key:?}") }))
                .expect("replace pref");
        }
    }

    let reopened = fresh(&scratch);
    for (key, _) in PREF_KEYS {
        assert_eq!(
            reopened.pref(key).expect("read pref"),
            Some(serde_json::json!({ "key": format!("{key:?}") }))
        );
    }
}

#[test]
fn prefs_are_stored_under_their_own_keys_apart_from_the_settings() {
    let scratch = Scratch::new("prefs-apart");
    let store = fresh(&scratch);
    store
        .save_settings(serde_json::json!({ "theme": "dark" }))
        .expect("save settings");

    store
        .save_pref(PrefKey::UiChoice, Value::from("next"))
        .expect("save choice");

    assert_eq!(
        store.settings().expect("read settings"),
        Some(serde_json::json!({ "theme": "dark" }))
    );
    assert_eq!(store.pref(PrefKey::UiSettings).expect("read pref"), None);
    assert_eq!(read_meta(&store, "ui:choice").as_deref(), Some("\"next\""));
}

#[test]
fn pref_keys_cross_the_wire_as_their_names() {
    for (key, name) in PREF_KEYS {
        assert_eq!(serde_json::to_value(key).expect("serializes"), name);
        assert_eq!(
            serde_json::from_value::<PrefKey>(Value::from(name)).expect("deserializes"),
            key
        );
    }
}

#[test]
fn only_the_listed_pref_keys_are_accepted() {
    for name in [
        "app:settings",
        "window:size",
        "ui:other",
        "ui:",
        "",
        "UiChoice",
    ] {
        assert!(
            serde_json::from_value::<PrefKey>(Value::from(name)).is_err(),
            "{name:?} should be refused"
        );
    }
}

#[test]
fn a_stored_pref_that_does_not_parse_is_an_error() {
    let scratch = Scratch::new("prefs-unparseable");
    let store = fresh(&scratch);
    write_meta(&store, "ui:session", "{broken");

    let error = store
        .pref(PrefKey::UiSession)
        .expect_err("an unparseable pref should fail");

    assert_eq!(error.kind, ErrorKind::Db);
    assert!(error.message.contains("UI session"), "{}", error.message);
}
