//! Live connections: one provider per remote, kept between calls.
//!
//! The first call for a remote builds its provider on the blocking pool,
//! since building can mount a share. Callers that arrive while it's being
//! built wait for the same build and share its result, a failure included,
//! and a failure isn't kept: the next call tries again.
//!
//! A connection lasts until its remote's settings change, the remote is
//! removed or released, or nothing has used it for [`IDLE`]. Calls already
//! holding it carry on with it. Dropping one can run `ssh -O exit`, so it's
//! done on the blocking pool.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::{BoxFuture, FutureExt, Shared};

use super::dal::{options, Dal};
use super::Role;
use crate::error::{Error, ErrorKind, Result};
use crate::remote::RemoteConfig;

/// How long a connection nothing uses is kept.
pub const IDLE: Duration = Duration::from_secs(5 * 60);

/// How often idle connections are looked for.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60);

type Build = Shared<BoxFuture<'static, std::result::Result<Arc<Dal>, Error>>>;

enum Slot {
    Building(Build),
    Ready(Arc<Dal>),
}

struct Live {
    config: RemoteConfig,
    /// Which build this is, so a late finisher never settles a newer one.
    build: u64,
    slot: Slot,
    used: Instant,
    /// Held while the mount behind the connection is checked, so one remote
    /// is never mounted twice at once.
    mounting: Arc<tokio::sync::Mutex<()>>,
}

enum Found {
    Ready(Arc<Dal>, Arc<tokio::sync::Mutex<()>>),
    Building(Build, u64),
}

#[derive(Default)]
pub struct Connections {
    live: Mutex<HashMap<String, Live>>,
    builds: AtomicU64,
}

impl fmt::Debug for Connections {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids = self
            .live
            .lock()
            .map(|live| live.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        formatter
            .debug_struct("Connections")
            .field("live", &ids)
            .finish()
    }
}

impl Connections {
    /// The connection for `config`, built if there's none for these settings.
    /// A [`Dal`] serves both roles from one connection.
    pub async fn connect(&self, config: &RemoteConfig, _role: Role) -> Result<Arc<Dal>> {
        let (build, id) = match self.find(config)? {
            Found::Ready(provider, mounting) => {
                return self.checked(config, provider, mounting).await;
            }
            Found::Building(build, id) => (build, id),
        };

        let built = build.await;

        let mut live = self.live.lock().map_err(lock_error)?;
        if let Some(entry) = live.get_mut(&config.id) {
            if entry.build == id && matches!(entry.slot, Slot::Building(_)) {
                match &built {
                    Ok(provider) => entry.slot = Slot::Ready(provider.clone()),
                    Err(_) => {
                        live.remove(&config.id);
                    }
                }
            }
        }

        built
    }

    /// The live or building connection for `config`, starting a build when
    /// there's none for these settings.
    fn find(&self, config: &RemoteConfig) -> Result<Found> {
        let mut live = self.live.lock().map_err(lock_error)?;

        if let Some(entry) = live.get_mut(&config.id) {
            if entry.config == *config {
                entry.used = Instant::now();
                return Ok(match &entry.slot {
                    Slot::Ready(provider) => Found::Ready(provider.clone(), entry.mounting.clone()),
                    Slot::Building(build) => Found::Building(build.clone(), entry.build),
                });
            }
        }

        let stale = live.remove(&config.id);
        let id = self.builds.fetch_add(1, Ordering::Relaxed);
        let build = start(config.clone());
        live.insert(
            config.id.clone(),
            Live {
                config: config.clone(),
                build: id,
                slot: Slot::Building(build.clone()),
                used: Instant::now(),
                mounting: Arc::new(tokio::sync::Mutex::new(())),
            },
        );
        drop(live);
        drop_later(stale);

        Ok(Found::Building(build, id))
    }

