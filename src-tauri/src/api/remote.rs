//! Commands for remotes.

use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::db::{Db, RemoteDependents};
use crate::error::Result;
use crate::events;
use crate::jobs::Queue;
use crate::launch::EditSync;
use crate::network;
use crate::paths;
use crate::preview::MediaServer;
use crate::provider::sftp::identities::{self, Identities};
use crate::provider::sftp::known_hosts::HostKey;
use crate::remote::manage::{self, Around};
use crate::remote::prompts::Prompts;
use crate::remote::{
    RemoteChanges, RemoteConfig, RemoteInfo, RemoteRelease, RemoteSettings, Remotes, RemotesChanged,
};

/// Adds a new remote, after checking it connects. A remote whose id is
/// taken is refused with `remote_exists`.
#[tauri::command]
#[specta::specta]
pub async fn remote_add(
    config: RemoteConfig,
    app: AppHandle,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
) -> Result<RemoteInfo> {
    let info = manage::add(&remotes, &store, config).await?;
    changed(&app);
    Ok(info)
}

/// The saved remote `id`'s settings, for editing. Secrets are never sent:
/// the options that have one saved are named instead.
#[tauri::command]
#[specta::specta]
pub fn remote_get(id: String, store: State<'_, Db>) -> Result<RemoteSettings> {
    manage::get(&store, &id)
}

/// Edits the saved remote `id`: see [`manage::update`]. Refused with
/// `remote_busy` while a job on it stops the edit.
#[tauri::command]
#[specta::specta]
pub async fn remote_update(
    id: String,
    changes: RemoteChanges,
    app: AppHandle,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
    queue: State<'_, Queue>,
    media: State<'_, MediaServer>,
    edit_sync: State<'_, EditSync>,
) -> Result<RemoteInfo> {
    let around = Around {
        queue: &queue,
        media: &media,
        edit_sync: &edit_sync,
    };
    let info = manage::update(&remotes, &store, &around, &id, changes).await?;
    changed(&app);
    Ok(info)
}

/// Removes the remote `id`, with its favourites, recent places and tags.
/// Refused with `remote_busy` while a job on it runs.
#[tauri::command]
#[specta::specta]
pub async fn remote_delete(
    id: String,
    app: AppHandle,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
    queue: State<'_, Queue>,
    media: State<'_, MediaServer>,
    edit_sync: State<'_, EditSync>,
) -> Result<bool> {
    let around = Around {
        queue: &queue,
        media: &media,
        edit_sync: &edit_sync,
    };
    let removed = manage::delete(&remotes, &store, &around, &id).await?;
    changed(&app);
    Ok(removed)
}

/// How many favourites, recent places and tags go with the remote `id` when
/// it's removed.
#[tauri::command]
#[specta::specta]
pub fn remote_dependents(id: String, store: State<'_, Db>) -> Result<RemoteDependents> {
    manage::dependents(&store, &id)
}

/// Tells the window the saved remotes changed, and says again which servers
/// on the network are saved, once any SFTP remote's SSH settings are read.
fn changed(app: &AppHandle) {
    events::emit(app, RemotesChanged);
    network::announce(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move { network::learn_ssh_hosts(&app).await });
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

/// Answers the questions `request` a server asked at a login, or cancels
/// them with no answers. False when nothing waits for them any more.
#[tauri::command]
#[specta::specta]
pub fn remote_answer(
    request: u32,
    answers: Option<Vec<String>>,
    prompts: State<'_, Arc<Prompts>>,
) -> bool {
    prompts.answer(request, answers)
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
