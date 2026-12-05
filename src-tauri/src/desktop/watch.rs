//! Watching the folders open in tabs, and telling the UI when one changes.
//! Changes are gathered for a moment, so a burst of them is one event per
//! folder.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::error::{Error, ErrorKind, Result};
use crate::events;
use crate::jobs;
use crate::location::Location;
use crate::paths;

use super::worker::LazyWorker;

/// How long changes are gathered before the UI hears of them.
const GATHER: Duration = Duration::from_millis(220);

/// The app's folder watching: one worker thread, started on first use.
#[derive(Default)]
pub struct FolderWatch {
    worker: LazyWorker<Command>,
}

/// The payload of [`events::WATCH_CHANGED`].
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderChanged {
    path: String,
}

/// What the worker is told.
enum Command {
    /// Watch exactly these folders.
    Set(Vec<PathBuf>),
    /// Something happened at these paths, or somewhere when there are none.
    Changed(Vec<PathBuf>),
}

impl FolderWatch {
    /// Watches exactly the local folders in `paths`, replacing the folders
    /// watched before, and returns them as watched. Remote, archive, missing
    /// and non-folder paths are skipped.
    pub async fn set(&self, app: AppHandle, paths: Vec<String>) -> Result<Vec<String>> {
        let folders = jobs::blocking_as("Directory watch setup failed", None, move || {
            watchable(paths)
        })
        .await?;
        let watched = folders
            .iter()
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();

        self.worker.send(
            Command::Set(folders),
            "Directory watching is unavailable",
            |sender, receiver| {
                let watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
                    if let Ok(event) = result {
                        if is_change(&event) {
                            let _ = sender.send(Command::Changed(event.paths));
                        }
                    }
                })
                .map_err(|error| {
                    Error::new(
                        ErrorKind::Watch,
                        format!("Directory watching is unavailable: {error}"),
                    )
                })?;
                let app = app.clone();

                thread::spawn(move || run(app, receiver, watcher));
                Ok(())
            },
        )?;

        Ok(watched)
    }
}

/// The existing local folders among `paths`, trimmed, `~` expanded and each
/// once, in order.
fn watchable(paths: Vec<String>) -> Result<Vec<PathBuf>> {
    let mut folders = Vec::new();
    let mut seen = HashSet::new();

    for path in &paths {
        let path = path.trim();

        if path.is_empty() || Location::has_remote_scheme(path) || Location::is_archive(path) {
            continue;
        }

        let folder = paths::expand(path)?;

        if std::fs::metadata(&folder).is_ok_and(|metadata| metadata.is_dir())
            && seen.insert(folder.clone())
        {
            folders.push(folder);
        }
    }

    Ok(folders)
}

/// The worker: keeps the watcher on the folders it is told, and announces
/// a changed folder once its changes have been gathered.
fn run(app: AppHandle, commands: Receiver<Command>, mut watcher: RecommendedWatcher) {
    let mut watched = HashSet::<PathBuf>::new();
    let mut changed = HashSet::<PathBuf>::new();
    let mut announce_at: Option<Instant> = None;

    loop {
        let command = match announce_at {
            None => match commands.recv() {
                Ok(command) => Some(command),
                Err(_) => break,
            },
            Some(at) => match at.saturating_duration_since(Instant::now()) {
                wait if wait.is_zero() => None,
                wait => match commands.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
            },
        };

        match command {
            Some(Command::Set(folders)) => {
                rewatch(&mut watcher, &mut watched, folders);
                changed.retain(|folder| watched.contains(folder));

                if changed.is_empty() {
                    announce_at = None;
                }
            }
            Some(Command::Changed(paths)) => {
                changed.extend(affected(&paths, &watched));

                if !changed.is_empty() {
                    announce_at = Some(Instant::now() + GATHER);
                }
            }
            None => {}
        }

        if announce_at.is_some_and(|at| Instant::now() >= at) {
            for folder in changed.drain() {
                let _ = app.emit(
                    events::WATCH_CHANGED,
                    FolderChanged {
                        path: folder.to_string_lossy().into_owned(),
                    },
                );
            }
            announce_at = None;
        }
    }
}

/// Points the watcher at `folders`: stops watching the others, starts on
/// the new ones. `watched` ends up holding the folders actually watched.
fn rewatch(
    watcher: &mut RecommendedWatcher,
    watched: &mut HashSet<PathBuf>,
    folders: Vec<PathBuf>,
) {
    let wanted = folders.into_iter().collect::<HashSet<_>>();

    for folder in watched.difference(&wanted) {
        let _ = watcher.unwatch(folder);
    }

    let mut now_watched = watched
        .intersection(&wanted)
        .cloned()
        .collect::<HashSet<_>>();

    for folder in wanted.difference(watched) {
        if watcher.watch(folder, RecursiveMode::NonRecursive).is_ok() {
            now_watched.insert(folder.clone());
        }
    }

    *watched = now_watched;
}

/// The watched folders a change at `paths` concerns: each folder that is
/// one of the paths or holds one, at any depth. A change without paths
/// concerns every folder.
fn affected(paths: &[PathBuf], watched: &HashSet<PathBuf>) -> Vec<PathBuf> {
    if paths.is_empty() {
        return watched.iter().cloned().collect();
    }

    watched
        .iter()
        .filter(|folder| paths.iter().any(|path| path.starts_with(folder)))
        .cloned()
        .collect()
}

/// Creating, changing and removing count; reading and other events don't.
fn is_change(event: &Event) -> bool {
    matches!(
        event.kind,
        EventKind::Any | EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    )
}

#[cfg(test)]
mod tests;
