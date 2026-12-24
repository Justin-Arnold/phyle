//! Remotes: their registry and settings, and reading and writing their files
//! through OpenDAL, or natively over SFTP and SMB.

pub mod health;
pub mod manage;
pub mod prompts;
mod recorded;
pub mod staging;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

use crate::copier::Symlinks;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::TransferControl;
use crate::model::{Drive, RemoteCaps, RemoteHealth, RemoteStatus};
use crate::provider::recent::Recent;
use crate::provider::registry::{self, Conn, Connections};
use crate::provider::sftp::known_hosts::HostKeys;
use crate::provider::smb::is_smb_scheme;
use crate::provider::Role;
use crate::provider::{transfer, Provider};
use health::Health;
pub use health::{AppUsers, RemoteHealthChanged, Users};
use recorded::Recorded;

const REMOTE_PATH_PREFIX: &str = "remote://";
#[derive(Debug, Default)]
pub struct Remotes {
    volumes: Mutex<HashMap<String, RemoteConfig>>,
    health: Arc<Health>,
    active_ids: Mutex<HashSet<String>>,
    recent: Recent,
    connections: Arc<Connections>,
    users: UsersSlot,
}

/// What uses remotes besides open tabs, set once the app is up.
#[derive(Default)]
struct UsersSlot(OnceLock<Arc<dyn Users>>);

impl UsersSlot {
    fn get(&self) -> Option<&Arc<dyn Users>> {
        self.0.get()
    }
}

impl std::fmt::Debug for UsersSlot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(if self.0.get().is_some() {
            "UsersSlot(set)"
        } else {
            "UsersSlot(unset)"
        })
    }
}

/// One remote's connection, reached when it's needed rather than held, so it
/// still closes when it goes unused.
#[derive(Clone)]
pub struct Opener {
    connections: Arc<Connections>,
    config: RemoteConfig,
    health: Arc<Health>,
}

impl Opener {
    /// The live provider for the remote, connecting if it has to.
    pub async fn connect(&self, role: Role) -> Result<Arc<dyn Provider>> {
        let provider = self
            .connections
            .connect(&self.config, role)
            .await
            .inspect_err(|error| self.health.used(&self.config.id, Err(error)))?;
        Ok(Recorded::wrap(
            provider,
            &self.config.id,
            self.health.clone(),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteConfig {
    pub id: String,
    pub name: String,
    pub scheme: String,
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub options: HashMap<String, String>,
}

/// The payload of [`crate::events::REMOTES_CHANGED`]: a remote was added,
/// edited or removed, so the window reads the remotes again, and the
/// favourites, recent places and tags that went with a removed one.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct RemotesChanged;

/// A saved remote's settings for editing. Secrets are never given: each
/// saved one is named in `secrets` instead.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSettings {
    pub id: String,
    pub name: String,
    pub scheme: String,
    pub root: Option<String>,
    pub options: HashMap<String, String>,
    /// The options whose secrets are saved.
    pub secrets: Vec<String>,
}

/// An edit of a saved remote. Its id and protocol stay as they are.
#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteChanges {
    pub name: String,
    #[serde(default)]
    pub root: Option<String>,
    /// Options to set. One left out keeps its saved value, so a secret
    /// field left blank keeps the saved secret.
    #[serde(default)]
    pub options: HashMap<String, String>,
    /// Options to remove, secrets included.
    #[serde(default)]
    pub clear: Vec<String>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteInfo {
    pub id: String,
    pub name: String,
    pub scheme: String,
    pub path: String,
    pub root: Option<String>,
    pub capabilities: RemoteCaps,
    pub health: RemoteHealth,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRelease {
    pub id: String,
    /// Whether its connection was let go.
    pub released: bool,
    pub message: Option<String>,
}

/// An item on a remote: the remote's id and the item's object path there,
/// without leading or trailing slashes. Its URI is `remote://<remote>/<inner>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRef {
    pub remote: String,
    pub inner: String,
}

impl Remotes {
    pub fn register(&self, config: RemoteConfig) -> Result<RemoteInfo> {
        config.validate()?;
        let info = config.info(self.health.get(&config.id));
        let id = config.id.clone();
        self.connections.drop_if_changed(&config);
        let mut volumes = self.volumes.lock().map_err(lock_error)?;
        volumes.insert(config.id.clone(), config);
        drop(volumes);
        self.health.add(&id);
        self.recent.forget_remote(&id);
        Ok(info)
    }

    pub fn remove(&self, id: &str) -> Result<bool> {
        let mut volumes = self.volumes.lock().map_err(lock_error)?;
        let removed = volumes.remove(id).is_some();
        drop(volumes);
        self.connections.drop_remote(id);
        self.health.remove(id);
        self.active_ids.lock().map_err(lock_error)?.remove(id);
        self.recent.forget_remote(id);
        Ok(removed)
    }

    pub fn list(&self) -> Result<Vec<RemoteInfo>> {
        let volumes = self.volumes.lock().map_err(lock_error)?;
        let mut entries: Vec<_> = volumes
            .values()
            .map(|config| config.info(self.health.get(&config.id)))
            .collect();
        entries.sort_by_key(|a| a.name.to_lowercase());
        Ok(entries)
    }

    /// Lets the remotes see what else uses them and read their saved
    /// settings again, and sends each change of a remote's health to
    /// `emit`. Called once, when the app starts.
    pub fn install(
        &self,
        users: Arc<dyn Users>,
        emit: impl Fn(&str, &RemoteHealth) + Send + Sync + 'static,
    ) {
        let _ = self.users.0.set(users);
        self.health.on_change(emit);
    }

    /// Every saved remote's settings.
    pub fn configs(&self) -> Result<Vec<RemoteConfig>> {
        let volumes = self.volumes.lock().map_err(lock_error)?;
        Ok(volumes.values().cloned().collect())
    }

    pub fn config(&self, id: &str) -> Result<RemoteConfig> {
        let volumes = self.volumes.lock().map_err(lock_error)?;
        volumes.get(id).cloned().ok_or_else(|| {
            Error::new(
                ErrorKind::RemoteConfig,
                format!("Remote volume '{id}' is not registered."),
            )
            .at(remote_root_uri(id))
        })
    }

    pub fn drive_entries(&self) -> Result<Vec<Drive>> {
        Ok(self
            .list()?
            .into_iter()
            .map(|remote| {
                let detail = remote_sidebar_detail(&remote);

                Drive {
                    name: remote.name,
                    path: remote.path,
                    device_path: None,
                    detail: Some(detail),
                    is_removable: false,
                    is_mounted: true,
                    is_encrypted: false,
                    needs_unlock: false,
                    capabilities: Some(remote.capabilities),
                    health: Some(remote.health),
                }
            })
            .collect())
    }

    /// The remote's health.
    pub fn health_of(&self, id: &str) -> RemoteHealth {
        self.health.get(id)
    }

    /// Records that the remote `id` was just checked and found `status`.
    pub fn record_health(&self, id: &str, status: RemoteStatus, message: Option<String>) {
        self.health.record(id, status, message);
    }

    /// Sets the remotes open tabs show, and drops the connections of those
    /// no tab shows any more, unless a job still works on them. Returns the
    /// remotes released.
    pub fn set_active_ids(&self, ids: HashSet<String>) -> Result<Vec<RemoteConfig>> {
        let jobs = self.jobs_in_use();
        let volumes = self.volumes.lock().map_err(lock_error)?;
        let next_active: HashSet<String> = ids
            .into_iter()
            .filter(|id| volumes.contains_key(id))
            .collect();
        let mut active_ids = self.active_ids.lock().map_err(lock_error)?;
        let released = active_ids
            .difference(&next_active)
            .filter(|id| !jobs.contains(*id))
            .filter_map(|id| volumes.get(id).cloned())
            .collect::<Vec<_>>();

        *active_ids = next_active;
        drop(active_ids);
        drop(volumes);
        for config in &released {
            self.connections.drop_remote(&config.id);
        }
        // Remotes in use are checked more often.
        self.health.wake();
        Ok(released)
    }

    pub fn is_active(&self, id: &str) -> Result<bool> {
        Ok(self.active_ids.lock().map_err(lock_error)?.contains(id))
    }

    /// Shows the remote `id` idle: answering, with no connection kept.
    pub fn mark_idle(&self, id: &str, message: impl Into<String>) {
        self.health
            .record(id, RemoteStatus::Idle, Some(message.into()));
    }

    /// Shows the remote `id` idle now that its connection is closed, if it
    /// showed connected: one that showed offline or needing a sign-in
    /// still does.
    pub fn mark_closed(&self, id: &str, message: impl Into<String>) {
        if self.health.get(id).status == RemoteStatus::Connected {
            self.mark_idle(id, message);
        }
    }

    /// Forgets what the remote said about `path`, its folder and everything
    /// in it.
    pub(crate) fn forget(&self, path: &RemoteRef) {
        self.recent.forget(path);
    }

    /// What remotes said a moment ago.
    pub(crate) fn recent(&self) -> &Recent {
        &self.recent
    }
}

impl RemoteConfig {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.id.trim().is_empty() {
            return Err(Error::new(
                ErrorKind::RemoteConfig,
                "Remote volume id is required.",
            ));
        }

        if !self
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(Error::new(
                ErrorKind::RemoteConfig,
                "Remote volume id can only contain letters, numbers, dashes, and underscores.",
            ));
        }

        if self.name.trim().is_empty() {
            return Err(Error::new(
                ErrorKind::RemoteConfig,
                "Remote volume name is required.",
            ));
        }

        validate_remote_scheme(&self.scheme)?;
        Ok(())
    }

    fn info(&self, health: RemoteHealth) -> RemoteInfo {
        RemoteInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            scheme: self.scheme.to_ascii_lowercase(),
            path: remote_root_uri(&self.id),
            root: self.root.clone(),
            capabilities: self.capabilities(),
            health,
        }
    }

