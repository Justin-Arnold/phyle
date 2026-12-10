//! Phyle's backend.
//!
//! Shared by every area:
//! - [`error`]: the [`error::Error`] every command returns, and its kinds.
//! - [`model`]: entries, drives, batch reports and progress, as the UI sees them.
//! - [`events`]: the events emitted to the UI, their names and payloads.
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
//! - [`provider`]: every place files live, behind one trait.
//! - [`remote`]: remotes and their files.
//! - [`api`]: the commands the UI invokes, one file per area.
//! - [`ipc`]: the commands and events together, as the app serves them and
//!   as the new UI's TypeScript bindings describe them.

// Several commands and archive helpers take many arguments, one for each
// thing the UI sends.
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
pub mod ipc;
pub mod jobs;
pub mod launch;
pub mod location;
pub mod model;
pub mod network;
pub mod paths;
pub mod preview;
pub mod provider;
pub mod remote;
pub mod search;
pub mod transfer;

use tauri::Manager;

use db::Db;
use desktop::FolderWatch;
use std::sync::Arc;

use jobs::queue::{AppEmitter, AppRunner};
use jobs::{Jobs, Queue};
use launch::EditSync;
use network::Discovery;
use preview::MediaServer;
use provider::listing::Listings;
use remote::Remotes;
use search::NameIndex;

pub fn run() {
    let ipc = ipc::builder();

    tauri::Builder::default()
        .manage(Remotes::default())
        .manage(Listings::default())
        .manage(EditSync::default())
        .manage(NameIndex::default())
        .manage(Jobs::default())
        .manage(MediaServer::default())
        .manage(FolderWatch::default())
        .manage(Discovery::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_drag::init())
        .invoke_handler(ipc.invoke_handler())
        .setup(move |app| {
            ipc.mount_events(app);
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
            let handle = app.handle().clone();
            app.manage(Queue::new(
                Arc::new(AppRunner::new(handle.clone())),
                Arc::new(AppEmitter::new(handle)),
                app.state::<Jobs>().inner().clone(),
            ));
            sweep_connections(app.handle().clone());
            desktop::buttons::watch(app.handle().clone());
            desktop::window::open(app)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build Phyle desktop application")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                stop_jobs_before_exit(app, &api);
            }
        });
}

/// How long closing waits for jobs to stop and clean up.
const CLOSING_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Holds the exit while jobs are working: they're cancelled, so staged
/// writes are thrown away and root's scripts stop, then the app exits. The
/// next start shows them as interrupted.
fn stop_jobs_before_exit(app: &tauri::AppHandle, api: &tauri::ExitRequestApi) {
    let Some(queue) = app.try_state::<Queue>() else {
        return;
    };
    // Once closing has waited, the exit goes ahead whatever is left.
    if queue.is_closing() || !queue.is_busy() {
        return;
    }

    api.prevent_exit();
    let queue = queue.inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        queue.shutdown(CLOSING_GRACE).await;
        app.exit(0);
    });
}

/// Drops remote connections nothing has used for a while, once a minute.
fn sweep_connections(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut ticks = tokio::time::interval(provider::registry::SWEEP_EVERY);
        loop {
            ticks.tick().await;
            app.state::<Remotes>().sweep_connections();
        }
    });
}
