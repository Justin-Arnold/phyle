//! Keeping remote files opened locally in step with their remote: each
//! downloaded copy is watched for twelve hours, and uploaded back a moment
//! after it changes, with failed uploads retried. When its watch ends the
//! copy is removed, unless it holds changes that never went up; those stay
//! until the next start (see [`crate::opened`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::copier::Symlinks;
use crate::desktop::worker::LazyWorker;
use crate::events;
use crate::opened;
use crate::remote::{RemoteRef, Remotes};

/// How long a copy must stay unchanged before it is uploaded.
const SETTLE: Duration = Duration::from_secs(2);
/// How long to wait before uploading the same failed contents again.
const RETRY: Duration = Duration::from_secs(30);
/// How long a copy is watched after it was opened.
const LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
/// How often the worker wakes while it has copies to watch.
const WAKE: Duration = Duration::from_millis(500);
/// How often every copy is checked for changes events missed.
const RESCAN: Duration = Duration::from_secs(5);

/// The app's edit sync: one worker thread, started when the first remote
/// file is opened.
#[derive(Default)]
pub struct EditSync {
    worker: LazyWorker<Command>,
}

/// A downloaded copy and the remote file it came from.
#[derive(Clone)]
pub struct Target {
    pub copy: PathBuf,
    pub remote: RemoteRef,
}

impl Target {
    /// How the remote file is named to the UI.
    fn remote_uri(&self) -> String {
        self.remote.uri()
    }
}

/// What the worker is told.
enum Command {
    Watch(Vec<Tracked>),
    /// Something happened at these paths.
    Changed(Vec<PathBuf>),
    /// Something happened, the watcher couldn't say where.
    AllChanged,
    /// Stop watching the copies from the remote with this id: it points
    /// somewhere else now, or is gone.
    Forget(String),
}

/// What happened to one remote file's local copy: `message` is the error
/// when saving it back failed.
#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    path: String,
    local_path: String,
    message: Option<String>,
}

/// The payload of [`events::EDIT_SYNC_DONE`].
#[derive(Clone, Serialize, specta::Type)]
pub struct EditSyncDone(SyncReport);

/// The payload of [`events::EDIT_SYNC_FAILED`].
#[derive(Clone, Serialize, specta::Type)]
pub struct EditSyncFailed(SyncReport);

impl EditSync {
    /// Starts watching `targets`. Watching is best-effort: if the worker
    /// can't be reached the copies just aren't synced.
    pub fn watch(&self, app: &AppHandle, targets: Vec<Target>) {
        if targets.is_empty() {
            return;
        }

        let _ = self.worker.send(
            Command::Watch(baseline(targets)),
            "Remote edit sync is unavailable",
            |sender, receiver| {
                let app = app.clone();
                thread::spawn(move || run(app, receiver, sender));
                Ok(())
            },
        );
    }

    /// Stops watching the copies opened from the remote `id`, so a save
    /// never goes to a server they didn't come from.
    pub fn forget_remote(&self, id: &str) {
        self.worker.send_if_running(Command::Forget(id.to_string()));
    }
}

fn baseline(targets: Vec<Target>) -> Vec<Tracked> {
    let now = Instant::now();
    targets
        .into_iter()
        .filter_map(|target| {
            let stamp = Stamp::of(&target.copy)?;
            Some(Tracked::new(target, stamp, now))
        })
        .collect()
}

