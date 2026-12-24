//! Commands for folders, entries and batches of items.

use tauri::ipc::Channel;
use tauri::State;

use crate::db::Db;
use crate::error::{Error, ErrorKind, Result};
use crate::model::EntryDetails;
use crate::paths;
use crate::provider::listing::{self, ListingBatch, Listings};
use crate::remote::Remotes;
use crate::transfer;

/// Lists a folder as the listing `listing`, sending its entries through
/// `batches` as they arrive, unsorted and tagged, and then a last message
/// marked done. It fails when the folder can't be listed, sends nothing for
/// 30 seconds, or is stopped with `folder_list_stop`.
/// A quiet listing never prompts for a remote sign-in.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
#[specta::specta]
pub async fn folder_list(
    path: String,
    sudo_password: Option<String>,
    listing: String,
    batches: Channel<ListingBatch>,
    quiet: bool,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
    listings: State<'_, Listings>,
) -> Result<()> {
    let work = listing::serve(
        &remotes,
        &listings,
        path,
        sudo_password,
        &listing,
        |mut entries, done| {
            store.tag_entries(&mut entries);
            batches
                .send(ListingBatch { entries, done })
                .map_err(|error| {
                    Error::new(
                        ErrorKind::Io,
                        format!("The listing couldn't reach the window: {error}"),
                    )
                })
        },
    );
    if quiet {
        crate::provider::prompt::quietly(work).await
    } else {
        work.await
    }
}

/// Stops the listing `listing`, even one that hasn't started yet.
#[tauri::command]
#[specta::specta]
pub async fn folder_list_stop(listing: String, listings: State<'_, Listings>) -> Result<()> {
    listings.stop(&listing);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn folder_home() -> Result<String> {
    paths::home().map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
#[specta::specta]
pub async fn folder_create(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::create_folder(&remotes, path, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn file_create(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::create_file(&remotes, path, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_exists(path: String, remotes: State<'_, Remotes>) -> Result<bool> {
    crate::provider::prompt::quietly(transfer::entry_exists(&remotes, path)).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_details(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<EntryDetails> {
    transfer::details(&remotes, path, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_rename(
    from: String,
    to: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::rename(&remotes, from, to, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_chmod(
    path: String,
    mode: u32,
    recursive: bool,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::chmod(&remotes, path, mode, recursive, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn paths_same_device(
    paths: Vec<String>,
    target_directory: String,
    remotes: State<'_, Remotes>,
) -> Result<bool> {
    transfer::same_device(&remotes, paths, target_directory).await
}