    pub fn capabilities(&self) -> RemoteCaps {
        let scheme = self.scheme.to_ascii_lowercase();
        // A local folder, reached through OpenDAL's `fs` service.
        let is_local = scheme == "fs";
        let is_smb = is_smb_scheme(&scheme);
        let is_object_store = matches!(
            scheme.as_str(),
            "b2" | "dropbox" | "gdrive" | "memory" | "onedrive" | "s3" | "swift"
        );
        let is_webdav = scheme == "webdav";
        let is_sftp = scheme == "sftp";

        RemoteCaps {
            can_read: true,
            can_write: true,
            root_lists_shares: is_smb
                && crate::provider::smb::target::Target::of(self)
                    .is_ok_and(|target| target.share.is_none()),
            can_create_folders: !is_object_store || matches!(scheme.as_str(), "memory" | "s3"),
            can_rename: !is_object_store,
            can_delete: true,
            can_recursive_delete: true,
            can_server_side_copy: is_local
                || is_smb
                || scheme == "s3"
                || (is_webdav
                    && !self
                        .options
                        .get("disable_copy")
                        .map(|value| value.eq_ignore_ascii_case("true"))
                        .unwrap_or(false)),
            can_stream_media: true,
            can_search_filenames: true,
            can_search_content: true,
            has_posix_permissions: is_local || is_sftp,
            has_owner_group: is_local || is_sftp,
            has_symlinks: is_local || is_sftp,
            is_mount_backed: is_local,
        }
    }
}

fn remote_sidebar_detail(remote: &RemoteInfo) -> String {
    let protocol = remote.scheme.to_uppercase();
    let status = match remote.health.status {
        RemoteStatus::Connected => "Connected",
        RemoteStatus::Idle => "Idle",
        RemoteStatus::Checking => "Checking",
        RemoteStatus::Offline => "Offline",
        RemoteStatus::AuthRequired => "Auth required",
        RemoteStatus::Untrusted => "Server key not trusted",
        RemoteStatus::Error => "Error",
        RemoteStatus::Unknown => "Not checked",
    };

    format!("{protocol} • {status}")
}

impl RemoteRef {
    /// Reads a `remote://<remote id>/<path>` URI. The id must not be empty.
    pub fn parse(path: &str) -> Option<Self> {
        let rest = path.strip_prefix(REMOTE_PATH_PREFIX)?;
        let (volume_id, path) = rest.split_once('/').unwrap_or((rest, ""));

        if volume_id.is_empty() {
            return None;
        }

        Some(RemoteRef {
            remote: volume_id.to_string(),
            inner: normalize_remote_object_path(path),
        })
    }