    /// `provider` for `config` after the check every use of a mounted
    /// remote gets: mounted again if someone unmounted it, and rebuilt if it
    /// came back somewhere else.
    async fn checked(
        &self,
        config: &RemoteConfig,
        provider: Arc<Dal>,
        mounting: Arc<tokio::sync::Mutex<()>>,
    ) -> Result<Arc<Dal>> {
        if !config.capabilities().needs_mount {
            return Ok(provider);
        }

        let root = {
            let _mounting = mounting.lock().await;
            let config = config.clone();
            tauri::async_runtime::spawn_blocking(move || options::mount_root(&config))
                .await
                .map_err(join_error)??
        };

        if root.as_deref() == provider.mount() {
            return Ok(provider);
        }

        // Another caller may have rebuilt it already; only this one goes.
        let old = self.live.lock().ok().and_then(|mut live| {
            let same = live.get(&config.id).is_some_and(
                |entry| matches!(&entry.slot, Slot::Ready(live) if Arc::ptr_eq(live, &provider)),
            );
            same.then(|| live.remove(&config.id)).flatten()
        });
        drop_later(old);
        drop_later(Some(provider));
        Box::pin(self.connect(config, Role::Browse)).await
    }

    /// Drops the connection to the remote `id`, if there is one.
    pub fn drop_remote(&self, id: &str) {
        let old = self.live.lock().ok().and_then(|mut live| live.remove(id));
        drop_later(old);
    }

    /// Drops the connection to `config`'s remote if it was built from other
    /// settings.
    pub fn drop_if_changed(&self, config: &RemoteConfig) {
        let old = self.live.lock().ok().and_then(|mut live| {
            let changed = live
                .get(&config.id)
                .is_some_and(|entry| entry.config != *config);
            changed.then(|| live.remove(&config.id)).flatten()
        });
        drop_later(old);
    }

