//! Commands for what Phyle keeps in its database: bookmarks and their groups,
//! tags, recent locations, the job journal, settings, the window size and
//! the UI's keyed preferences.

use std::collections::HashMap;

use serde_json::Value;
use tauri::State;

use crate::db::{
    Bookmark, BookmarkGroup, Db, JournalEntry, JournalUpdate, NewBookmark, PrefKey, Recent,
    TagShift, WindowSize,
};
use crate::error::Result;

#[tauri::command]
#[specta::specta]
pub fn favorites_list(store: State<'_, Db>) -> Result<Vec<Bookmark>> {
    store.bookmarks()
}

#[tauri::command]
#[specta::specta]
pub fn favorite_add(favorite: NewBookmark, store: State<'_, Db>) -> Result<Bookmark> {
    store.add_bookmark(favorite)
}

#[tauri::command]
#[specta::specta]
pub fn favorite_remove(id: String, store: State<'_, Db>) -> Result<()> {
    store.remove_bookmark(id)
}

#[tauri::command]
#[specta::specta]
pub fn favorite_move(
    id: String,
    target_group_id: Option<String>,
    target_index: i64,
    store: State<'_, Db>,
) -> Result<Vec<Bookmark>> {
    store.move_bookmark(id, target_group_id, target_index)
}

#[tauri::command]
#[specta::specta]
pub fn groups_list(store: State<'_, Db>) -> Result<Vec<BookmarkGroup>> {
    store.bookmark_groups()
}

#[tauri::command]
#[specta::specta]
pub fn group_add(name: String, store: State<'_, Db>) -> Result<BookmarkGroup> {
    store.add_group(name)
}

#[tauri::command]
#[specta::specta]
pub fn group_remove(id: String, store: State<'_, Db>) -> Result<()> {
    store.remove_group(id)
}

#[tauri::command]
#[specta::specta]
pub fn tags_list(store: State<'_, Db>) -> Result<HashMap<String, String>> {
    Ok(store.tags())
}

/// Tags every path with `color`, or clears their tags when it is `None`.
/// Stops at the first path that fails.
#[tauri::command]
#[specta::specta]
pub fn tags_set(paths: Vec<String>, color: Option<String>, store: State<'_, Db>) -> Result<()> {
    paths
        .into_iter()
        .try_for_each(|path| store.set_tag(path, color.clone()))
}

/// Carries each tag to where its item moved. Stops at the first that fails.
#[tauri::command]
#[specta::specta]
pub fn tags_move(moves: Vec<TagShift>, store: State<'_, Db>) -> Result<()> {
    moves
        .iter()
        .try_for_each(|tag| store.move_tag(&tag.from, &tag.to))
}

#[tauri::command]
#[specta::specta]
pub fn recents_list(store: State<'_, Db>) -> Result<Vec<Recent>> {
    store.recents()
}

#[tauri::command]
#[specta::specta]
pub fn recents_push(path: String, name: String, store: State<'_, Db>) -> Result<()> {
    store.push_recent(path, name)
}

#[tauri::command]
#[specta::specta]
pub fn recents_remove(path: String, store: State<'_, Db>) -> Result<()> {
    store.remove_recent(path)
}

#[tauri::command]
#[specta::specta]
pub fn recents_clear(store: State<'_, Db>) -> Result<()> {
    store.clear_recents()
}

#[tauri::command]
#[specta::specta]
pub fn journal_list(store: State<'_, Db>) -> Result<Vec<JournalEntry>> {
    store.journal()
}

#[tauri::command]
#[specta::specta]
pub fn journal_put(entry: JournalUpdate, store: State<'_, Db>) -> Result<JournalEntry> {
    store.put_journal_entry(entry)
}

#[tauri::command]
#[specta::specta]
pub fn journal_prune(store: State<'_, Db>) -> Result<u64> {
    store.prune_journal()
}

#[tauri::command]
#[specta::specta]
pub fn settings_load(store: State<'_, Db>) -> Result<Option<Value>> {
    store.settings()
}

#[tauri::command]
#[specta::specta]
pub fn settings_save(settings: Value, store: State<'_, Db>) -> Result<()> {
    store.save_settings(settings)
}

#[tauri::command]
#[specta::specta]
pub fn window_size_load(store: State<'_, Db>) -> Result<Option<WindowSize>> {
    store.window_size()
}

#[tauri::command]
#[specta::specta]
pub fn window_size_save(width: f64, height: f64, store: State<'_, Db>) -> Result<()> {
    store.save_window_size(WindowSize::now(width, height))
}

/// The JSON saved under `key`, or `null` if nothing was saved there.
#[tauri::command]
#[specta::specta]
pub fn prefs_load(key: PrefKey, store: State<'_, Db>) -> Result<Option<Value>> {
    store.pref(key)
}

/// Replaces what is saved under `key` with `value`.
#[tauri::command]
#[specta::specta]
pub fn prefs_save(key: PrefKey, value: Value, store: State<'_, Db>) -> Result<()> {
    store.save_pref(key, value)
}
