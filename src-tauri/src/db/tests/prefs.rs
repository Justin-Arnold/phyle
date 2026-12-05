//! Settings and the window size: saving them whole, and tidying the size.

use serde_json::Value;

use super::{fresh, write_meta, Scratch};
use crate::db::prefs::{SETTINGS, WINDOW};
use crate::db::{now_secs, Db, WindowSize};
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