    /// This item's `remote://` URI, with its path normalized.
    pub fn uri(&self) -> String {
        uri_for(&self.remote, &self.inner)
    }
}

pub fn remote_root_uri(id: &str) -> String {
    format!("{REMOTE_PATH_PREFIX}{id}/")
}

impl Remotes {
    /// The live provider for the remote `id`, whose calls are recorded in
    /// the remote's health.
    pub(crate) async fn provider(&self, id: &str, role: Role) -> Result<Arc<dyn Provider>> {
        let config = self.config(id)?;
        let provider = self
            .connections
            .connect(&config, role)
            .await
            .inspect_err(|error| self.health.used(id, Err(error)))?;
        Ok(Recorded::wrap(provider, id, self.health.clone()))
    }

    /// The live provider for the remote `id`, as the registry holds it.
    #[cfg(test)]
    pub(crate) async fn unrecorded(&self, id: &str, role: Role) -> Result<Arc<dyn Provider>> {
        self.connections.connect(&self.config(id)?, role).await
    }

    /// A way to reach the remote `id` later, as it's set up now.
    pub(crate) fn opener(&self, id: &str) -> Result<Opener> {
        Ok(Opener {
            connections: self.connections.clone(),
            config: self.config(id)?,
            health: self.health.clone(),
        })
    }

    /// Where the remote `id` opens: an SFTP remote without a folder opens at
    /// the login folder, and every other remote at its root.
    pub async fn home(&self, id: &str) -> Result<String> {
        Ok(self.provider(id, Role::Browse).await?.home())
    }

    /// SFTP server keys waiting for the user to trust them.
    pub fn host_keys(&self) -> &Arc<HostKeys> {
        self.connections.host_keys()
    }

    /// Who answers what a server asks at a login, such as a code.
    pub fn asker(&self) -> Option<Arc<dyn crate::provider::prompt::Asker>> {
        self.connections.asker()
    }

    /// Lets the remote `id` ask the person again at once, as they sign in on
    /// purpose.
    pub fn allow_asking(&self, id: &str) {
        if let Some(asker) = self.asker() {
            asker.allow(id);
        }
    }

    /// Sets who answers what a server asks at a login. Called once, when
    /// the app starts.
    pub fn set_asker(&self, asker: Arc<dyn crate::provider::prompt::Asker>) {
        self.connections.set_asker(asker);
    }

    /// Puts `config` live in place of the remote's settings, with `conn`,
    /// made and checked for it, as its connection, both at once: a listing
    /// that starts meanwhile finds either the old remote or the new one,
    /// never the new settings without their connection.
    pub(crate) fn replace(&self, config: RemoteConfig, conn: Conn) -> Result<()> {
        config.validate()?;
        let id = config.id.clone();
        self.connections.swap(&config.clone(), conn, || {
            if let Ok(mut volumes) = self.volumes.lock() {
                volumes.insert(id.clone(), config);
            }
        });
        self.health.add(&id);
        self.recent.forget_remote(&id);
        Ok(())
    }

    /// Drops the live connection to the remote `id`, if there is one.
    pub fn drop_connection(&self, id: &str) {
        self.connections.drop_remote(id);
    }

    /// Checks the connection `config` describes: the live one when the remote
    /// is registered with these settings, otherwise a new one that isn't
    /// kept.
    pub async fn check(&self, config: &RemoteConfig) -> Result<()> {
        if let Some(conn) = self.check_new(config).await? {
            // Dropping a connection can wait on the network.
            tauri::async_runtime::spawn_blocking(move || drop(conn));
        }
        Ok(())
    }

    /// Checks the connection `config` describes, as [`Remotes::check`] does,
    /// and hands back a new connection for [`Remotes::adopt`] to keep.
    pub(crate) async fn check_new(&self, config: &RemoteConfig) -> Result<Option<Conn>> {
        if self.config(&config.id).ok().as_ref() == Some(config) {
            self.connections
                .connect(config, Role::Browse)
                .await?
                .check()
                .await?;
            return Ok(None);
        }

        let conn = registry::open(config, self.host_keys().clone(), self.asker()).await?;
        match conn.for_role(Role::Browse).check().await {
            Ok(()) => Ok(Some(conn)),
            Err(error) => {
                tauri::async_runtime::spawn_blocking(move || drop(conn));
                Err(error)
            }
        }
    }

    /// Keeps `conn`, checked for `config`, as the registered remote's
    /// connection, so its first use doesn't log in again.
    pub(crate) fn adopt(&self, config: &RemoteConfig, conn: Conn) {
        self.connections.adopt(config, conn);
    }

    /// Drops connections nothing has used for a while, except those of
    /// remotes in use, and shows those remotes idle.
    pub fn sweep_connections(&self) {
        for id in self.connections.sweep(registry::IDLE, &self.in_use()) {
            self.mark_closed(&id, "Closed after 5 minutes unused.");
        }
    }

    pub async fn rename(&self, from: RemoteRef, to: RemoteRef) -> Result<()> {
        let provider = self.provider(&from.remote, Role::Transfer).await?;
        let result = transfer::rename(provider.as_ref(), &from, &to).await;
        self.forget(&from);
        self.forget(&to);
        result
    }

    pub async fn copy(&self, from: RemoteRef, to: RemoteRef, overwrite: bool) -> Result<()> {
        self.copy_with(from, to, overwrite, &TransferControl::default())
            .await
    }

    /// [`Remotes::copy`] under a job's control.
    pub async fn copy_with(
        &self,
        from: RemoteRef,
        to: RemoteRef,
        overwrite: bool,
        ctl: &TransferControl,
    ) -> Result<()> {
        let source = self.provider(&from.remote, Role::Transfer).await?;
        let target = || self.provider(&to.remote, Role::Transfer);
        let result =
            transfer::copy_across(source.as_ref(), &from, &to, target, overwrite, ctl).await;
        self.forget(&to);
        result
    }

    pub async fn relocate(&self, from: RemoteRef, to: RemoteRef, overwrite: bool) -> Result<()> {
        self.relocate_with(from, to, overwrite, &TransferControl::default())
            .await
    }

    /// [`Remotes::relocate`] under a job's control.
    pub async fn relocate_with(
        &self,
        from: RemoteRef,
        to: RemoteRef,
        overwrite: bool,
        ctl: &TransferControl,
    ) -> Result<()> {
        let source = self.provider(&from.remote, Role::Transfer).await?;
        let target = || self.provider(&to.remote, Role::Transfer);
        let result =
            transfer::move_across(source.as_ref(), &from, &to, target, overwrite, ctl).await;
        self.forget(&from);
        self.forget(&to);
        result
    }

