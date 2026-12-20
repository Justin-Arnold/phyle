//! The main window: built at start from its config with the interface's
//! page and the size last saved, and its size saved on close and on quit.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use tauri::utils::config::WindowConfig;
use tauri::{
    App, AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

use super::{QuitAsked, QuitGate};
use crate::db::{Db, WindowSize};
use crate::events;
use crate::jobs::queue::Queue;

pub const MAIN_WINDOW: &str = "main";

/// A local port the interface's measurement run reports to. When it's set, the
/// page starts the run by itself and posts the results there.
const PROBE_VARIABLE: &str = "PHYLE_PROBE";

/// How long the page has to show the window itself before it is shown
/// anyway, so a page that fails to load never leaves an invisible window.
const SHOW_AFTER: Duration = Duration::from_secs(4);

/// The page the window loads, relative to the app's root.
const PAGE: &str = "ui/index.html";

/// How many times the page is reloaded after its process stops, within
/// [`RELOAD_WINDOW`], before Phyle gives up and says so.
const RELOADS: usize = 3;
const RELOAD_WINDOW: Duration = Duration::from_secs(60);

/// How many jobs a close would stop, when it asks first: `None` lets the
/// window close.
fn asks_first<R: Runtime>(app: &AppHandle<R>) -> Option<QuitAsked> {
    let running = app
        .try_state::<Queue>()
        .map_or(0, |queue| queue.active_count());
    let commands = app
        .try_state::<crate::launch::capture::Captures>()
        .map_or(0, |runs| runs.active());
    app.try_state::<QuitGate>()?.on_close(running + commands)?;
    Some(QuitAsked {
        running: u32::try_from(running).unwrap_or(u32::MAX),
        commands: u32::try_from(commands).unwrap_or(u32::MAX),
    })
}

/// Builds the main window from its config in `tauri.conf.json`, loading the
/// interface's page at the size last saved, and saves its size when it
/// closes. If the page hasn't shown the window after a few seconds, it's
/// shown anyway.
pub fn open<R: Runtime>(app: &App<R>) -> tauri::Result<()> {
    let saved_size = app
        .try_state::<Db>()
        .and_then(|store| store.window_size().ok().flatten());

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == MAIN_WINDOW)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    let config = configured(config, saved_size);

    let mut builder = WebviewWindowBuilder::from_config(app.handle(), &config)?;
    if crate::identity::DISK {
        builder = builder
            .title("Phyle Disk")
            .initialization_script("window.__PHYLE_DISK__ = true;");
    }
    if let Some(script) = probe_script(std::env::var(PROBE_VARIABLE).ok().as_deref()) {
        builder = builder.initialization_script(&script);
    }
    let window = builder.build()?;
    reload_when_lost(&window, app.try_state::<Db>().map(|store| store.log_file()));

    let handle = app.handle().clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            if let Some(question) = asks_first(&handle) {
                api.prevent_close();
                events::emit(&handle, question);
                return;
            }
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

/// Reloads the page when WebKit's process for it stops, so the window isn't
/// left blank, and writes down why. A page that keeps stopping gets a note.
#[cfg(target_os = "linux")]
fn reload_when_lost<R: Runtime>(window: &WebviewWindow<R>, log: Option<PathBuf>) {
    let _ = window.with_webview(move |webview| {
        use std::cell::RefCell;
        use webkit2gtk::{WebProcessTerminationReason, WebViewExt};

        let reloads = RefCell::new(Reloads::default());
        webview
            .inner()
            .connect_web_process_terminated(move |view, reason| {
                let why = match reason {
                    WebProcessTerminationReason::Crashed => "it crashed",
                    WebProcessTerminationReason::ExceededMemoryLimit => {
                        "it went over WebKit's memory limit"
                    }
                    // Phyle never ends it itself, so this is the app closing.
                    WebProcessTerminationReason::TerminatedByApi => return,
                    _ => "for a reason WebKit didn't give",
                };
                if reloads.borrow_mut().allow(Instant::now()) {
                    let text = format!("The window's page stopped ({why}). Reloading it.");
                    super::log::note(log.as_deref(), &text);
                    view.reload();
                } else {
                    let text =
                        format!("The window's page stopped again ({why}). Not reloading it.");
                    super::log::note(log.as_deref(), &text);
                    view.load_html(&gave_up_page(log.as_deref()), None);
                }
            });
    });
}

#[cfg(not(target_os = "linux"))]
fn reload_when_lost<R: Runtime>(_window: &WebviewWindow<R>, _log: Option<PathBuf>) {}

/// When the page last stopped, to tell a page that keeps stopping.
#[derive(Default)]
struct Reloads {
    times: VecDeque<Instant>,
}

impl Reloads {
    /// Whether the page may be reloaded `now`: fewer than [`RELOADS`] times
    /// within the last [`RELOAD_WINDOW`].
    fn allow(&mut self, now: Instant) -> bool {
        while self
            .times
            .front()
            .is_some_and(|time| now.duration_since(*time) >= RELOAD_WINDOW)
        {
            self.times.pop_front();
        }
        if self.times.len() >= RELOADS {
            return false;
        }
        self.times.push_back(now);
        true
    }
}

/// What the window shows once it's stopped too often to reload.
fn gave_up_page(log: Option<&std::path::Path>) -> String {
    let log = log.map_or_else(String::new, |file| {
        let file = file.display().to_string();
        let file = file.replace('&', "&amp;").replace('<', "&lt;");
        format!(" What happened is in <code>{file}</code>.")
    });
    format!(
        "<body style=\"font: 14px sans-serif; padding: 2em; color: #ccc; background: #222\">\
         <p>Phyle's window stopped {RELOADS} times in a minute, so it wasn't reloaded \
         again. Close Phyle and start it again.{log}</p></body>"
    )
}

/// Brings the main window to the front, as asked by another Phyle started
/// on the same data folder. `token` is that process's activation token,
/// which a Wayland compositor wants before it moves focus.
pub fn bring_forward<R: Runtime>(app: &AppHandle<R>, token: Option<String>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();

    #[cfg(target_os = "linux")]
    if let Ok(gtk_window) = window.gtk_window() {
        use gtk::prelude::GtkWindowExt;
        if let Some(token) = token.as_deref() {
            gtk_window.set_startup_id(token);
        }
        gtk_window.present();
        return;
    }
    let _ = token;
    let _ = window.set_focus();
}

/// The script that tells the page to run its measurements and where to
/// report them, when `variable` (the value of `PHYLE_PROBE`) is a port.
pub fn probe_script(variable: Option<&str>) -> Option<String> {
    let port: u16 = variable?.trim().parse().ok()?;
    Some(format!("window.__PHYLE_PROBE__ = {port};"))
}

/// `config` opening the interface's page, at `size` when one was saved.
fn configured(mut config: WindowConfig, size: Option<WindowSize>) -> WindowConfig {
    config.url = WebviewUrl::App(PAGE.into());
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
