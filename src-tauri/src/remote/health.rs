//! Remote health: how each saved remote's connection last stood, when each
//! is due a check, and the monitor that checks them.
//!
//! A remote in use (an open tab shows it, or an unfinished job works on it)
//! is checked every minute, any other every five. After a failed check the
//! wait backs off through 2, 4, 8 and 15 minutes, and a remote that needs a
//! sign-in or a server key trusted waits for the user. Real use counts too:
//! every provider [`Remotes`] hands out records the outcome of its calls
//! (see [`super::recorded`]), so a failed listing shows at once.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::stream::FuturesUnordered;
use futures::StreamExt;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::sync::Notify;
use tokio::time::{sleep_until, Instant};

use super::{RemoteConfig, Remotes};
use crate::db::Db;
use crate::error::{Error, ErrorKind};
use crate::jobs::Queue;
use crate::model::{RemoteHealth, RemoteStatus};
use crate::provider::prompt::quietly;
use crate::provider::registry::{self, SWEEP_EVERY};
use crate::provider::smb::is_smb_scheme;
use crate::provider::Role;

/// How often a remote in use is checked.
pub const IN_USE_EVERY: Duration = Duration::from_secs(60);
/// How often any other remote is checked.
pub const IDLE_EVERY: Duration = Duration::from_secs(5 * 60);
/// The wait after a first failed check; it doubles with each failure after.
pub const FIRST_BACKOFF: Duration = Duration::from_secs(2 * 60);
/// The longest wait after failed checks.
pub const MOST_BACKOFF: Duration = Duration::from_secs(15 * 60);

impl RemoteStatus {
    /// What a failure says about the remote's connection, judged by its kind
    /// alone. Anything else, such as one file that can't be read, says
    /// nothing about the connection.
    pub fn of_error(error: &Error) -> Option<Self> {
        match error.kind {
            ErrorKind::RemoteLoginRefused | ErrorKind::RemoteSignInNeeded => {
                Some(Self::AuthRequired)
            }
            ErrorKind::RemoteUnreachable => Some(Self::Offline),
            ErrorKind::RemoteHostKeyUnknown => Some(Self::Untrusted),
            ErrorKind::RemoteHostKeyChanged => Some(Self::Error),
            _ => None,
        }
    }

    /// What a failed connection check says. A check only touches the
    /// remote's top, so a refusal there is read as a sign-in refused even
    /// when a service words it loosely.
    pub fn of_check(error: &Error) -> Self {
        if let Some(status) = Self::of_error(error) {
            return status;
        }
        let text = format!("{} {}", error.kind, error.message).to_ascii_lowercase();
        if ["auth", "credential", "password", "denied"]
            .iter()
            .any(|word| text.contains(word))
        {
            Self::AuthRequired
        } else {
            Self::Error
        }
    }

    /// Whether the remote waits for the user rather than being checked again
    /// on its own.
    fn waits_for_user(self) -> bool {
        matches!(self, Self::AuthRequired | Self::Untrusted)
    }

    /// Whether a check that ended this way failed, which backs off.
    fn is_failure(self) -> bool {
        matches!(self, Self::Offline | Self::Error)
    }
}

/// Called with a remote's id and its health each time the health changes.
type Emit = Box<dyn Fn(&str, &RemoteHealth) + Send + Sync>;

/// Every registered remote's health and its place in the schedule.
pub struct Health {
    book: Mutex<HashMap<String, Entry>>,
    wake: Notify,
    emit: OnceLock<Emit>,
    /// When the book was made: the time unchecked remotes are due.
    born: Instant,
}

#[derive(Debug, Clone, Default)]
struct Entry {
    health: RemoteHealth,
    /// When it was last checked or used.
    at: Option<Instant>,
    /// Failed checks in a row.
    failures: u32,
    /// Whether a check is running.
    checking: bool,
}

impl Default for Health {
    fn default() -> Self {
        Self {
            book: Mutex::default(),
            wake: Notify::new(),
            emit: OnceLock::new(),
            born: Instant::now(),
        }
    }
}

