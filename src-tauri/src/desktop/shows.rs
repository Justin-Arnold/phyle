//! Folders other apps ask Phyle to show: a folder or file given to `phyle`,
//! one another Phyle hands on, or one asked for over D-Bus. Each waits here
//! until the window takes it, so one asked for while the window is still
//! starting isn't lost.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::events;

/// A folder to show in a tab, with the item to put the cursor on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct Show {
    pub folder: String,
    pub item: Option<String>,
}

impl Show {
    /// The folder at `path` itself.
    pub fn folder(path: &Path) -> Option<Self> {
        Some(Self {
            folder: path.to_str()?.to_string(),
            item: None,
        })
    }

    /// The folder `path` is in, with the cursor on it. The root has no
    /// folder above it, so it's shown itself.
    pub fn item(path: &Path) -> Option<Self> {
        match path.parent() {
            Some(parent) => Some(Self {
                folder: parent.to_str()?.to_string(),
                item: Some(path.to_str()?.to_string()),
            }),
            None => Self::folder(path),
        }
    }

    /// A folder given to `phyle` is shown itself, and anything else in its
    /// folder. Nothing for a path that isn't there.
    pub fn given(path: &Path) -> Option<Self> {
        if path.metadata().ok()?.is_dir() {
            Self::folder(path)
        } else {
            Self::item(path)
        }
    }
}

/// The payload of [`crate::events::SHOW_ASKED`]: shows are waiting for the
/// window to take them.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ShowAsked;

/// The shows waiting for the window, oldest first.
#[derive(Debug, Default)]
pub struct Shows(Mutex<Vec<Show>>);

impl Shows {
    pub fn add(&self, shows: impl IntoIterator<Item = Show>) {
        if let Ok(mut waiting) = self.0.lock() {
            waiting.extend(shows);
        }
    }

    /// The shows waiting, which no longer are.
    pub fn take(&self) -> Vec<Show> {
        self.0
            .lock()
            .map(|mut waiting| std::mem::take(&mut *waiting))
            .unwrap_or_default()
    }
}

/// The path an argument or a URI names: a `file://` URI, or a path, taken
/// from `cwd` when it's relative. Nothing for a URI of another kind, or an
/// option.
pub fn path_of(arg: &OsStr, cwd: &Path) -> Option<PathBuf> {
    if let Some(text) = arg.to_str() {
        if text.starts_with('-') {
            return None;
        }
        if let Some((scheme, _)) = text.split_once("://") {
            return scheme
                .eq_ignore_ascii_case("file")
                .then(|| url::Url::parse(text).ok()?.to_file_path().ok())
                .flatten();
        }
    }
    if arg.is_empty() {
        return None;
    }
    Some(cwd.join(arg))
}

/// The paths the arguments after the program's name name.
pub fn given_paths(args: impl IntoIterator<Item = std::ffi::OsString>) -> Vec<PathBuf> {
    let Ok(cwd) = std::env::current_dir() else {
        return Vec::new();
    };
    args.into_iter()
        .filter_map(|arg| path_of(&arg, &cwd))
        .collect()
}

/// Queues `shows` for the window and tells it, then brings the window
/// forward with the activation token the asker gave.
pub fn deliver<R: Runtime>(app: &AppHandle<R>, shows: Vec<Show>, token: Option<String>) {
    if !shows.is_empty() {
        if let Some(waiting) = app.try_state::<Shows>() {
            waiting.add(shows);
        }
        events::emit(app, ShowAsked);
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || super::window::bring_forward(&handle, token));
}

#[cfg(test)]
mod tests;
