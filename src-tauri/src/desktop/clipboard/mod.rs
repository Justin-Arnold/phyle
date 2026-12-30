//! The system clipboard's files: putting local paths on it to copy or cut,
//! and reading what another file manager put there. GTK needs the main
//! thread, so the work is sent there.

mod formats;
mod selection;

use serde::{Deserialize, Serialize};
use std::sync::mpsc;
use tauri::AppHandle;

use crate::error::{Error, ErrorKind, Result};
use crate::location::Location;

/// Whether the files on the clipboard are to be copied or moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "lowercase")]
// The bindings call it `ClipboardMode`; JSON never carries a type's own name.
#[serde(rename = "ClipboardMode")]
pub enum Mode {
    Copy,
    Move,
}

impl Mode {
    /// The UI's mode: `copy`, or `move` (also `cut`).
    fn parse(mode: &str) -> Result<Self> {
        match mode {
            "copy" => Ok(Self::Copy),
            "move" | "cut" => Ok(Self::Move),
            other => Err(Error::new(
                ErrorKind::InvalidInput,
                format!("Unsupported file clipboard mode: {other}"),
            )),
        }
    }
}

/// Files to put on the clipboard, as the UI sends them.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardRequest {
    pub mode: String,
    pub paths: Vec<String>,
}

/// Files found on the clipboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardFiles {
    pub mode: Mode,
    pub paths: Vec<String>,
}

/// Puts local paths on the system clipboard to copy or cut. False when
/// there was nothing to put.
pub async fn put_files(app: AppHandle, request: ClipboardRequest) -> Result<bool> {
    let mode = Mode::parse(&request.mode)?;
    let paths = local_paths(request.paths)?;

    if paths.is_empty() {
        return Ok(false);
    }

    on_main_thread(app, move || selection::write(mode, &paths)).await
}

/// The files on the system clipboard, if any, and whether they were cut.
pub async fn get_files(app: AppHandle) -> Result<Option<ClipboardFiles>> {
    on_main_thread(app, selection::read).await
}

/// Runs `task` on the app's main thread and waits for its result.
async fn on_main_thread<T, F>(app: AppHandle, task: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    let (sender, receiver) = mpsc::channel();

    app.run_on_main_thread(move || {
        let _ = sender.send(task());
    })
    .map_err(|error| {
        Error::new(
            ErrorKind::Clipboard,
            format!("Unable to access the system clipboard: {error}"),
        )
    })?;

    receiver.recv().map_err(|error| {
        Error::new(
            ErrorKind::Clipboard,
            format!("Unable to receive the system clipboard result: {error}"),
        )
    })?
}

/// Local paths with blank ones dropped, repeats kept. A remote item or an
/// archive entry is refused, and so is a remote path that names no remote.
fn local_paths(paths: Vec<String>) -> Result<Vec<String>> {
    let mut local = Vec::new();

    for path in &paths {
        let path = crate::paths::input(path);

        if path.is_empty() {
            continue;
        }

        if !matches!(Location::read(path)?, Location::Local(_)) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Only local filesystem paths can be written to the system file clipboard.",
            )
            .at(path));
        }

        local.push(path.to_string());
    }

    Ok(local)
}

#[cfg(test)]
mod tests;
