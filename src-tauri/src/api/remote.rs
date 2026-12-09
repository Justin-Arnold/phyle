//! Commands for remotes.

use tauri::State;

use crate::db::Db;
use crate::error::Result;
use crate::preview::MediaServer;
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
