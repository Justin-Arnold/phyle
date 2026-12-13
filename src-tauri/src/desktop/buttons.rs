//! The desktop's window-button layout: which of close, minimize and maximize
//! its apps show, and on which side. GTK reads it from the desktop's settings
//! (GNOME's `button-layout`, through GSettings or the settings portal) as
//! `gtk-decoration-layout`, a string such as `appmenu:close`, so Phyle shows
//! the same buttons as the desktop's other apps. The UI parses the string.
//!
//! GTK may only be used on the main thread, so these run there: the command
//! is synchronous, which Tauri runs on the main thread, and [`watch`] is
//! called from the app's setup.

use gtk::prelude::GtkSettingsExt;
use serde::Serialize;
use tauri::{AppHandle, Runtime};

use crate::events;

/// The payload of [`events::BUTTON_LAYOUT_CHANGED`]: the desktop's new
/// layout, if it has one.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ButtonLayoutChanged {
    pub layout: Option<String>,
}

/// The desktop's layout, or `None` when GTK has none. Main thread only.
pub fn current() -> Option<String> {
    gtk::Settings::default()?
        .gtk_decoration_layout()
        .map(String::from)
}

/// Tells the UI whenever the desktop's layout changes. Main thread only.
pub fn watch<R: Runtime>(app: AppHandle<R>) {
    let Some(settings) = gtk::Settings::default() else {
        return;
    };

    settings.connect_gtk_decoration_layout_notify(move |settings| {
        let layout = settings.gtk_decoration_layout().map(String::from);
        events::emit(&app, ButtonLayoutChanged { layout });
    });
}
