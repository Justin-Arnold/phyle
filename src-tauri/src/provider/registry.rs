//! Live connections: one per remote, kept between calls.
//!
//! The first call for a remote builds its connection: an SFTP or SMB one
//! connects and logs in, and an OpenDAL one is built on the blocking pool.
//! Callers that arrive while it's being built wait for the same build and
//! share its result, a failure included, and a failure isn't kept: the next
//! call tries again.
//!
//! A build asks the person what a server asks at its login, such as a code,
//! unless the call that started it was quiet. A call that may ask, which
//! waited on a quiet build that needed an answer, tries once more itself.
//!
//! A connection lasts until its remote's settings change, the remote is
//! removed or released, or nothing has used it for [`IDLE`]. Calls already
//! holding it carry on with it. Dropping one can block, so it's done on the
//! blocking pool.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use futures::future::{BoxFuture, FutureExt, Shared};

use super::dal::Dal;
use super::prompt::{as_decided, may_ask, Asker};
use super::sftp::known_hosts::HostKeys;
use super::sftp::Sftp;
use super::smb::{is_smb_scheme, Smb};
use super::{Provider, Role};
use crate::error::{Error, ErrorKind, Result};
use crate::remote::RemoteConfig;

/// How long a connection nothing uses is kept.
pub const IDLE: Duration = Duration::from_secs(5 * 60);

/// How often idle connections are looked for.
pub const SWEEP_EVERY: Duration = Duration::from_secs(60);

/// One remote's connection.
#[derive(Clone)]
pub enum Conn {
    /// Serves both roles.
    Dal(Arc<Dal>),
    /// Gives each role an SSH connection of its own.
    Sftp(Sftp),
    /// Gives each role an SMB connection of its own.
    Smb(Smb),
}

impl Conn {
    /// The provider for `role`.
    pub fn for_role(&self, role: Role) -> Arc<dyn Provider> {
        match self {
            Conn::Dal(dal) => dal.clone(),
            Conn::Sftp(sftp) => Arc::new(sftp.for_role(role)),
            Conn::Smb(smb) => Arc::new(smb.for_role(role)),
        }
    }

    /// Whether anything besides the registry holds it.
    fn is_held(&self) -> bool {
        match self {
            Conn::Dal(dal) => Arc::strong_count(dal) > 1,
            Conn::Sftp(sftp) => Arc::strong_count(sftp.shared()) > 1,
            Conn::Smb(smb) => Arc::strong_count(smb.shared()) > 1,
        }
    }
}

/// Connects to the remote `config` describes, outside the registry. What a
/// server asks at a login goes to `asker`, unless the work is quiet.
pub async fn open(
    config: &RemoteConfig,
    host_keys: Arc<HostKeys>,
    asker: Option<Arc<dyn Asker>>,
) -> Result<Conn> {
    if config.scheme.eq_ignore_ascii_case("sftp") {
        config.validate()?;
        return Sftp::open(config, host_keys, asker).await.map(Conn::Sftp);
    }
    if is_smb_scheme(&config.scheme) {
        config.validate()?;
        return Smb::open(config).await.map(Conn::Smb);
    }
    let config = config.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Dal::open(&config).map(|dal| Conn::Dal(Arc::new(dal)))
    })
    .await
    .map_err(join_error)?
}

type Build = Shared<BoxFuture<'static, std::result::Result<Conn, Error>>>;

enum Slot {
    Building(Build),
    Ready(Conn),
}

struct Live {
    config: RemoteConfig,
    /// Which build this is, so a late finisher never settles a newer one.
    build: u64,
    /// Whether the build may ask the person.
    asking: bool,
    slot: Slot,
    used: Instant,
}

enum Found {
    Ready(Conn),
    /// A build, its number, and whether it may ask the person.
    Building(Build, u64, bool),
}

#[derive(Default)]
pub struct Connections {
    live: Mutex<HashMap<String, Live>>,
    builds: AtomicU64,
    /// SFTP server keys waiting for the user to trust them.
    host_keys: Arc<HostKeys>,
    /// Who answers what a server asks at a login.
    asker: RwLock<Option<Arc<dyn Asker>>>,
    /// Stands in for [`open`] in tests.
    #[cfg(test)]
    opener: Option<Opener>,
}