impl std::fmt::Debug for Health {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Health")
            .field("book", &*self.book())
            .finish()
    }
}

impl Health {
    /// Sends each change of a remote's health to `emit`, from now on.
    pub fn on_change(&self, emit: impl Fn(&str, &RemoteHealth) + Send + Sync + 'static) {
        let _ = self.emit.set(Box::new(emit));
    }

    /// Starts keeping `id`'s health, unchecked, if it isn't kept already.
    pub fn add(&self, id: &str) {
        self.book().entry(id.to_string()).or_default();
        self.wake();
    }

    pub fn remove(&self, id: &str) {
        self.book().remove(id);
    }

    /// The remote's health; unknown for one that isn't kept.
    pub fn get(&self, id: &str) -> RemoteHealth {
        self.book()
            .get(id)
            .map(|entry| entry.health.clone())
            .unwrap_or_default()
    }

    /// Marks a check of `id` as running, so it isn't due again until it
    /// ends. A check the user asked for shows as Checking; one the schedule
    /// runs changes nothing that shows.
    pub fn begin(&self, id: &str, shown: bool) {
        let mut book = self.book();
        let Some(entry) = book.get_mut(id) else {
            return;
        };
        entry.checking = true;
        if shown {
            let health = RemoteHealth {
                status: RemoteStatus::Checking,
                message: None,
                checked_at: entry.health.checked_at,
            };
            self.replace(id, entry, health);
        }
    }

    /// Records how a check of `id` ended.
    ///
    /// - Offline and error count one more failure, which lengthens the wait.
    /// - Connected and idle clear the failures.
    /// - Needing a sign-in or a trusted key clears them too, and the remote
    ///   then waits for the user.
    /// - Unknown makes the remote unchecked, due at once.
    ///
    /// A remote no longer kept is ignored, so a check that ends after its
    /// remote was removed doesn't bring it back.
    pub fn record(&self, id: &str, status: RemoteStatus, message: Option<String>) {
        let mut book = self.book();
        let Some(entry) = book.get_mut(id) else {
            return;
        };
        entry.checking = false;
        self.settle(id, entry, status, message);
    }

    /// Records a call made over the remote's connection. One that worked
    /// shows the remote connected and counts as a check; one that failed
    /// moves its health only when the failure is about the connection.
    pub fn used(&self, id: &str, outcome: Result<(), &Error>) {
        let (status, message) = match outcome {
            Ok(()) => (RemoteStatus::Connected, None),
            Err(error) => match RemoteStatus::of_error(error) {
                Some(status) => (status, Some(error.message.clone())),
                None => return,
            },
        };
        let mut book = self.book();
        let Some(entry) = book.get_mut(id) else {
            return;
        };
        if status == RemoteStatus::Connected
            && entry.health.status == RemoteStatus::Connected
            && entry.failures == 0
        {
            // Already shown connected: only the schedule moves on.
            entry.at = Some(Instant::now());
            return;
        }
        self.settle(id, entry, status, message);
    }

    /// Wakes the monitor to look at the schedule again.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// The remotes due a check at `now`, the longest overdue first.
    pub fn due(&self, now: Instant, in_use: &HashSet<String>) -> Vec<String> {
        let book = self.book();
        let mut due: Vec<(Instant, &String)> = book
            .iter()
            .filter_map(|(id, entry)| {
                self.next_at(entry, in_use.contains(id))
                    .filter(|at| *at <= now)
                    .map(|at| (at, id))
            })
            .collect();
        due.sort();
        due.into_iter().map(|(_, id)| id.clone()).collect()
    }

    /// When the next remote comes due, which may be past; none when no
    /// remote will on its own.
    pub fn next_wake(&self, in_use: &HashSet<String>) -> Option<Instant> {
        self.book()
            .iter()
            .filter_map(|(id, entry)| self.next_at(entry, in_use.contains(id)))
            .min()
    }