    pub async fn upload(
        &self,
        from: &Path,
        to: RemoteRef,
        overwrite: bool,
        symlink_mode: Symlinks,
    ) -> Result<()> {
        self.upload_with(
            from,
            to,
            overwrite,
            symlink_mode,
            &TransferControl::default(),
        )
        .await
    }

    /// [`Remotes::upload`] under a job's control.
    pub async fn upload_with(
        &self,
        from: &Path,
        to: RemoteRef,
        overwrite: bool,
        symlink_mode: Symlinks,
        ctl: &TransferControl,
    ) -> Result<()> {
        let target = self.provider(&to.remote, Role::Transfer).await?;
        let result =
            transfer::copy_up(target.as_ref(), from, &to, overwrite, symlink_mode, ctl).await;
        self.forget(&to);
        result
    }

    pub async fn move_upload(
        &self,
        from: &Path,
        to: RemoteRef,
        overwrite: bool,
        symlink_mode: Symlinks,
    ) -> Result<()> {
        self.move_upload_with(
            from,
            to,
            overwrite,
            symlink_mode,
            &TransferControl::default(),
        )
        .await
    }

    /// [`Remotes::move_upload`] under a job's control.
    pub async fn move_upload_with(
        &self,
        from: &Path,
        to: RemoteRef,
        overwrite: bool,
        symlink_mode: Symlinks,
        ctl: &TransferControl,
    ) -> Result<()> {
        let target = self.provider(&to.remote, Role::Transfer).await?;
        let result =
            transfer::move_up(target.as_ref(), from, &to, overwrite, symlink_mode, ctl).await;
        self.forget(&to);
        result
    }

    pub async fn download(&self, from: RemoteRef, to: &Path, overwrite: bool) -> Result<()> {
        self.download_with(from, to, overwrite, &TransferControl::default())
            .await
    }

    /// [`Remotes::download`] under a job's control.
    pub async fn download_with(
        &self,
        from: RemoteRef,
        to: &Path,
        overwrite: bool,
        ctl: &TransferControl,
    ) -> Result<()> {
        let source = self.provider(&from.remote, Role::Transfer).await?;
        transfer::copy_down(source.as_ref(), &from, to, overwrite, ctl).await
    }

    pub async fn move_download(&self, from: RemoteRef, to: &Path, overwrite: bool) -> Result<()> {
        self.move_download_with(from, to, overwrite, &TransferControl::default())
            .await
    }

    /// [`Remotes::move_download`] under a job's control.
    pub async fn move_download_with(
        &self,
        from: RemoteRef,
        to: &Path,
        overwrite: bool,
        ctl: &TransferControl,
    ) -> Result<()> {
        let source = self.provider(&from.remote, Role::Transfer).await?;
        let result = transfer::move_down(source.as_ref(), &from, to, overwrite, ctl).await;
        self.forget(&from);
        result
    }
}

fn validate_remote_scheme(scheme: &str) -> Result<()> {
    match scheme.to_ascii_lowercase().as_str() {
        "b2" | "cifs" | "dropbox" | "fs" | "ftp" | "gdrive" | "memory" | "onedrive" | "s3"
        | "sftp" | "smb" | "swift" | "webdav" => Ok(()),
        _ => Err(Error::new(
            ErrorKind::RemoteConfig,
            format!("Remote scheme '{scheme}' is not enabled in Phyle."),
        )),
    }
}

/// A remote object path without its leading and trailing slashes. Spaces are
/// kept: they can begin or end a real name, and OpenDAL no longer trims them.
fn normalize_remote_object_path(path: &str) -> String {
    path.trim_matches('/').to_string()
}

/// The `remote://` URI of `path` on the remote `remote_id`, with the path
/// normalized.
pub fn uri_for(volume_id: &str, path: &str) -> String {
    let path = normalize_remote_object_path(path);

    if path.is_empty() {
        remote_root_uri(volume_id)
    } else {
        format!("{REMOTE_PATH_PREFIX}{volume_id}/{path}")
    }
}

