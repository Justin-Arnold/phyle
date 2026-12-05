//! Phyle's backend.
//!
//! Shared by every area:
//! - [`error`]: the [`error::Error`] every command returns, and its kinds.
//! - [`model`]: entries, drives, batch reports and progress, as the UI sees them.
//! - [`events`]: names of the events emitted to the UI.
//! - [`paths`]: home and `~` expansion, destination checks, fresh child names.
//! - [`location`]: whether a path is local, inside an archive or on a remote.
//! - [`jobs`]: cancel and pause, progress events, blocking work.
//!
//! Areas:
//! - [`backend`]: the local filesystem, directly or through sudo.
//! - [`copier`]: the local copy and move engine.
//! - [`transfer`]: batch copy, move, delete and restore across locations.
//! - [`archive`]: browsing, creating and extracting archives.
//! - [`search`]: name and content search.
//! - [`preview`]: text and media previews, checksums, the media server.
//! - [`db`]: favorites, tags, recents, the job journal, settings, remotes.
//! - [`drives`]: drives to mount, unlock and eject, and storage speed.
//! - [`launch`]: opening items in apps, editors, tools and terminals.
//! - [`desktop`]: clipboard, folder watching, git, folder compare, sizes,
//!   the window.
//! - [`remote`]: remotes and their files.
//! - [`api`]: the commands the UI invokes, one file per area.

// Several commands and archive helpers take many arguments; the provider
// layer replaces them with request structs.
#![allow(clippy::too_many_arguments)]

pub mod api;
pub mod archive;
pub mod backend;
pub mod copier;
pub mod db;
pub mod desktop;
pub mod drives;
pub mod error;
pub mod events;
pub mod jobs;
pub mod launch;
pub mod location;
pub mod model;
pub mod paths;
pub mod preview;
pub mod remote;
pub mod search;
pub mod transfer;

use tauri::Manager;

use db::Db;
use desktop::FolderWatch;
use jobs::Jobs;
use launch::EditSync;
use preview::MediaServer;
use remote::Remotes;
use search::NameIndex;

pub fn run() {
    tauri::Builder::default()
        .manage(Remotes::default())
        .manage(EditSync::default())
        .manage(NameIndex::default())
        .manage(Jobs::default())
        .manage(MediaServer::default())
        .manage(FolderWatch::default())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let db = Db::open().map_err(|error| std::io::Error::other(error.message))?;
            let remotes = app.state::<Remotes>();

            for config in db
                .remote_configs()
                .map_err(|error| std::io::Error::other(error.message))?
            {
                remotes
                    .register(config)
                    .map_err(|error| std::io::Error::other(error.message))?;
            }

            app.manage(db);
            desktop::window::restore(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            api::files::folder_list,
            api::files::folder_home,
            api::files::folder_create,
            api::files::file_create,
            api::files::entry_details,
            api::files::entry_rename,
            api::files::entry_chmod,
            api::files::paths_same_device,
            api::files::items_copy,
            api::files::items_move,
            api::files::items_delete,
            api::files::items_restore,
            api::jobs::job_cancel,
            api::jobs::job_pause,
            api::jobs::job_resume,
            api::archive::archive_create,
            api::archive::archive_extract,
            api::search::search_run,
            api::preview::preview_text,
            api::preview::preview_bytes,
            api::preview::preview_stream_url,
            api::preview::checksum_file,
            api::preview::checksum_compare,
            api::library::favorites_list,
            api::library::favorite_add,
            api::library::favorite_remove,
            api::library::favorite_move,
            api::library::groups_list,
            api::library::group_add,
            api::library::group_remove,
            api::library::tags_list,
            api::library::tags_set,
            api::library::tags_move,
            api::library::recents_list,
            api::library::recents_push,
            api::library::recents_remove,
            api::library::recents_clear,
            api::library::journal_list,
            api::library::journal_put,
            api::library::journal_prune,
            api::library::settings_load,
            api::library::settings_save,
            api::library::window_size_load,
            api::library::window_size_save,
            api::drives::drives_list,
            api::drives::drive_mount,
            api::drives::drive_unlock,
            api::drives::drive_eject,
            api::launch::launch_default,
            api::launch::launch_choices,
            api::launch::launch_with,
            api::launch::launch_editor,
            api::launch::launch_tool,
            api::launch::launch_reveal,
            api::launch::launch_terminal,
            api::desktop::folders_compare,
            api::desktop::git_info,
            api::desktop::watch_folders,
            api::desktop::clipboard_put_files,
            api::desktop::clipboard_get_files,
            api::desktop::items_measure,
            api::desktop::app_quit,
            api::remote::remote_save,
            api::remote::remote_delete,
            api::remote::remote_test,
            api::remote::remote_set_open,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Phyle desktop application");
}
