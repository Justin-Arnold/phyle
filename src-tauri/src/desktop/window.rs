//! The main window's size: restored at start, saved on close and on quit.

use tauri::{App, AppHandle, LogicalSize, Manager, Runtime, WebviewWindow, WindowEvent};

use crate::db::{Db, WindowSize};

const MAIN_WINDOW: &str = "main";

/// Sizes the main window as it was last saved, and saves its size when it
/// closes.
pub fn restore<R: Runtime>(app: &App<R>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };

    if let Some(store) = app.try_state::<Db>() {
        if let Ok(Some(size)) = store.window_size() {
            let _ = window.set_size(LogicalSize::new(size.width, size.height));
        }
    }

    let app = app.handle().clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::CloseRequested { .. }) {
            save(&app);
        }
    });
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