/// The worker: takes commands, rescans now and then, drops expired copies
/// and uploads the copies that are due, and stops once it watches nothing.
/// Holding `sender` keeps its channel open for as long as it runs; the
/// watcher reports through a clone.
fn run(app: AppHandle, commands: Receiver<Command>, sender: Sender<Command>) {
    let events = sender.clone();
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        let Ok(event) = result else {
            return;
        };

        if is_change(&event) {
            let _ = events.send(if event.paths.is_empty() {
                Command::AllChanged
            } else {
                Command::Changed(event.paths)
            });
        }
    })
    .ok();
    let mut tracker = Tracker::default();
    let mut next_rescan = Instant::now() + RESCAN;

    loop {
        let command = if tracker.by_path.is_empty() {
            match app.state::<EditSync>().worker.retire(&commands) {
                Some(command) => Some(command),
                None => break,
            }
        } else {
            match commands.recv_timeout(WAKE) {
                Ok(command) => Some(command),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        };

        if let Some(command) = command {
            tracker.apply(command, watcher.as_mut());
        }

        let now = Instant::now();

        if now >= next_rescan {
            tracker.rescan(now);
            next_rescan = now + RESCAN;
        }

        tracker.prune(watcher.as_mut(), now);

        for tracked in tracker
            .by_path
            .values_mut()
            .filter(|tracked| tracked.is_due(now))
        {
            tauri::async_runtime::block_on(tracked.sync(&app, now));
        }
    }
}

/// Every event but a read counts as a change.
fn is_change(event: &Event) -> bool {
    !matches!(event.kind, EventKind::Access(_))
}

/// A file's size and modification time, which change when it is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    bytes: u64,
    secs: u64,
    nanos: u32,
}

impl Stamp {
    /// The stamp of the regular file at `path`.
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;

        if !metadata.is_file() {
            return None;
        }

        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;

        Some(Self {
            bytes: metadata.len(),
            secs: modified.as_secs(),
            nanos: modified.subsec_nanos(),
        })
    }
}

/// One watched copy.
#[derive(Clone)]
struct Tracked {
    target: Target,
    /// The stamp when last looked at.
    seen: Option<Stamp>,
    /// The stamp of the contents last uploaded, or downloaded.
    synced: Option<Stamp>,
    /// The stamp of the contents whose upload last failed.
    failed: Option<Stamp>,
    last_attempt: Option<Instant>,
    /// No upload before this.
    retry_at: Option<Instant>,
    /// When a change was last noticed; `None` while nothing waits to go up.
    changed_at: Option<Instant>,
    ends_at: Instant,
}

impl Tracked {
    fn new(target: Target, stamp: Stamp, now: Instant) -> Self {
        Self {
            target,
            seen: Some(stamp),
            synced: Some(stamp),
            failed: None,
            last_attempt: None,
            retry_at: None,
            changed_at: None,
            ends_at: now + LIFETIME,
        }
    }

    /// Removes the copy, unless it holds changes that never went up.
    fn close(&self) {
        match Stamp::of(&self.target.copy) {
            Some(stamp) if Some(stamp) != self.synced => {}
            _ => opened::discard(&self.target.copy),
        }
    }

    /// Notes a change at `now`, which also lifts a wait for a retry.
    fn touch(&mut self, now: Instant) {
        self.changed_at = Some(now);
        self.retry_at = None;
    }

    /// Changed, past any retry wait, and settled.
    fn is_due(&self, now: Instant) -> bool {
        self.changed_at.is_some_and(|changed_at| {
            self.retry_at.is_none_or(|retry_at| now >= retry_at)
                && now.duration_since(changed_at) >= SETTLE
        })
    }

    /// Uploads the copy unless its contents are already up, or failed less
    /// than [`RETRY`] ago, and tells the UI how it went.
    async fn sync(&mut self, app: &AppHandle, now: Instant) {
        let Some(stamp) = Stamp::of(&self.target.copy) else {
            self.seen = None;
            self.changed_at = None;
            self.retry_at = None;
            return;
        };

        self.seen = Some(stamp);

        if Some(stamp) == self.synced {
            self.changed_at = None;
            self.retry_at = None;
            return;
        }

        if Some(stamp) == self.failed {
            if let Some(last_attempt) = self.last_attempt {
                if now.duration_since(last_attempt) < RETRY {
                    self.retry_at = Some(last_attempt + RETRY);
                    return;
                }
            }
        }

        self.last_attempt = Some(now);
        self.retry_at = None;
        let uploaded = app
            .state::<Remotes>()
            .upload(
                &self.target.copy,
                self.target.remote.clone(),
                true,
                Symlinks::Preserve,
            )
            .await;
        let mut report = SyncReport {
            path: self.target.remote_uri(),
            local_path: self.target.copy.to_string_lossy().into_owned(),
            message: None,
        };

        match uploaded {
            Ok(()) => {
                self.synced = Some(stamp);
                self.failed = None;
                self.changed_at = None;
                self.retry_at = None;
                events::emit(app, EditSyncDone(report));
            }
            Err(error) => {
                self.failed = Some(stamp);
                self.changed_at = Some(now);
                self.retry_at = Some(now + RETRY);
                report.message = Some(error.message.clone());
                events::emit(app, EditSyncFailed(report));
                eprintln!("Unable to sync remote edit: {}", error.message);
            }
        }
    }
}