fn lock_error<T>(error: std::sync::PoisonError<T>) -> Error {
    Error::new(
        ErrorKind::RemoteFailed,
        format!("Remote volume state is unavailable: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EntryKind;
    use crate::provider::{At, Measured};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock should be after UNIX epoch")
                .as_nanos();
            let path = std::env::temp_dir()
                .join(format!("phyle-remote-test-{}-{unique}", std::process::id()));
            fs::create_dir_all(&path).expect("test directory should be created");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn fs_config(id: &str, name: &str, root: &Path) -> RemoteConfig {
        RemoteConfig {
            id: id.to_string(),
            name: name.to_string(),
            scheme: "fs".to_string(),
            root: Some(root.to_string_lossy().into_owned()),
            options: HashMap::new(),
        }
    }

    fn add_fs_remote(state: &Remotes, root: &Path) {
        state
            .register(fs_config("test", "Test Remote", root))
            .expect("fs remote should be registered");
    }

    fn at<'a>(state: &'a Remotes, uri: &str) -> At<'a> {
        tauri::async_runtime::block_on(crate::provider::open(state, uri, None, Role::Browse))
            .expect("open the remote item")
    }

    fn remote(path: &str) -> RemoteRef {
        RemoteRef::parse(path).expect("remote path should parse")
    }

    fn phyle_temporary_items(path: &Path) -> Vec<PathBuf> {
        fs::read_dir(path)
            .expect("local test directory should be readable")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".phyle-"))
            .map(|entry| entry.path())
            .collect()
    }

    #[test]
    fn server_key_failures_get_their_own_health() {
        let status = |kind| RemoteStatus::of_check(&Error::new(kind, "password prompt"));

        assert_eq!(
            status(ErrorKind::RemoteHostKeyUnknown),
            RemoteStatus::Untrusted
        );
        assert_eq!(status(ErrorKind::RemoteHostKeyChanged), RemoteStatus::Error);
        assert_eq!(
            status(ErrorKind::RemoteLoginRefused),
            RemoteStatus::AuthRequired
        );
    }

    #[test]
    fn sftp_has_permissions_and_symlinks_and_never_mounts() {
        let config = RemoteConfig {
            id: "box".to_string(),
            name: "Box".to_string(),
            scheme: "sftp".to_string(),
            root: None,
            options: HashMap::from([("password".to_string(), "x".to_string())]),
        };
        let caps = config.capabilities();

        assert!(caps.has_posix_permissions && caps.has_owner_group && caps.has_symlinks);
        assert!(!caps.is_mount_backed && !caps.can_server_side_copy);
    }

    #[test]
    fn smb_copies_on_the_server_but_has_no_permissions_or_mount() {
        let config = RemoteConfig {
            id: "nas".to_string(),
            name: "NAS".to_string(),
            scheme: "smb".to_string(),
            root: None,
            options: HashMap::from([("endpoint".to_string(), "smb://nas".to_string())]),
        };
        let caps = config.capabilities();

        assert!(caps.root_lists_shares);
        let mut share = config.clone();
        share
            .options
            .insert("endpoint".into(), "smb://nas/share".into());
        assert!(!share.capabilities().root_lists_shares);
        assert!(caps.can_server_side_copy && caps.can_stream_media && caps.can_rename);
        assert!(!caps.has_posix_permissions && !caps.has_owner_group && !caps.has_symlinks);
        assert!(!caps.is_mount_backed);
    }

    #[test]
    fn remote_directory_copy_move_and_rename_reject_descendant_targets() {
        let state = Remotes::default();
        let remote_root = TestDir::new();
        let source = remote_root.path().join("Source");
        fs::create_dir(&source).expect("create remote source directory");
        fs::write(source.join("file.txt"), b"data").expect("write remote source file");
        add_fs_remote(&state, remote_root.path());

        for result in [
            tauri::async_runtime::block_on(state.copy(
                remote("remote://test/Source"),
                remote("remote://test/Source/Copy"),
                false,
            )),
            tauri::async_runtime::block_on(state.relocate(
                remote("remote://test/Source"),
                remote("remote://test/Source/Moved"),
                false,
            )),
            tauri::async_runtime::block_on(state.rename(
                remote("remote://test/Source"),
                remote("remote://test/Source/Renamed"),
            )),
        ] {
            assert_eq!(
                result.expect_err("descendant target should fail").kind,
                ErrorKind::InvalidPath
            );
        }

        assert_eq!(
            fs::read(source.join("file.txt")).expect("source remains intact"),
            b"data"
        );
        assert!(!source.join("Copy").exists());
        assert!(!source.join("Moved").exists());
        assert!(!source.join("Renamed").exists());
    }

    #[test]
    fn remote_to_local_overwrite_commits_complete_file_and_cleans_stage() {
        let state = Remotes::default();
        let remote_root = TestDir::new();
        let local_root = TestDir::new();
        fs::write(remote_root.path().join("source.txt"), b"replacement")
            .expect("remote source should be created");
        let destination = local_root.path().join("destination.txt");
        fs::write(&destination, b"original").expect("destination should be created");
        add_fs_remote(&state, remote_root.path());

        tauri::async_runtime::block_on(state.download(
            remote("remote://test/source.txt"),
            &destination,
            true,
        ))
        .expect("remote overwrite should commit");

        assert_eq!(
            fs::read(&destination).expect("replacement should be readable"),
            b"replacement"
        );
        assert!(phyle_temporary_items(local_root.path()).is_empty());
    }

    #[test]
    fn parses_and_formats_remote_paths() {
        let parsed = RemoteRef::parse("remote://server-a/folder/file.txt")
            .expect("remote path should parse");

        assert_eq!(parsed.remote, "server-a");
        assert_eq!(parsed.inner, "folder/file.txt");
        assert_eq!(remote_root_uri("server-a"), "remote://server-a/");
        assert_eq!(
            uri_for("server-a", "/folder/file.txt/"),
            "remote://server-a/folder/file.txt"
        );
        assert!(RemoteRef::parse("remote:///missing-id").is_none());
        assert!(RemoteRef::parse("/local/path").is_none());
    }

    #[test]
    fn validates_remote_volume_config_and_lists_sorted_volumes() {
        let state = Remotes::default();
        let root = TestDir::new();

        state
            .register(fs_config("zeta", "Zeta", root.path()))
            .expect("valid remote should be added");
        state
            .register(fs_config("alpha", "Alpha", root.path()))
            .expect("valid remote should be added");

        let volumes = state.list().expect("volumes should list");
        assert_eq!(
            volumes
                .iter()
                .map(|volume| volume.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Alpha", "Zeta"]
        );
        assert_eq!(volumes[0].path, "remote://alpha/");
        assert_eq!(volumes[0].health.status, RemoteStatus::Unknown);
        assert!(volumes[0].capabilities.can_read);
        assert!(volumes[0].capabilities.has_posix_permissions);
        assert!(volumes[0].capabilities.is_mount_backed);
        let volume_entries = state
            .drive_entries()
            .expect("remote volumes should convert to sidebar entries");
        assert_eq!(volume_entries[0].name, "Alpha");
        assert_eq!(
            volume_entries[0].detail.as_deref(),
            Some("FS • Not checked")
        );
        assert!(volume_entries[0].is_mounted);
        assert_eq!(
            volume_entries[0]
                .health
                .as_ref()
                .map(|health| health.status),
            Some(RemoteStatus::Unknown)
        );
        assert!(volume_entries[0]
            .capabilities
            .as_ref()
            .map(|capabilities| capabilities.can_search_content)
            .unwrap_or(false));

        let invalid = state
            .register(RemoteConfig {
                id: "bad/id".to_string(),
                name: "Bad".to_string(),
                scheme: "fs".to_string(),
                root: Some(root.path().to_string_lossy().into_owned()),
                options: HashMap::new(),
            })
            .expect_err("invalid ids should be rejected");
        assert_eq!(invalid.kind, ErrorKind::RemoteConfig);

        state
            .register(RemoteConfig {
                id: "smb-share".to_string(),
                name: "SMB Share".to_string(),
                scheme: "smb".to_string(),
                root: None,
                options: HashMap::from([(
                    "endpoint".to_string(),
                    "smb://server/share".to_string(),
                )]),
            })
            .expect("SMB remotes should be accepted");

        let unsupported = state
            .register(RemoteConfig {
                id: "bad".to_string(),
                name: "Bad".to_string(),
                scheme: "nfs".to_string(),
                root: Some(root.path().to_string_lossy().into_owned()),
                options: HashMap::new(),
            })
            .expect_err("unsupported schemes should be rejected");
        assert_eq!(unsupported.kind, ErrorKind::RemoteConfig);

        assert!(state.remove("zeta").expect("remote should remove"));
        assert!(!state
            .remove("zeta")
            .expect("missing remote should report false"));
    }

    #[test]
    fn tracks_remote_volumes_released_from_active_set() {
        let state = Remotes::default();
        let root = TestDir::new();

        state
            .register(fs_config("alpha", "Alpha", root.path()))
            .expect("alpha remote should be added");
        state
            .register(fs_config("beta", "Beta", root.path()))
            .expect("beta remote should be added");

        let released = state
            .set_active_ids(HashSet::from(["alpha".to_string(), "beta".to_string()]))
            .expect("initial active set should be accepted");
        assert!(released.is_empty());

        let released = state
            .set_active_ids(HashSet::from(["beta".to_string(), "missing".to_string()]))
            .expect("updated active set should be accepted");
        assert_eq!(
            released
                .iter()
                .map(|config| config.id.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha"]
        );

        let released = state
            .set_active_ids(HashSet::new())
            .expect("empty active set should be accepted");
        assert_eq!(
            released
                .iter()
                .map(|config| config.id.as_str())
                .collect::<Vec<_>>(),
            vec!["beta"]
        );
    }

    #[test]
    fn lists_and_stats_fs_backed_remote_entries() {
        let state = Remotes::default();
        let root = TestDir::new();
        fs::create_dir(root.path().join("Folder")).expect("folder should be created");
        fs::write(root.path().join("Folder").join("nested.md"), b"nested")
            .expect("nested file should be created");
        fs::write(root.path().join("alpha.txt"), b"hello").expect("file should be created");
        {
            use std::os::unix::fs::PermissionsExt;

            fs::set_permissions(
                root.path().join("Folder"),
                fs::Permissions::from_mode(0o750),
            )
            .expect("folder permissions should be set");
            fs::set_permissions(
                root.path().join("alpha.txt"),
                fs::Permissions::from_mode(0o640),
            )
            .expect("file permissions should be set");
        }
        add_fs_remote(&state, root.path());

        let entries = tauri::async_runtime::block_on(at(&state, "remote://test/").list())
            .expect("remote root should list");

        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Folder", "alpha.txt"]
        );
        assert_eq!(entries[0].kind, EntryKind::Directory);
        assert_eq!(entries[0].path, "remote://test/Folder");
        assert_eq!(entries[1].kind, EntryKind::File);
        assert_eq!(entries[1].size, Some(5));

        let metadata =
            tauri::async_runtime::block_on(at(&state, "remote://test/alpha.txt").details())
                .expect("remote file should stat");
        assert_eq!(metadata.kind, EntryKind::File);
        assert_eq!(metadata.size, Some(5));
        assert_eq!(metadata.path, "remote://test/alpha.txt");
        {
            let permissions = metadata
                .permissions
                .expect("remote fs permissions should be exposed");
            assert_eq!(permissions.octal, "640");
            assert!(permissions.owner.read);
            assert!(permissions.owner.write);
            assert!(!permissions.others.read);

            let folder_metadata =
                tauri::async_runtime::block_on(at(&state, "remote://test/Folder").details())
                    .expect("remote folder should stat");
            let folder_permissions = folder_metadata
                .permissions
                .expect("remote folder permissions should be exposed");
            assert_eq!(folder_permissions.octal, "750");
        }
    }

    #[test]
    fn invalidates_remote_directory_and_metadata_cache_after_writes() {
        let state = Remotes::default();
        let root = TestDir::new();
        let local_root = TestDir::new();
        fs::write(root.path().join("cached.txt"), b"old").expect("remote file should be created");
        add_fs_remote(&state, root.path());

        let initial_entries = tauri::async_runtime::block_on(at(&state, "remote://test/").list())
            .expect("remote root should list");
        assert_eq!(initial_entries.len(), 1);

        tauri::async_runtime::block_on(at(&state, "remote://test/New Folder").create_folder())
            .expect("remote folder should be created");
        let refreshed_entries = tauri::async_runtime::block_on(at(&state, "remote://test/").list())
            .expect("remote root should refresh after create");
        assert_eq!(
            refreshed_entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["New Folder", "cached.txt"]
        );

        let initial_metadata =
            tauri::async_runtime::block_on(at(&state, "remote://test/cached.txt").details())
                .expect("remote file should stat");
        assert_eq!(initial_metadata.size, Some(3));

        let local_file = local_root.path().join("cached.txt");
        fs::write(&local_file, b"new content").expect("local replacement should be created");
        tauri::async_runtime::block_on(state.upload(
            &local_file,
            remote("remote://test/cached.txt"),
            true,
            Symlinks::Preserve,
        ))
        .expect("remote file should overwrite");

        let refreshed_metadata =
            tauri::async_runtime::block_on(at(&state, "remote://test/cached.txt").details())
                .expect("remote file metadata should refresh after overwrite");
        assert_eq!(refreshed_metadata.size, Some(11));
    }

    #[test]
    fn invalidates_remote_cache_when_config_is_replaced() {
        let state = Remotes::default();
        let first_root = TestDir::new();
        let second_root = TestDir::new();
        fs::write(first_root.path().join("first.txt"), b"first")
            .expect("first remote file should be created");
        fs::write(second_root.path().join("second.txt"), b"second")
            .expect("second remote file should be created");

        add_fs_remote(&state, first_root.path());
        let initial_entries = tauri::async_runtime::block_on(at(&state, "remote://test/").list())
            .expect("first remote root should list");
        assert_eq!(
            initial_entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["first.txt"]
        );

        add_fs_remote(&state, second_root.path());
        let replaced_entries = tauri::async_runtime::block_on(at(&state, "remote://test/").list())
            .expect("replaced remote root should list");
        assert_eq!(
            replaced_entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["second.txt"]
        );
    }

    #[test]
    fn creates_copies_moves_and_deletes_fs_backed_remote_items() {
        let state = Remotes::default();
        let root = TestDir::new();
        fs::write(root.path().join("source.txt"), b"hello").expect("file should be created");
        add_fs_remote(&state, root.path());

        tauri::async_runtime::block_on(at(&state, "remote://test/New Folder").create_folder())
            .expect("remote folder should be created");
        assert!(root.path().join("New Folder").is_dir());
        fs::write(root.path().join("New Folder").join("nested.txt"), b"nested")
            .expect("nested file should be created");

        tauri::async_runtime::block_on(state.copy(
            remote("remote://test/New Folder"),
            remote("remote://test/Copied Folder"),
            false,
        ))
        .expect("remote folder should copy recursively");
        assert_eq!(
            fs::read(root.path().join("Copied Folder").join("nested.txt"))
                .expect("copied nested file should be readable"),
            b"nested"
        );

        tauri::async_runtime::block_on(state.copy(
            remote("remote://test/source.txt"),
            remote("remote://test/copy.txt"),
            false,
        ))
        .expect("remote file should copy");
        assert_eq!(
            fs::read(root.path().join("copy.txt")).expect("copy should be readable"),
            b"hello"
        );

        let conflict = tauri::async_runtime::block_on(state.copy(
            remote("remote://test/source.txt"),
            remote("remote://test/copy.txt"),
            false,
        ))
        .expect_err("copy should not overwrite without permission");
        assert_eq!(conflict.kind, ErrorKind::Exists);

        fs::write(root.path().join("source.txt"), b"updated").expect("file should be updated");
        tauri::async_runtime::block_on(state.copy(
            remote("remote://test/source.txt"),
            remote("remote://test/copy.txt"),
            true,
        ))
        .expect("remote file should overwrite");
        assert_eq!(
            fs::read(root.path().join("copy.txt")).expect("copy should be readable"),
            b"updated"
        );

        tauri::async_runtime::block_on(state.relocate(
            remote("remote://test/copy.txt"),
            remote("remote://test/moved.txt"),
            false,
        ))
        .expect("remote file should move");
        assert!(!root.path().join("copy.txt").exists());
        assert_eq!(
            fs::read(root.path().join("moved.txt")).expect("moved file should be readable"),
            b"updated"
        );

        tauri::async_runtime::block_on(at(&state, "remote://test/New Folder").delete())
            .expect("remote folder should delete recursively");
        tauri::async_runtime::block_on(at(&state, "remote://test/moved.txt").delete())
            .expect("remote file should delete");
        assert!(!root.path().join("New Folder").exists());
        assert!(!root.path().join("moved.txt").exists());
    }

    #[test]
    fn copies_and_moves_between_local_and_fs_backed_remote_items() {
        let state = Remotes::default();
        let remote_root = TestDir::new();
        let local_root = TestDir::new();
        add_fs_remote(&state, remote_root.path());

        let local_file = local_root.path().join("upload.txt");
        fs::write(&local_file, b"local").expect("local file should be created");

        tauri::async_runtime::block_on(state.upload(
            &local_file,
            remote("remote://test/upload.txt"),
            false,
            Symlinks::Preserve,
        ))
        .expect("local file should copy to remote");
        assert_eq!(
            fs::read(remote_root.path().join("upload.txt"))
                .expect("remote upload should be readable"),
            b"local"
        );

        let conflict = tauri::async_runtime::block_on(state.upload(
            &local_file,
            remote("remote://test/upload.txt"),
            false,
            Symlinks::Preserve,
        ))
        .expect_err("local to remote copy should not overwrite implicitly");
        assert_eq!(conflict.kind, ErrorKind::Exists);

        fs::write(&local_file, b"updated").expect("local file should be updated");
        tauri::async_runtime::block_on(state.upload(
            &local_file,
            remote("remote://test/upload.txt"),
            true,
            Symlinks::Preserve,
        ))
        .expect("local file should overwrite remote file");
        assert_eq!(
            fs::read(remote_root.path().join("upload.txt"))
                .expect("remote upload should be readable"),
            b"updated"
        );

        let local_folder = local_root.path().join("Folder");
        fs::create_dir(&local_folder).expect("local folder should be created");
        fs::write(local_folder.join("nested.txt"), b"nested")
            .expect("nested local file should be created");
        tauri::async_runtime::block_on(state.upload(
            &local_folder,
            remote("remote://test/Uploaded Folder"),
            false,
            Symlinks::Preserve,
        ))
        .expect("local folder should copy to remote");
        assert_eq!(
            fs::read(
                remote_root
                    .path()
                    .join("Uploaded Folder")
                    .join("nested.txt")
            )
            .expect("remote nested file should be readable"),
            b"nested"
        );

        let download_folder = local_root.path().join("Downloaded Folder");
        tauri::async_runtime::block_on(state.download(
            remote("remote://test/Uploaded Folder"),
            &download_folder,
            false,
        ))
        .expect("remote folder should copy to local");
        assert_eq!(
            fs::read(download_folder.join("nested.txt"))
                .expect("downloaded nested file should be readable"),
            b"nested"
        );

        let move_up = local_root.path().join("move-up.txt");
        fs::write(&move_up, b"move up").expect("move source should be created");
        tauri::async_runtime::block_on(state.move_upload(
            &move_up,
            remote("remote://test/move-up.txt"),
            false,
            Symlinks::Preserve,
        ))
        .expect("local file should move to remote");
        assert!(!move_up.exists());
        assert_eq!(
            fs::read(remote_root.path().join("move-up.txt"))
                .expect("moved remote file should be readable"),
            b"move up"
        );

        let move_down = local_root.path().join("move-down.txt");
        tauri::async_runtime::block_on(state.move_download(
            remote("remote://test/move-up.txt"),
            &move_down,
            false,
        ))
        .expect("remote file should move to local");
        assert!(!remote_root.path().join("move-up.txt").exists());
        assert_eq!(
            fs::read(move_down).expect("moved local file should be readable"),
            b"move up"
        );
    }

    #[test]
    fn search_stream_skips_oversized_files_and_honors_cancellation() {
        let state = Remotes::default();
        let remote_root = TestDir::new();
        fs::write(remote_root.path().join("search.txt"), b"0123456789")
            .expect("remote search fixture should be created");
        add_fs_remote(&state, remote_root.path());

        let mut full_read_checkpoints = 0_u8;
        let full = tauri::async_runtime::block_on(
            at(&state, "remote://test/search.txt").read_whole(10, || {
                full_read_checkpoints = full_read_checkpoints.saturating_add(1);
                Ok(())
            }),
        )
        .expect("remote search stream should read the complete file");
        assert_eq!(full.bytes, b"0123456789");
        assert!(!full.truncated);
        assert_eq!(full.total_bytes, 10);
        assert!(full_read_checkpoints >= 4);

        let mut checkpoints = 0_u8;
        let preview = tauri::async_runtime::block_on(
            at(&state, "remote://test/search.txt").read_whole(9, || {
                checkpoints = checkpoints.saturating_add(1);
                Ok(())
            }),
        )
        .expect("oversized remote search file should be skipped");
        assert!(preview.bytes.is_empty());
        assert!(preview.truncated);
        assert_eq!(preview.total_bytes, 10);
        assert_eq!(checkpoints, 2);

        let mut cancellation_checkpoints = 0_u8;
        let error = tauri::async_runtime::block_on(
            at(&state, "remote://test/search.txt").read_whole(10, || {
                cancellation_checkpoints = cancellation_checkpoints.saturating_add(1);
                if cancellation_checkpoints == 4 {
                    Err(Error::new(ErrorKind::Cancelled, "Search cancelled.")
                        .at("remote://test/search.txt".to_string()))
                } else {
                    Ok(())
                }
            }),
        )
        .expect_err("remote stream should observe cancellation after receiving data");
        assert_eq!(error.kind, ErrorKind::Cancelled);
        assert_eq!(cancellation_checkpoints, 4);
    }

    #[test]
    fn reads_materializes_and_measures_remote_items() {
        let state = Remotes::default();
        let remote_root = TestDir::new();
        fs::create_dir(remote_root.path().join("Folder")).expect("folder should be created");
        fs::write(
            remote_root.path().join("Folder").join("nested.txt"),
            b"nested",
        )
        .expect("nested file should be created");
        fs::write(remote_root.path().join("preview.txt"), b"hello remote")
            .expect("preview file should be created");
        add_fs_remote(&state, remote_root.path());

        let preview =
            tauri::async_runtime::block_on(at(&state, "remote://test/preview.txt").read_head(5))
                .expect("remote preview should read prefix");
        assert_eq!(preview.bytes, b"hello");
        assert!(preview.truncated);
        assert_eq!(preview.total_bytes, 12);

        let sum = tauri::async_runtime::block_on(crate::preview::checksum(
            &state,
            "remote://test/preview.txt".to_string(),
        ))
        .expect("a remote file's checksum");
        assert_eq!(
            (sum.hash.as_str(), sum.bytes),
            (
                "14feba111828019cfa60b7ce26e6999ba18fdc717bb2c20e47e191ba669a169c",
                12
            )
        );
        let folder = tauri::async_runtime::block_on(crate::preview::checksum(
            &state,
            "remote://test/Folder".to_string(),
        ))
        .expect_err("a folder has no checksum");
        assert_eq!(folder.kind, ErrorKind::NotAFile);

        let materialized =
            tauri::async_runtime::block_on(at(&state, "remote://test/preview.txt").materialize())
                .expect("remote file should materialize");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&materialized).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(materialized.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::read(&materialized).expect("materialized file should be readable"),
            b"hello remote"
        );
        let _ = fs::remove_dir_all(
            materialized
                .parent()
                .expect("materialized file should have parent"),
        );

        let mut measure = Measured::default();
        let job = crate::jobs::JobCtx::detached(crate::jobs::Jobs::default(), None);
        tauri::async_runtime::block_on(at(&state, "remote://test/").measure(
            &job,
            &mut measure,
            |_, _| {},
        ))
        .expect("the remote folder should measure");
        assert_eq!(measure.files, 2);
        assert_eq!(measure.directories, 2);
        assert_eq!(measure.logical_bytes, 18);
    }

    #[test]
    fn copies_and_moves_between_remote_volumes() {
        let state = Remotes::default();
        let left_root = TestDir::new();
        let right_root = TestDir::new();
        fs::write(left_root.path().join("source.txt"), b"left")
            .expect("left source should be created");
        fs::create_dir(left_root.path().join("Folder")).expect("left folder should be created");
        fs::write(
            left_root.path().join("Folder").join("nested.txt"),
            b"nested",
        )
        .expect("left nested file should be created");
        state
            .register(fs_config("left", "Left", left_root.path()))
            .expect("left remote should be added");
        state
            .register(fs_config("right", "Right", right_root.path()))
            .expect("right remote should be added");

        tauri::async_runtime::block_on(state.copy(
            remote("remote://left/Folder"),
            remote("remote://right/Copied Folder"),
            false,
        ))
        .expect("cross-remote folder should copy recursively");
        assert_eq!(
            fs::read(right_root.path().join("Copied Folder").join("nested.txt"))
                .expect("cross-remote nested file should be readable"),
            b"nested"
        );

        tauri::async_runtime::block_on(state.copy(
            remote("remote://left/source.txt"),
            remote("remote://right/copy.txt"),
            false,
        ))
        .expect("cross-remote file should copy");
        assert_eq!(
            fs::read(right_root.path().join("copy.txt"))
                .expect("cross-remote copied file should be readable"),
            b"left"
        );

        let conflict = tauri::async_runtime::block_on(state.copy(
            remote("remote://left/source.txt"),
            remote("remote://right/copy.txt"),
            false,
        ))
        .expect_err("cross-remote copy should not overwrite implicitly");
        assert_eq!(conflict.kind, ErrorKind::Exists);

        fs::write(left_root.path().join("source.txt"), b"updated")
            .expect("left source should update");
        tauri::async_runtime::block_on(state.copy(
            remote("remote://left/source.txt"),
            remote("remote://right/copy.txt"),
            true,
        ))
        .expect("cross-remote file should overwrite");
        assert_eq!(
            fs::read(right_root.path().join("copy.txt"))
                .expect("cross-remote overwritten file should be readable"),
            b"updated"
        );

        tauri::async_runtime::block_on(state.relocate(
            remote("remote://left/source.txt"),
            remote("remote://right/moved.txt"),
            false,
        ))
        .expect("cross-remote file should move");
        assert!(!left_root.path().join("source.txt").exists());
        assert_eq!(
            fs::read(right_root.path().join("moved.txt"))
                .expect("cross-remote moved file should be readable"),
            b"updated"
        );
    }
}
