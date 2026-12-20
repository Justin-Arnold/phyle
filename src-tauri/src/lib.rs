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
pub mod disk;
pub mod drives;
pub mod error;
pub mod events;
mod identity;
pub mod ipc;
pub mod jobs;
pub mod launch;
pub mod location;
pub mod model;
pub mod network;
pub mod opened;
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

use jobs::queue::{
    AppEmitter, AppRunner, DbJournal, Journal, JournalChanged, NoJournal, TagsMoved,
};
use jobs::{Jobs, Queue};
use launch::EditSync;
use network::Discovery;
use preview::MediaServer;
use provider::listing::Listings;
use remote::Remotes;
use search::NameIndex;

pub fn run() {
    if disk::activity::helper() {
        return;
    }
    if let Some(status) = db::recovery::command(std::env::args_os().skip(1).collect()) {
        std::process::exit(status);
    }
    let ipc = ipc::builder();

    tauri::Builder::default()
        .manage(Remotes::default())
        .manage(Listings::default())
        .manage(EditSync::default())
        .manage(launch::capture::Captures::default())
        .manage(NameIndex::default())
        .manage(disk::Scans::default())
        .manage(disk::media::MediaSearch::default())
        .manage(disk::duplicates::Comparisons::default())
        .manage(Jobs::default())
        .manage(MediaServer::default())
        .manage(FolderWatch::default())
        .manage(Discovery::default())
        .manage(desktop::QuitGate::default())
        .manage(desktop::Shows::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_drag::init())
        .invoke_handler(ipc.invoke_handler())
        .setup(move |app| {
            ipc.mount_events(app);
            let given = desktop::shows::given_paths(std::env::args_os().skip(1));
            let db = match Db::start() {
                Ok(db::Startup::Owner(store)) => store,
                Ok(db::Startup::Handoff(socket)) => hand_off(&socket, &given),
                Err(error) => db::recovery::opening_failed(error),
            };
            launch::upgrade_defaults(&db).map_err(|error| std::io::Error::other(error.message))?;
            app.state::<desktop::Shows>()
                .add(given.iter().filter_map(|path| desktop::Show::given(path)));
            std::thread::Builder::new()
                .name("phyle-sweep".into())
                .spawn(opened::sweep)?;
            let handle = app.handle().clone();
            desktop::instance::listen(&db.handoff_socket(), move |token, paths| {
                let shows = paths.iter().filter_map(|path| desktop::Show::given(path));
                desktop::shows::deliver(&handle, shows.collect(), token);
            })?;
            let remotes = app.state::<Remotes>();

            for config in db
                .remote_configs()
                .map_err(|error| std::io::Error::other(error.message))?
            {
                remotes
                    .register(config)
                    .map_err(|error| std::io::Error::other(error.message))?;
            }

            let journal: Arc<dyn Journal> = match db.journal_writer() {
                Ok(writer) => {
                    let handle = app.handle().clone();
                    let log = handle.clone();
                    let history = db.clone();
                    let runs = app.state::<launch::capture::Captures>().inner().clone();
                    Arc::new(DbJournal::start(
                        writer,
                        move || events::emit(&handle, TagsMoved),
                        move || {
                            runs.reconcile(&history);
                            events::emit(&log, JournalChanged);
                        },
                    ))
                }
                Err(error) => {
                    eprintln!("phyle: jobs won't be journalled: {}", error.message);
                    Arc::new(NoJournal)
                }
            };
            let interrupted = db.interrupted_jobs().unwrap_or_else(|error| {
                eprintln!(
                    "phyle: interrupted jobs couldn't be read: {}",
                    error.message
                );
                Vec::new()
            });
            app.manage(db);
            let handle = app.handle().clone();
            let queue = Queue::new(
                Arc::new(AppRunner::new(handle.clone())),
                Arc::new(AppEmitter::new(handle)),
                journal,
                app.state::<Jobs>().inner().clone(),
            );
            queue.restore(interrupted);
            match app.state::<Db>().stranded_jobs() {
                Ok(stranded) => queue.clear_up(stranded),
                Err(error) => eprintln!(
                    "phyle: jobs a crash cut short couldn't be read: {}",
                    error.message
                ),
            }
            app.manage(queue);
            watch_remotes(app.handle().clone());
            desktop::buttons::watch(app.handle().clone());
            desktop::window::open(app)?;
            #[cfg(target_os = "linux")]
            if !identity::DISK {
                desktop::file_manager::serve(app.handle().clone());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build Phyle desktop application")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { .. } => {
                if let Some(commands) = app.try_state::<launch::capture::Captures>() {
                    commands.shutdown();
                }
                // A quit stops jobs the way a crash does, so both come back
                // as interrupted, to resume.
                if let Some(queue) = app.try_state::<Queue>() {
                    queue.halt();
                }
            }
            tauri::RunEvent::Exit => {
                // Exiting skips destructors, so what the journal holds and
                // the log are written into the file here.
                let clean = app
                    .try_state::<Queue>()
                    .is_some_and(|queue| queue.finish_journal(JOURNAL_FLUSH));
                if let Some(db) = app.try_state::<Db>() {
                    let result = if clean {
                        db.prepare_rollback()
                    } else {
                        db.checkpoint()
                    };
                    if let Err(error) = result {
                        eprintln!("phyle: unable to finish database shutdown: {error}");
                    }
                }
            }
            _ => {}
        });
}

/// How long exiting waits for the journal to write what it holds.
const JOURNAL_FLUSH: std::time::Duration = std::time::Duration::from_secs(1);

/// Ends this Phyle, which another one already running on the same data
/// folder owns, after asking that one to come forward and show `given`.
fn hand_off(socket: &std::path::Path, given: &[std::path::PathBuf]) -> ! {
    match desktop::instance::hand_off(socket, given) {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            eprintln!("Phyle is already running on this data folder, but didn't answer: {error}");
            std::process::exit(1)
        }
    }
}

/// Lets the remotes see the jobs and the saved settings, sends their health
/// to the window as it changes, puts what servers ask at a login to the
/// person, and starts checking them.
fn watch_remotes(app: tauri::AppHandle) {
    let shown = app.clone();
    let prompts = Arc::new(remote::prompts::Prompts::new(move |seen| match seen {
        remote::prompts::Shown::Asked(prompt) => events::emit(&shown, prompt),
        remote::prompts::Shown::Closed(closed) => events::emit(&shown, closed),
    }));
    app.manage(prompts.clone());
    app.state::<Remotes>().set_asker(prompts);

    let handle = app.clone();
    app.state::<Remotes>().install(
        Arc::new(remote::AppUsers::new(app.clone())),
        move |id, health| {
            events::emit(
                &handle,
                remote::RemoteHealthChanged {
                    id: id.to_string(),
                    health: health.clone(),
                },
            )
        },
    );
    tauri::async_runtime::spawn(async move {
        app.state::<Remotes>().monitor().await;
    });
}