/// The worker's copies by local path, and the folders the watcher watches
/// for them.
#[derive(Default)]
struct Tracker {
    by_path: HashMap<PathBuf, Tracked>,
    folders: HashSet<PathBuf>,
}

impl Tracker {
    fn apply(&mut self, command: Command, watcher: Option<&mut RecommendedWatcher>) {
        match command {
            Command::Watch(targets) => self.add(targets, watcher),
            Command::Changed(paths) => self.touch(&paths),
            Command::AllChanged => self.touch_all(),
            Command::Forget(id) => self.end(|tracked| tracked.target.remote.remote == id),
        }
    }

    /// Starts watching each target whose copy is a file, and its folder.
    fn add(&mut self, targets: Vec<Tracked>, mut watcher: Option<&mut RecommendedWatcher>) {
        for tracked in targets {
            let target = &tracked.target;

            if let Some(folder) = target.copy.parent().map(Path::to_path_buf) {
                if self.folders.insert(folder.clone()) {
                    if let Some(watcher) = watcher.as_deref_mut() {
                        let _ = watcher.watch(&folder, RecursiveMode::NonRecursive);
                    }
                }
            }

            self.by_path.insert(target.copy.clone(), tracked);
        }
    }

    /// Stops watching the copies `ended` picks, and closes them.
    fn end(&mut self, ended: impl Fn(&Tracked) -> bool) {
        self.by_path.retain(|_, tracked| {
            let done = ended(tracked);
            if done {
                tracked.close();
            }
            !done
        });
    }

    /// Ends expired copies, and stops watching folders no copy is in.
    fn prune(&mut self, watcher: Option<&mut RecommendedWatcher>, now: Instant) {
        self.end(|tracked| tracked.ends_at <= now);

        let needed = self
            .by_path
            .keys()
            .filter_map(|path| path.parent().map(Path::to_path_buf))
            .collect::<HashSet<_>>();

        if let Some(watcher) = watcher {
            for folder in self.folders.difference(&needed) {
                let _ = watcher.unwatch(folder);
            }
        }

        self.folders = needed;
    }

    /// Touches the copy at each path, or else every copy the path is inside
    /// of or holds.
    fn touch(&mut self, paths: &[PathBuf]) {
        let now = Instant::now();

        for path in paths {
            if let Some(tracked) = self.by_path.get_mut(path) {
                tracked.touch(now);
                continue;
            }

            for (local_path, tracked) in &mut self.by_path {
                if path.starts_with(local_path) || local_path.starts_with(path) {
                    tracked.touch(now);
                }
            }
        }
    }

    fn touch_all(&mut self) {
        let now = Instant::now();

        for tracked in self.by_path.values_mut() {
            tracked.touch(now);
        }
    }

    /// Touches each copy whose stamp changed since it was last seen; a
    /// copy that is gone is just noted as unseen.
    fn rescan(&mut self, now: Instant) {
        for tracked in self.by_path.values_mut() {
            let Some(stamp) = Stamp::of(&tracked.target.copy) else {
                tracked.seen = None;
                continue;
            };

            if Some(stamp) != tracked.seen {
                tracked.seen = Some(stamp);
                tracked.touch(now);
            }
        }
    }
}

#[cfg(test)]
mod tests;
