//! The main window: built at start from its config with the chosen UI's
//! page and the size last saved, and its size saved on close and on quit.

use std::thread;
use std::time::Duration;

use serde_json::Value;
use tauri::utils::config::WindowConfig;
use tauri::{
    App, AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use crate::db::{Db, PrefKey, WindowSize};

const MAIN_WINDOW: &str = "main";

/// Picks the UI for one start, overriding the saved choice.
const UI_VARIABLE: &str = "PHYLE_UI";

/// A local port the new UI's measurement run reports to. When it's set, the
/// page starts the run by itself and posts the results there.
const PROBE_VARIABLE: &str = "PHYLE_PROBE";

/// How long the page has to show the window itself before it is shown
/// anyway, so a page that fails to load never leaves an invisible window.
const SHOW_AFTER: Duration = Duration::from_secs(4);

/// The UIs the main window can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ui {
    /// The Vue UI in `src/`.
    Old,
    /// The new UI in `ui/`.
    Next,
}

impl Ui {
    /// The page the window loads, relative to the app's root.
    pub fn page(self) -> &'static str {
        match self {
            Self::Old => "index.html",
            Self::Next => "ui/index.html",
        }
    }

    /// The UI named `old` or `next`.
    fn named(name: &str) -> Option<Self> {
        match name {
            "old" => Some(Self::Old),
            "next" => Some(Self::Next),
            _ => None,
        }
    }

    /// The UI named by `variable` (the value of `PHYLE_UI`), else by
    /// `saved` (the `ui:choice` preference), else the old UI. A value that
    /// names neither UI is passed over with a warning.
    pub fn choose(variable: Option<&str>, saved: Option<&Value>) -> Self {
        if let Some(name) = variable.map(str::trim).filter(|name| !name.is_empty()) {
            match Self::named(name) {
                Some(ui) => return ui,
                None => eprintln!("{UI_VARIABLE}={name} names no UI; use old or next."),
            }
        }

        if let Some(saved) = saved {
            match saved.as_str().and_then(Self::named) {
                Some(ui) => return ui,
                None => eprintln!("The saved UI choice {saved} names no UI; opening the old UI."),
            }
        }

        Self::Old
    }
}

/// Builds the main window from its config in `tauri.conf.json`, loading the
/// chosen UI's page at the size last saved, and saves its size when it
/// closes. If the page hasn't shown the window after a few seconds, it's
/// shown anyway.
pub fn open<R: Runtime>(app: &App<R>) -> tauri::Result<()> {
    let store = app.try_state::<Db>();
    let saved_choice = store
        .as_ref()
        .and_then(|store| store.pref(PrefKey::UiChoice).ok().flatten());
    let saved_size = store.and_then(|store| store.window_size().ok().flatten());
    let variable = std::env::var(UI_VARIABLE).ok();
    let ui = Ui::choose(variable.as_deref(), saved_choice.as_ref());

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == MAIN_WINDOW)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    let config = configured(config, ui, saved_size);

    let mut builder = WebviewWindowBuilder::from_config(app.handle(), &config)?;
    if let Some(script) = probe_script(std::env::var(PROBE_VARIABLE).ok().as_deref()) {
        builder = builder.initialization_script(&script);
    }
    let window = builder.build()?;

    let handle = app.handle().clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::CloseRequested { .. }) {
            save(&handle);
        }
    });

    thread::spawn(move || {
        thread::sleep(SHOW_AFTER);
        if window.is_visible().is_ok_and(|visible| !visible) {
            eprintln!("The page didn't show the window; showing it.");
            let _ = window.show();
        }
    });

    Ok(())
}

/// The script that tells the page to run its measurements and where to
/// report them, when `variable` (the value of `PHYLE_PROBE`) is a port.
pub fn probe_script(variable: Option<&str>) -> Option<String> {
    let port: u16 = variable?.trim().parse().ok()?;
    Some(format!("window.__PHYLE_PROBE__ = {port};"))
}

/// `config` opening `ui`'s page, at `size` when one was saved.
fn configured(mut config: WindowConfig, ui: Ui, size: Option<WindowSize>) -> WindowConfig {
    config.url = WebviewUrl::App(ui.page().into());
    if let Some(size) = size {
        config.width = size.width;
        config.height = size.height;
    }
    config
}

/// Saves the main window's size, in logical pixels.
pub fn save<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };

    if let Some(store) = app.try_state::<Db>() {
        store_size(&window, &store);
    }
}

fn store_size<R: Runtime>(window: &WebviewWindow<R>, store: &Db) {
    let Ok(size) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);

    if !scale.is_finite() || scale <= 0.0 {
        return;
    }

    let size = size.to_logical::<f64>(scale);
    let _ = store.save_window_size(WindowSize::now(size.width, size.height));
}

#[cfg(test)]
mod tests;