/// Opens a connection in place of [`open`], in tests.
#[cfg(test)]
pub type Opener = Arc<dyn Fn(RemoteConfig) -> BoxFuture<'static, Result<Conn>> + Send + Sync>;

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
    /// SFTP server keys waiting for the user to trust them.
    pub fn host_keys(&self) -> &Arc<HostKeys> {
        &self.host_keys
    }

    /// Who answers what a server asks at a login, once the app has set one.
    pub fn asker(&self) -> Option<Arc<dyn Asker>> {
        self.asker.read().ok().and_then(|asker| asker.clone())
    }

    /// Sets who answers what a server asks at a login.
    pub fn set_asker(&self, asker: Arc<dyn Asker>) {
        if let Ok(mut held) = self.asker.write() {
            *held = Some(asker);
        }
    }

    /// The provider for `role` on `config`'s connection, built if there's
    /// none for these settings.
    pub async fn connect(&self, config: &RemoteConfig, role: Role) -> Result<Arc<dyn Provider>> {
        Ok(self.connection(config).await?.for_role(role))
    }

    /// The connection for `config`, built if there's none for these settings.
    pub async fn connection(&self, config: &RemoteConfig) -> Result<Conn> {
        match self.connection_once(config).await {
            Err((error, false)) if error.kind == ErrorKind::RemoteSignInNeeded && may_ask() => self
                .connection_once(config)
                .await
                .map_err(|(error, _)| error),
            result => result.map_err(|(error, _)| error),
        }
    }

    /// [`Connections::connection`] once, saying with a failure whether the
    /// build it waited on could ask the person.
    async fn connection_once(
        &self,
        config: &RemoteConfig,
    ) -> std::result::Result<Conn, (Error, bool)> {
        let (build, id, asking) = match self.find(config).map_err(|error| (error, true))? {
            Found::Ready(conn) => return Ok(conn),
            Found::Building(build, id, asking) => (build, id, asking),
        };

        let built = build.await;

        let mut live = self
            .live
            .lock()
            .map_err(|error| (lock_error(error), asking))?;
        if let Some(entry) = live.get_mut(&config.id) {
            if entry.build == id && matches!(entry.slot, Slot::Building(_)) {
                match &built {
                    Ok(conn) => entry.slot = Slot::Ready(conn.clone()),
                    Err(_) => {
                        live.remove(&config.id);
                    }
                }
            }
        }

        built.map_err(|error| (error, asking))
    }

    /// Keeps `conn`, made for `config` outside the registry, as its remote's
    /// connection, unless one for these settings is already there.
    pub fn adopt(&self, config: &RemoteConfig, conn: Conn) {
        let Ok(mut live) = self.live.lock() else {
            return;
        };
        if live
            .get(&config.id)
            .is_some_and(|entry| same_connection(&entry.config, config))
        {
            drop(live);
            drop_later(Some(conn));
            return;
        }
        let stale = live.insert(
            config.id.clone(),
            Live {
                config: config.clone(),
                build: self.builds.fetch_add(1, Ordering::Relaxed),
                asking: false,
                slot: Slot::Ready(conn),
                used: Instant::now(),
            },
        );
        drop(live);
        drop_later(stale);
    }

    /// Keeps `conn`, made for `config`, as its remote's connection in place
    /// of any other, and runs `then` before anyone can look again.
    pub fn swap(&self, config: &RemoteConfig, conn: Conn, then: impl FnOnce()) {
        let Ok(mut live) = self.live.lock() else {
            drop_later(Some(conn));
            return;
        };
        let stale = live.insert(
            config.id.clone(),
            Live {
                config: config.clone(),
                build: self.builds.fetch_add(1, Ordering::Relaxed),
                asking: false,
                slot: Slot::Ready(conn),
                used: Instant::now(),
            },
        );
        then();
        drop(live);
        drop_later(stale);
    }

    /// The live or building connection for `config`, starting a build when
    /// there's none for these settings.
    fn find(&self, config: &RemoteConfig) -> Result<Found> {
        let mut live = self.live.lock().map_err(lock_error)?;

        if let Some(entry) = live.get_mut(&config.id) {
            if same_connection(&entry.config, config) {
                entry.used = Instant::now();
                return Ok(match &entry.slot {
                    Slot::Ready(conn) => Found::Ready(conn.clone()),
                    Slot::Building(build) => {
                        Found::Building(build.clone(), entry.build, entry.asking)
                    }
                });
            }
        }

        let stale = live.remove(&config.id);
        let id = self.builds.fetch_add(1, Ordering::Relaxed);
        let asking = may_ask();
        let build = self.start(config, asking);
        live.insert(
            config.id.clone(),
            Live {
                config: config.clone(),
                build: id,
                asking,
                slot: Slot::Building(build.clone()),
                used: Instant::now(),
            },
        );
        drop(live);
        drop_later(stale);

        Ok(Found::Building(build, id, asking))
    }

    /// Starts building the connection for `config`, asking the person what
    /// the server asks only when `asking`, whichever caller drives the
    /// build.
    fn start(&self, config: &RemoteConfig, asking: bool) -> Build {
        #[cfg(test)]
        if let Some(opener) = &self.opener {
            return as_decided(asking, opener(config.clone())).boxed().shared();
        }
        let (config, host_keys, asker) = (config.clone(), self.host_keys.clone(), self.asker());
        as_decided(asking, async move { open(&config, host_keys, asker).await })
            .boxed()
            .shared()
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
                .is_some_and(|entry| !same_connection(&entry.config, config));
            changed.then(|| live.remove(&config.id)).flatten()
        });
        drop_later(old);
    }

    /// The connection for `config` when one is ready, without building one
    /// or counting as a use, so checking a remote never keeps its connection
    /// alive.
    pub fn ready(&self, config: &RemoteConfig) -> Option<Conn> {
        let live = self.live.lock().ok()?;
        let entry = live.get(&config.id)?;
        match &entry.slot {
            Slot::Ready(conn) if same_connection(&entry.config, config) => Some(conn.clone()),
            _ => None,
        }
    }

    /// Drops the connections nothing holds and nothing has used for `idle`,
    /// except those of the remotes in `keep`. Returns the remotes whose
    /// connections were dropped.
    pub fn sweep(&self, idle: Duration, keep: &HashSet<String>) -> Vec<String> {
        let swept = self
            .live
            .lock()
            .map(|mut live| {
                let ids: Vec<String> = live
                    .iter()
                    .filter(|(id, entry)| {
                        !keep.contains(*id)
                            && entry.used.elapsed() >= idle
                            && matches!(&entry.slot, Slot::Ready(conn) if !conn.is_held())
                    })
                    .map(|(id, _)| id.clone())
                    .collect();
                ids.into_iter()
                    .filter_map(|id| live.remove(&id).map(|entry| (id, entry)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let ids = swept.iter().map(|(id, _)| id.clone()).collect();
        if !swept.is_empty() {
            tauri::async_runtime::spawn_blocking(move || drop(swept));
        }
        ids
    }

    /// Whether the remote `id` has a live or building connection.
    #[cfg(test)]
    pub fn is_live(&self, id: &str) -> bool {
        self.live.lock().unwrap().contains_key(id)
    }
}

/// Whether connections made for `a` and `b` are the same connection: the
/// same settings, whatever the remote is called.
pub fn same_connection(a: &RemoteConfig, b: &RemoteConfig) -> bool {
    a.id == b.id && a.scheme == b.scheme && a.root == b.root && a.options == b.options
}

/// Drops `value` on the blocking pool, since dropping a connection can wait
/// on the network.
pub fn drop_later<T: Send + 'static>(value: Option<T>) {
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

    fn connect(connections: &Connections, config: &RemoteConfig) -> Result<Arc<dyn Provider>> {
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

        let none = HashSet::new();
        assert!(connections.sweep(Duration::ZERO, &none).is_empty());
        assert!(connections.is_live("a"), "a connection in use is kept");

        connections.sweep(Duration::from_secs(3600), &none);
        drop(held);
        assert!(
            connections.is_live("a"),
            "a recently used connection is kept"
        );

        let keep = HashSet::from(["a".to_string()]);
        assert!(connections.sweep(Duration::ZERO, &keep).is_empty());
        assert!(connections.is_live("a"), "a remote a job uses is kept");

        assert_eq!(connections.sweep(Duration::ZERO, &none), ["a"]);
        assert!(!connections.is_live("a"));
    }

    #[test]
    fn a_ready_connection_is_found_without_building_or_counting_as_a_use() {
        let root = Scratch::new("live-ready");
        let connections = Connections::default();
        let config = folder("a", &root);
        assert!(connections.ready(&config).is_none());
        assert!(!connections.is_live("a"), "looking builds nothing");

        connect(&connections, &config).unwrap();
        let mut renamed = config.clone();
        renamed.name = "Renamed".to_string();
        assert!(
            connections.ready(&renamed).is_some(),
            "a name isn't a setting"
        );
        assert!(connections
            .ready(&folder("a", &Scratch::new("live-ready-other")))
            .is_none());

        connections.ready(&config);
        assert_eq!(
            connections.sweep(Duration::ZERO, &HashSet::new()),
            ["a"],
            "a look doesn't keep it alive"
        );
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
    fn a_call_that_may_ask_tries_again_after_waiting_on_a_quiet_build_that_needed_an_answer() {
        use crate::provider::prompt::quietly;
        use std::sync::atomic::AtomicUsize;

        let root = Scratch::new("live-asking");
        let config = folder("a", &root);
        let opened = Arc::new(AtomicUsize::new(0));
        let counted = opened.clone();
        let connections = Connections {
            // A server that asks for a code: only a build that may ask gets in.
            opener: Some(Arc::new(move |config: RemoteConfig| {
                counted.fetch_add(1, Ordering::SeqCst);
                async move {
                    tokio::task::yield_now().await;
                    if !may_ask() {
                        return Err(Error::new(ErrorKind::RemoteSignInNeeded, "a code"));
                    }
                    Ok(Conn::Dal(Arc::new(Dal::open(&config)?)))
                }
                .boxed()
            })),
            ..Connections::default()
        };

        let (quiet, asking) = tauri::async_runtime::block_on(async {
            futures::join!(
                quietly(connections.connection(&config)),
                connections.connection(&config)
            )
        });

        assert_eq!(
            quiet.err().map(|error| error.kind),
            Some(ErrorKind::RemoteSignInNeeded)
        );
        assert!(asking.is_ok(), "{:?}", asking.err());
        assert_eq!(
            opened.load(Ordering::SeqCst),
            2,
            "the quiet build, then its own"
        );

        // A quiet call alone never tries again.
        connections.drop_remote("a");
        let alone = tauri::async_runtime::block_on(quietly(connections.connection(&config)));
        assert!(alone.is_err());
        assert_eq!(opened.load(Ordering::SeqCst), 3);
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
            tauri::async_runtime::block_on(remotes.unrecorded("a", Role::Browse)).unwrap()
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