    /// Drops the connections nothing holds and nothing has used for `idle`.
    pub fn sweep(&self, idle: Duration) {
        let swept = self
            .live
            .lock()
            .map(|mut live| {
                let ids: Vec<String> = live
                    .iter()
                    .filter(|(_, entry)| {
                        entry.used.elapsed() >= idle
                            && matches!(&entry.slot, Slot::Ready(provider) if Arc::strong_count(provider) == 1)
                    })
                    .map(|(id, _)| id.clone())
                    .collect();
                ids.into_iter()
                    .filter_map(|id| live.remove(&id))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        if !swept.is_empty() {
            tauri::async_runtime::spawn_blocking(move || drop(swept));
        }
    }

    /// Whether the remote `id` has a live or building connection.
    #[cfg(test)]
    pub fn is_live(&self, id: &str) -> bool {
        self.live.lock().unwrap().contains_key(id)
    }
}

/// Starts building the provider for `config` on the blocking pool.
fn start(config: RemoteConfig) -> Build {
    async move {
        tauri::async_runtime::spawn_blocking(move || Dal::open(&config).map(Arc::new))
            .await
            .map_err(join_error)?
    }
    .boxed()
    .shared()
}

fn drop_later<T: Send + 'static>(value: Option<T>) {
    if let Some(value) = value {
        tauri::async_runtime::spawn_blocking(move || drop(value));
    }
}

fn join_error(error: tauri::Error) -> Error {
    Error::new(
        ErrorKind::TaskJoin,
        format!("Connecting to the remote failed: {error}"),
    )
}

fn lock_error<T>(error: std::sync::PoisonError<T>) -> Error {
    Error::new(
        ErrorKind::RemoteFailed,
        format!("Remote connections are unavailable: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::provider::Provider;
    use crate::remote::Remotes;

    fn folder(id: &str, root: &Path) -> RemoteConfig {
        RemoteConfig {
            id: id.to_string(),
            name: "Test".to_string(),
            scheme: "fs".to_string(),
            root: Some(root.to_string_lossy().into_owned()),
            options: HashMap::new(),
        }
    }

    fn connect(connections: &Connections, config: &RemoteConfig) -> Result<Arc<Dal>> {
        tauri::async_runtime::block_on(connections.connect(config, Role::Browse))
    }

    #[test]
    fn a_remote_keeps_one_connection() {
        let root = Scratch::new("live");
        let connections = Connections::default();
        let config = folder("a", &root);

        let first = connect(&connections, &config).unwrap();
        let second = connect(&connections, &config).unwrap();

        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn the_same_settings_again_keep_the_connection_and_new_ones_replace_it() {
        let root = Scratch::new("live-changed");
        let other = Scratch::new("live-changed-other");
        let connections = Connections::default();
        let config = folder("a", &root);
        let first = connect(&connections, &config).unwrap();

        connections.drop_if_changed(&config.clone());
        assert!(Arc::ptr_eq(
            &first,
            &connect(&connections, &config).unwrap()
        ));

        let changed = folder("a", &other);
        connections.drop_if_changed(&changed);
        assert!(!connections.is_live("a"));
        assert!(!Arc::ptr_eq(
            &first,
            &connect(&connections, &changed).unwrap()
        ));
    }

    #[test]
    fn new_settings_without_a_register_build_a_new_connection() {
        let root = Scratch::new("live-direct");
        let other = Scratch::new("live-direct-other");
        let connections = Connections::default();
        let first = connect(&connections, &folder("a", &root)).unwrap();
        let second = connect(&connections, &folder("a", &other)).unwrap();

        assert!(!Arc::ptr_eq(&first, &second));
        assert_eq!(second.local_path(""), Some(other.to_path_buf()));
    }

    #[test]
    fn only_idle_connections_nothing_holds_are_swept() {
        let root = Scratch::new("live-idle");
        let connections = Connections::default();
        let config = folder("a", &root);
        let held = connect(&connections, &config).unwrap();

        connections.sweep(Duration::ZERO);
        assert!(connections.is_live("a"), "a connection in use is kept");

        connections.sweep(Duration::from_secs(3600));
        drop(held);
        assert!(
            connections.is_live("a"),
            "a recently used connection is kept"
        );

        connections.sweep(Duration::ZERO);
        assert!(!connections.is_live("a"));
    }

    #[test]
    fn a_dropped_connection_still_serves_whoever_holds_it() {
        let root = Scratch::new("live-held");
        std::fs::write(root.join("file.txt"), b"x").unwrap();
        let connections = Connections::default();
        let held = connect(&connections, &folder("a", &root)).unwrap();

        connections.drop_remote("a");

        assert!(!connections.is_live("a"));
        let stat = tauri::async_runtime::block_on(held.stat("file.txt")).unwrap();
        assert_eq!(stat.size, 1);
    }

    #[test]
    fn callers_waiting_on_one_build_share_its_failure_and_it_isnt_kept() {
        let root = Scratch::new("live-fail");
        let connections = Connections::default();
        let mut broken = folder("a", &root);
        broken.name = String::new();

        let (first, second) = tauri::async_runtime::block_on(async {
            futures::join!(
                connections.connect(&broken, Role::Browse),
                connections.connect(&broken, Role::Transfer)
            )
        });

        assert_eq!(
            first.err().map(|error| error.kind),
            Some(ErrorKind::RemoteConfig)
        );
        assert_eq!(
            second.err().map(|error| error.kind),
            Some(ErrorKind::RemoteConfig)
        );
        assert_eq!(connections.builds.load(Ordering::Relaxed), 1);
        assert!(!connections.is_live("a"));

        connect(&connections, &folder("a", &root)).expect("the next call tries again");
    }

    #[test]
    fn remotes_drop_a_connection_on_new_settings_removal_and_release() {
        let root = Scratch::new("live-remotes");
        let other = Scratch::new("live-remotes-other");
        let remotes = Remotes::default();
        let same = |a: &Arc<dyn crate::provider::Provider>,
                    b: &Arc<dyn crate::provider::Provider>| {
            std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
        };
        let provider = |remotes: &Remotes| {
            tauri::async_runtime::block_on(remotes.provider("a", Role::Browse)).unwrap()
        };

        remotes.register(folder("a", &root)).unwrap();
        let first = provider(&remotes);
        remotes.register(folder("a", &root)).unwrap();
        assert!(same(&first, &provider(&remotes)), "a health check keeps it");

        remotes.register(folder("a", &other)).unwrap();
        let second = provider(&remotes);
        assert!(!same(&first, &second), "new settings replace it");

        remotes
            .set_active_ids(std::iter::once("a".to_string()).collect())
            .unwrap();
        assert!(same(&second, &provider(&remotes)));
        remotes.set_active_ids(Default::default()).unwrap();
        assert!(!same(&second, &provider(&remotes)), "a release drops it");

        let third = provider(&remotes);
        remotes.remove("a").unwrap();
        remotes.register(folder("a", &other)).unwrap();
        assert!(!same(&third, &provider(&remotes)), "a removal drops it");
    }
}