    /// When `entry` is next due: never while a check of it runs or while it
    /// waits for the user, at once if it was never checked.
    fn next_at(&self, entry: &Entry, in_use: bool) -> Option<Instant> {
        if entry.checking || entry.health.status.waits_for_user() {
            return None;
        }
        let Some(at) = entry.at else {
            return Some(self.born);
        };
        if entry.failures > 0 {
            return Some(at + backoff(entry.failures));
        }
        Some(at + if in_use { IN_USE_EVERY } else { IDLE_EVERY })
    }

    fn settle(&self, id: &str, entry: &mut Entry, status: RemoteStatus, message: Option<String>) {
        match status {
            RemoteStatus::Unknown => {
                entry.at = None;
                entry.failures = 0;
            }
            RemoteStatus::Checking => {}
            status => {
                entry.at = Some(Instant::now());
                entry.failures = if status.is_failure() {
                    entry.failures.saturating_add(1)
                } else {
                    0
                };
            }
        }
        let health = RemoteHealth {
            status,
            message,
            checked_at: (status != RemoteStatus::Unknown).then(now_seconds),
        };
        self.replace(id, entry, health);
    }

    /// Puts `health` in place, and sends it on when what shows changed.
    fn replace(&self, id: &str, entry: &mut Entry, health: RemoteHealth) {
        let changed =
            entry.health.status != health.status || entry.health.message != health.message;
        entry.health = health;
        if changed {
            if let Some(emit) = self.emit.get() {
                emit(id, &entry.health);
            }
        }
    }

    fn book(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How long to wait after `failures` failed checks in a row: 2, 4, 8, then
/// 15 minutes.
pub fn backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    // Past five failures the doubling is far beyond the cap.
    let doublings = (failures - 1).min(5);
    (FIRST_BACKOFF * 2u32.pow(doublings)).min(MOST_BACKOFF)
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// What uses remotes besides open tabs, and their saved settings: what the
/// monitor needs from the rest of Phyle.
pub trait Users: Send + Sync {
    /// The remotes unfinished jobs work on.
    fn remotes_in_use(&self) -> HashSet<String>;

    /// The remote's settings as saved, read again: a keyring locked when
    /// Phyle started may have opened since.
    fn saved(&self, id: &str) -> Option<RemoteConfig>;
}

/// The payload of [`crate::events::REMOTE_HEALTH`]: a remote's health
/// changed.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHealthChanged {
    pub id: String,
    pub health: RemoteHealth,
}

/// [`Users`] as the app has them: the job queue and the database.
pub struct AppUsers(AppHandle);

impl AppUsers {
    pub fn new(app: AppHandle) -> Self {
        Self(app)
    }
}

impl Users for AppUsers {
    fn remotes_in_use(&self) -> HashSet<String> {
        self.0
            .try_state::<Queue>()
            .map(|queue| queue.remotes_in_use())
            .unwrap_or_default()
    }

    fn saved(&self, id: &str) -> Option<RemoteConfig> {
        self.0
            .try_state::<Db>()?
            .remote_configs()
            .ok()?
            .into_iter()
            .find(|config| config.id == id)
    }
}

impl Remotes {
    /// The remotes in use: shown in a tab, or worked on by an unfinished job.
    pub fn in_use(&self) -> HashSet<String> {
        let mut in_use = self.jobs_in_use();
        if let Ok(active) = self.active_ids.lock() {
            in_use.extend(active.iter().cloned());
        }
        in_use
    }

    /// The remotes unfinished jobs work on.
    pub(super) fn jobs_in_use(&self) -> HashSet<String> {
        self.users
            .get()
            .map(|users| users.remotes_in_use())
            .unwrap_or_default()
    }

