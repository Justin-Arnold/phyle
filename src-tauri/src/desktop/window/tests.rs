use tauri::utils::config::WindowConfig;
use tauri::WebviewUrl;

use super::{configured, probe_script};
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
