use tauri::utils::config::WindowConfig;
use tauri::WebviewUrl;

use std::time::{Duration, Instant};

use super::{configured, gave_up_page, probe_script, Reloads, RELOADS, RELOAD_WINDOW};
use crate::db::WindowSize;

/// The main window's config as `tauri.conf.json` gives it.
fn main_config() -> WindowConfig {
    let config: tauri::Config =
        serde_json::from_str(include_str!("../../../tauri.conf.json")).expect("parse the config");
    config
        .app
        .windows
        .into_iter()
        .find(|window| window.label == "main")
        .expect("a main window")
}

#[test]
fn the_main_window_is_built_by_the_app_not_at_launch() {
    assert!(!main_config().create);
}

#[test]
fn the_config_opens_the_interface_and_keeps_the_rest() {
    let original = main_config();

    let config = configured(original.clone(), None);

    assert_eq!(config.url, WebviewUrl::App("ui/index.html".into()));
    assert_eq!(config.label, original.label);
    assert_eq!(
        (config.width, config.height),
        (original.width, original.height)
    );
    assert_eq!(config.visible, original.visible);
    assert_eq!(config.decorations, original.decorations);
}

#[test]
fn the_config_takes_the_saved_size() {
    let saved = WindowSize {
        width: 1500.0,
        height: 900.0,
        saved_at: 1,
    };

    let config = configured(main_config(), Some(saved));

    assert_eq!(config.url, WebviewUrl::App("ui/index.html".into()));
    assert_eq!((config.width, config.height), (1500.0, 900.0));
}

#[test]
fn a_probe_port_tells_the_page_where_to_report() {
    assert_eq!(
        probe_script(Some("8731")).as_deref(),
        Some("window.__PHYLE_PROBE__ = 8731;")
    );
    assert_eq!(
        probe_script(Some(" 8731 ")).as_deref(),
        Some("window.__PHYLE_PROBE__ = 8731;")
    );
    assert_eq!(probe_script(Some("8731; alert(1)")), None);
    assert_eq!(probe_script(Some("")), None);
    assert_eq!(probe_script(None), None);
}

#[test]
fn a_page_that_keeps_stopping_is_reloaded_three_times_a_minute() {
    let start = Instant::now();
    let mut reloads = Reloads::default();

    for second in 0..RELOADS {
        assert!(reloads.allow(start + Duration::from_secs(second as u64)));
    }
    assert!(!reloads.allow(start + Duration::from_secs(10)));

    // A minute after the first, one more is allowed, and then none until the
    // second is a minute old.
    assert!(reloads.allow(start + RELOAD_WINDOW));
    assert!(!reloads.allow(start + RELOAD_WINDOW + Duration::from_millis(500)));
    assert!(reloads.allow(start + RELOAD_WINDOW + Duration::from_secs(1)));
}

#[test]
fn the_note_names_the_log() {
    let page = gave_up_page(Some(std::path::Path::new("/home/a&b/<x>/phyle.log")));
    assert!(page.contains("stopped 3 times in a minute"), "{page}");
    assert!(
        page.contains("<code>/home/a&amp;b/&lt;x>/phyle.log</code>"),
        "{page}"
    );

    assert!(!gave_up_page(None).contains("<code>"));
}
