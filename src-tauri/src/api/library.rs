//! Commands for what Phyle keeps in its database: bookmarks and their groups,
//! tags, recent locations, the job journal, settings, the window size and
//! the UI's keyed preferences.
//!
//! Each runs on the blocking thread pool through [`Db::in_background`]. A
//! synchronous command would run on the main thread, which also carries
//! every other command and event, so a commit waiting seconds on a busy disk
//! would freeze the whole window, Cancel included.

use std::collections::HashMap;

use serde_json::Value;
use tauri::State;

use crate::db::{
    Bookmark, BookmarkGroup, Db, FavoriteChange, JournalEntry, JournalPage, LogLine, NewBookmark,
    PrefKey, Recent, TagShift,
};
use crate::error::Result;
use crate::jobs::{queue::JournalChanged, Queue};
use crate::launch::capture::Captures;

#[tauri::command]
#[specta::specta]
pub async fn favorites_list(store: State<'_, Db>) -> Result<Vec<Bookmark>> {
    store.in_background(Db::bookmarks).await
}

#[tauri::command]
#[specta::specta]
pub async fn favorites_change(
    change: FavoriteChange,
    store: State<'_, Db>,
) -> Result<Vec<Bookmark>> {
    store
        .in_background(move |db| db.change_favorites(change))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn favorite_add(favorite: NewBookmark, store: State<'_, Db>) -> Result<Bookmark> {
    store
        .in_background(move |db| db.add_bookmark(favorite))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn favorite_rename(id: String, name: String, store: State<'_, Db>) -> Result<Bookmark> {
    store
        .in_background(move |db| db.rename_bookmark(id, name))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn favorite_remove(id: String, store: State<'_, Db>) -> Result<()> {
    store.in_background(move |db| db.remove_bookmark(id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn favorite_move(
    id: String,
    target_group_id: Option<String>,
    target_index: i64,
    store: State<'_, Db>,
) -> Result<Vec<Bookmark>> {
    store
        .in_background(move |db| db.move_bookmark(id, target_group_id, target_index))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn groups_list(store: State<'_, Db>) -> Result<Vec<BookmarkGroup>> {
    store.in_background(Db::bookmark_groups).await
}

#[tauri::command]
#[specta::specta]
pub async fn group_add(name: String, store: State<'_, Db>) -> Result<BookmarkGroup> {
    store.in_background(move |db| db.add_group(name)).await
}

#[tauri::command]
#[specta::specta]
pub async fn group_rename(id: String, name: String, store: State<'_, Db>) -> Result<BookmarkGroup> {
    store
        .in_background(move |db| db.rename_group(id, name))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn group_remove(id: String, store: State<'_, Db>) -> Result<()> {
    store.in_background(move |db| db.remove_group(id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn tags_list(store: State<'_, Db>) -> Result<HashMap<String, String>> {
    store.in_background(|db| Ok(db.tags())).await
}

/// Tags every path with `color`, or clears their tags when it is `None`.
/// Stops at the first path that fails.
#[tauri::command]
#[specta::specta]
pub async fn tags_set(
    paths: Vec<String>,
    color: Option<String>,
    store: State<'_, Db>,
) -> Result<()> {
    store
        .in_background(move |db| {
            paths
                .into_iter()
                .try_for_each(|path| db.set_tag(path, color.clone()))
        })
        .await
}

/// Carries each tag to where its item moved. Stops at the first that fails.
#[tauri::command]
#[specta::specta]
pub async fn tags_move(moves: Vec<TagShift>, store: State<'_, Db>) -> Result<()> {
    store
        .in_background(move |db| {
            moves
                .iter()
                .try_for_each(|tag| db.move_tag(&tag.from, &tag.to))
        })
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn recents_list(store: State<'_, Db>) -> Result<Vec<Recent>> {
    store.in_background(Db::recents).await
}

#[tauri::command]
#[specta::specta]
pub async fn recents_push(path: String, name: String, store: State<'_, Db>) -> Result<()> {
    store
        .in_background(move |db| db.push_recent(path, name))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn recents_remove(path: String, store: State<'_, Db>) -> Result<()> {
    store.in_background(move |db| db.remove_recent(path)).await
}

#[tauri::command]
#[specta::specta]
pub async fn recents_clear(store: State<'_, Db>) -> Result<()> {
    store.in_background(Db::clear_recents).await
}

/// The newest `limit` journal entries, newest first: what the Log shows.
#[tauri::command]
#[specta::specta]
pub async fn journal_list(limit: u32, store: State<'_, Db>) -> Result<JournalPage> {
    store.in_background(move |db| db.journal_list(limit)).await
}

/// Clears eligible history and returns the newest surviving entries.
#[tauri::command]
#[specta::specta]
pub async fn journal_clear(
    runs: State<'_, Captures>,
    limit: u32,
    store: State<'_, Db>,
    queue: State<'_, Queue>,
) -> Result<JournalPage> {
    let queue = queue.inner().clone();
    let runs = runs.inner().clone();
    store
        .in_background(move |db| {
            queue.flush_journal()?;
            let page = db.journal_clear(limit)?;
            runs.reconcile(db);
            Ok(page)
        })
        .await
}

/// Logs something done at once rather than as a job, such as a rename.
#[tauri::command]
#[specta::specta]
pub async fn journal_log(
    runs: State<'_, Captures>,
    line: LogLine,
    store: State<'_, Db>,
    app: tauri::AppHandle,
) -> Result<JournalEntry> {
    let runs = runs.inner().clone();
    let entry = store
        .in_background(move |db| {
            let entry = db.journal_log(line)?;
            runs.reconcile(db);
            Ok(entry)
        })
        .await?;
    crate::events::emit(&app, JournalChanged);
    Ok(entry)
}

/// The JSON saved under `key`, or `null` if nothing was saved there.
#[tauri::command]
#[specta::specta]
pub async fn prefs_load(key: PrefKey, store: State<'_, Db>) -> Result<Option<Value>> {
    store.in_background(move |db| db.pref(key)).await
}

/// Replaces what is saved under `key` with `value`.
#[tauri::command]
#[specta::specta]
pub async fn prefs_save(key: PrefKey, value: Value, store: State<'_, Db>) -> Result<()> {
    store
        .in_background(move |db| db.save_pref(key, value))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn backup_settings(store: State<'_, Db>) -> Result<crate::db::BackupSettings> {
    store.in_background(Db::backup_settings).await
}

#[tauri::command]
#[specta::specta]
pub async fn backup_settings_save(
    folder: Option<String>,
    keep: u32,
    store: State<'_, Db>,
) -> Result<crate::db::BackupSettings> {
    store
        .in_background(move |db| db.set_backup_settings(folder, keep))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn backup_folder_choose(app: tauri::AppHandle) -> Result<Option<String>> {
    choose_folder(app, "Choose a folder for migration backups").await
}

pub(super) async fn choose_folder(
    app: tauri::AppHandle,
    title: &'static str,
) -> Result<Option<String>> {
    use crate::error::{Error, ErrorKind};
    let (send, receive) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = send.send(crate::db::recovery::select_folder(title));
    })
    .map_err(|e| Error::new(ErrorKind::Io, e.to_string()))?;
    receive
        .await
        .map_err(|e| Error::new(ErrorKind::Io, e.to_string()))
}