    /// Checks remotes as they come due, and drops connections nothing has
    /// used for a while, until the app ends.
    pub async fn monitor(&self) {
        let mut running = FuturesUnordered::new();
        let mut sweep_at = Instant::now() + SWEEP_EVERY;
        loop {
            let in_use = self.in_use();
            let now = Instant::now();
            for id in self.health.due(now, &in_use) {
                self.health.begin(&id, false);
                running.push(self.check_and_reload(id));
            }
            if now >= sweep_at {
                self.sweep_connections();
                sweep_at = now + SWEEP_EVERY;
            }
            let wake = self
                .health
                .next_wake(&in_use)
                .map_or(sweep_at, |due| due.min(sweep_at));

            tokio::select! {
                Some(()) = running.next(), if !running.is_empty() => {}
                () = self.health.wake.notified() => {}
                () = sleep_until(wake) => {}
            }
        }
    }

    /// Checks the remote `id` now, as the user asked, and records how it
    /// went.
    pub async fn check_now(&self, id: &str) -> RemoteHealth {
        self.health.begin(id, true);
        let (status, message) = self.check_once(id, true).await;
        self.health.record(id, status, message);
        self.health.get(id)
    }

    /// A scheduled check. One that finds a sign-in refused reads the saved
    /// settings again first, in case the keyring has opened since they were
    /// read, and checks once more if they changed.
    async fn check_and_reload(&self, id: String) {
        let (mut status, mut message) = self.check_once(&id, false).await;
        if status == RemoteStatus::AuthRequired && self.reload_saved(&id) {
            (status, message) = self.check_once(&id, false).await;
        }
        self.health.record(&id, status, message);
    }

    /// Registers the remote's saved settings again if they differ from the
    /// live ones, keeping live secrets a locked keyring left out. True if
    /// they changed.
    pub(crate) fn reload_saved(&self, id: &str) -> bool {
        let Some(mut saved) = self.users.get().and_then(|users| users.saved(id)) else {
            return false;
        };
        let Ok(current) = self.config(id) else {
            return false;
        };
        retain_live_options(&mut saved, current.clone());
        saved != current && self.register(saved).is_ok()
    }

    /// Checks the remote `id` once. Over its live connection when it has
    /// one; otherwise over a new connection made outside the registry, so
    /// a check never waits on a connection someone else is making. A new
    /// connection is kept when the remote is in use, or when the user asked
    /// for an SFTP or SMB check (it spares a second login when the remote
    /// is opened next); otherwise it's dropped and the remote shows idle.
    /// A check nobody asked for is quiet: a login in it that needs an answer,
    /// such as a code, fails as needing a sign-in rather than asking.
    async fn check_once(&self, id: &str, asked: bool) -> (RemoteStatus, Option<String>) {
        if asked {
            self.check_with(id, true).await
        } else {
            quietly(self.check_with(id, false)).await
        }
    }

    async fn check_with(&self, id: &str, asked: bool) -> (RemoteStatus, Option<String>) {
        let Ok(config) = self.config(id) else {
            return (RemoteStatus::Unknown, None);
        };
        let failed = |error: Error| (RemoteStatus::of_check(&error), Some(error.message));

        if let Some(conn) = self.connections.ready(&config) {
            return match conn.for_role(Role::Browse).check().await {
                Ok(()) => (RemoteStatus::Connected, None),
                Err(error) => failed(error),
            };
        }

        let conn = match registry::open(&config, self.host_keys().clone(), self.asker()).await {
            Ok(conn) => conn,
            Err(error) => return failed(error),
        };
        if let Err(error) = conn.for_role(Role::Browse).check().await {
            registry::drop_later(Some(conn));
            return failed(error);
        }
        let keeps = self.in_use().contains(id)
            || (asked
                && (config.scheme.eq_ignore_ascii_case("sftp") || is_smb_scheme(&config.scheme)));
        if keeps {
            self.connections.adopt(&config, conn);
            (RemoteStatus::Connected, None)
        } else {
            registry::drop_later(Some(conn));
            (RemoteStatus::Idle, None)
        }
    }
}

/// Fills in the options `config` lacks from `current`, the live settings:
/// a keyring that's locked now leaves secrets out, but those already live
/// still work.
pub(crate) fn retain_live_options(config: &mut RemoteConfig, current: RemoteConfig) {
    for (key, value) in current.options {
        config.options.entry(key).or_insert(value);
    }
}

#[cfg(test)]
mod tests;
