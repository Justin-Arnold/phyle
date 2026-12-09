//! Commands for remotes.

use tauri::State;

use crate::db::Db;
use crate::error::Result;
use crate::paths;
use crate::preview::MediaServer;
use crate::provider::sftp::identities::{self, Identities};
use crate::provider::sftp::known_hosts::HostKey;
use crate::remote::{manage, RemoteConfig, RemoteInfo, RemoteRelease, Remotes};

#[tauri::command]
#[specta::specta]
pub async fn remote_save(
    config: RemoteConfig,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
) -> Result<RemoteInfo> {
    manage::save(&remotes, &store, config).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_delete(
    id: String,
    remotes: State<'_, Remotes>,
    media: State<'_, MediaServer>,
    store: State<'_, Db>,
) -> Result<bool> {
    manage::delete(&remotes, &media, &store, id).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_test(
    id: String,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
) -> Result<RemoteInfo> {
    manage::test(&remotes, &store, id).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_set_open(
    ids: Vec<String>,
    remotes: State<'_, Remotes>,
    media: State<'_, MediaServer>,
) -> Result<Vec<RemoteRelease>> {
    manage::set_open(&remotes, &media, ids).await
}

/// Where the remote `id` opens, as a URI: an SFTP remote without a folder
/// opens at the login folder, and every other remote at its root.
#[tauri::command]
#[specta::specta]
pub async fn remote_home(id: String, remotes: State<'_, Remotes>) -> Result<String> {
    remotes.home(&id).await
}

/// The SFTP server key waiting to be trusted for the remote `id`, after a
/// connection failed with `remote_host_key_unknown`.
#[tauri::command]
#[specta::specta]
pub fn remote_host_key(id: String, remotes: State<'_, Remotes>) -> Option<HostKey> {
    remotes.host_keys().pending(&id)
}

/// Records the waiting server key for the remote `id` in `known_hosts`, if
/// it's still the one with `fingerprint`, the one the user was shown.
#[tauri::command]
#[specta::specta]
pub fn remote_trust_host_key(
    id: String,
    fingerprint: String,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    remotes.host_keys().trust(&id, &fingerprint)
}

/// The keys an SFTP server could be signed in to with: the agent's that the
/// SSH settings name for `server`, and the key files in `~/.ssh`. Nothing is
/// signed, so the agent doesn't ask.
#[tauri::command]
#[specta::specta]
pub async fn ssh_identities(server: String) -> Result<Identities> {
    identities::list(&server, &paths::home()?.join(".ssh")).await
}
