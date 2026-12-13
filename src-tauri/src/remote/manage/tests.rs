use super::*;

fn remote_with_options(options: &[(&str, &str)]) -> RemoteConfig {
    RemoteConfig {
        id: "remote".to_string(),
        name: "Remote".to_string(),
        scheme: "webdav".to_string(),
        root: None,
        options: options
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect(),
    }
}

#[test]
fn credential_refresh_retains_options_missing_from_a_locked_keyring() {
    let mut persisted = remote_with_options(&[("endpoint", "https://dav.test")]);
    let current = remote_with_options(&[("password", "already-loaded")]);

    retain_live_options(&mut persisted, current);

    assert_eq!(
        persisted.options.get("password").map(String::as_str),
        Some("already-loaded")
    );
}

#[test]
fn credential_refresh_prefers_newly_loaded_values() {
    let mut persisted = remote_with_options(&[("password", "newly-loaded")]);
    let current = remote_with_options(&[("password", "stale")]);

    retain_live_options(&mut persisted, current);

    assert_eq!(
        persisted.options.get("password").map(String::as_str),
        Some("newly-loaded")
    );
}

mod saved {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use futures::future::BoxFuture;

    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::jobs::queue::{
        Delete, Emitter, JobRequest, JobStart, JobState, NoJournal, Outcome, Place, Runner,
    };
    use crate::jobs::{JobCtx, JobStatus, Jobs};
    use crate::provider::Role;

    /// Runs each job until it's cancelled.
    struct Endless;

    impl Runner for Endless {
        fn places<'a>(&'a self, _request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>> {
            Box::pin(async { vec![Place::new("nowhere")] })
        }

        fn run(
            &self,
            job: JobCtx,
            _request: JobRequest,
            _sudo: Option<String>,
        ) -> BoxFuture<'static, Result<Outcome>> {
            Box::pin(async move {
                loop {
                    job.wait(None).await?;
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            })
        }
    }

    struct Quiet;

    impl Emitter for Quiet {
        fn changed(&self, _state: &JobState) {}
    }

    struct World {
        _scratch: Scratch,
        folder: PathBuf,
        remotes: Remotes,
        store: Db,
        queue: Queue,
        media: MediaServer,
        edit_sync: EditSync,
    }

    impl World {
        fn new(name: &str) -> Self {
            let scratch = Scratch::new(name);
            let folder = scratch.to_path_buf();
            let store = Db::open_scratch_with_secrets(folder.join("phyle.db")).expect("the store");
            Self {
                _scratch: scratch,
                folder,
                remotes: Remotes::default(),
                store,
                queue: Queue::new(
                    Arc::new(Endless),
                    Arc::new(Quiet),
                    Arc::new(NoJournal),
                    Jobs::default(),
                ),
                media: MediaServer::default(),
                edit_sync: EditSync::default(),
            }
        }

        /// A new folder `name`, holding a file named after it.
        fn folder(&self, name: &str) -> PathBuf {
            let path = self.folder.join(name);
            std::fs::create_dir_all(&path).expect("make the folder");
            std::fs::write(path.join(format!("in-{name}.txt")), name).expect("write");
            path
        }

        fn around(&self) -> Around<'_> {
            Around {
                queue: &self.queue,
                media: &self.media,
                edit_sync: &self.edit_sync,
            }
        }

        fn add(&self, id: &str, root: &Path) -> Result<RemoteInfo> {
            block_on(add(&self.remotes, &self.store, fs_remote(id, root)))
        }

        fn update(&self, id: &str, changes: RemoteChanges) -> Result<RemoteInfo> {
            block_on(update(
                &self.remotes,
                &self.store,
                &self.around(),
                id,
                changes,
            ))
        }

        fn delete(&self, id: &str) -> Result<bool> {
            block_on(delete(&self.remotes, &self.store, &self.around(), id))
        }

        fn saved(&self, id: &str) -> Option<RemoteConfig> {
            self.store.remote_config(id).expect("read the store")
        }

        /// Whether the remote's live connection finds `name` at its top.
        fn finds(&self, id: &str, name: &str) -> bool {
            block_on(async {
                let provider = self.remotes.provider(id, Role::Browse).await?;
                provider.stat(name).await
            })
            .is_ok()
        }

        /// Starts a job on `path` and waits until it runs.
        fn running_job(&self, path: &str) -> String {
            let start = JobStart {
                request: JobRequest::Delete(Delete {
                    paths: vec![path.to_string()],
                    disposal: crate::transfer::Disposal::Trash,
                }),
                label: "Deleting old films".to_string(),
                detail: String::new(),
                immediate: false,
            };
            let id = block_on(self.queue.start(start, None)).expect("started").id;
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while self.queue.state(&id).map(|state| state.status) != Some(JobStatus::Running) {
                assert!(std::time::Instant::now() < deadline, "the job never ran");
                std::thread::sleep(Duration::from_millis(2));
            }
            id
        }
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tauri::async_runtime::block_on(future)
    }

    fn fs_remote(id: &str, root: &Path) -> RemoteConfig {
        RemoteConfig {
            id: id.to_string(),
            name: format!("Remote {id}"),
            scheme: "fs".to_string(),
            root: Some(root.to_string_lossy().into_owned()),
            options: HashMap::new(),
        }
    }

    fn renamed(name: &str, root: &Path) -> RemoteChanges {
        RemoteChanges {
            name: name.to_string(),
            root: Some(root.to_string_lossy().into_owned()),
            ..RemoteChanges::default()
        }
    }

    #[test]
    fn adding_a_taken_id_is_refused_before_connecting() {
        let world = World::new("remote-add-taken");
        let films = world.folder("films");
        world.add("nas", &films).expect("added");

        let error = world
            .add("nas", &world.folder.join("never-made"))
            .unwrap_err();

        assert_eq!(error.kind, ErrorKind::RemoteExists, "{}", error.message);
        assert_eq!(
            world.remotes.config("nas").unwrap().root,
            fs_remote("nas", &films).root
        );
        assert_eq!(
            world.saved("nas").unwrap().root,
            fs_remote("nas", &films).root
        );
    }

    #[test]
    fn a_rename_is_saved_without_connecting() {
        let world = World::new("remote-rename");
        let films = world.folder("films");
        world.add("nas", &films).expect("added");
        // Nothing could connect now, so the rename mustn't try.
        std::fs::remove_dir_all(&films).expect("remove the folder");

        let info = world
            .update("nas", renamed("Films", &films))
            .expect("renamed");

        assert_eq!(info.name, "Films");
        assert_eq!(world.remotes.config("nas").unwrap().name, "Films");
        assert_eq!(world.saved("nas").unwrap().name, "Films");
    }

    #[test]
    fn an_edit_whose_check_fails_changes_nothing() {
        let world = World::new("remote-edit-fails");
        let films = world.folder("films");
        world.add("nas", &films).expect("added");
        let health = world.remotes.health_of("nas");

        let error = world
            .update("nas", renamed("Moved", &world.folder.join("never-made")))
            .unwrap_err();

        assert_eq!(
            error.kind,
            ErrorKind::RemoteUnreachable,
            "{}",
            error.message
        );
        let live = world.remotes.config("nas").unwrap();
        assert_eq!(
            (live.name.as_str(), live.root),
            ("Remote nas", fs_remote("nas", &films).root)
        );
        let saved = world.saved("nas").unwrap();
        assert_eq!(
            (saved.name.as_str(), saved.root),
            ("Remote nas", fs_remote("nas", &films).root)
        );
        assert_eq!(
            world.remotes.health_of("nas"),
            health,
            "health is as it was"
        );
        assert!(
            world.finds("nas", "in-films.txt"),
            "the old connection still works"
        );
    }

    #[test]
    fn an_edit_moves_the_remote_and_its_connection_together() {
        let world = World::new("remote-edit-moves");
        let films = world.folder("films");
        let shows = world.folder("shows");
        world.add("nas", &films).expect("added");
        assert!(world.finds("nas", "in-films.txt"));

        world
            .update("nas", renamed("Shows", &shows))
            .expect("moved");

        assert_eq!(
            world.remotes.config("nas").unwrap().root,
            fs_remote("nas", &shows).root
        );
        assert_eq!(
            world.saved("nas").unwrap().root,
            fs_remote("nas", &shows).root
        );
        let config = world.remotes.config("nas").unwrap();
        assert!(
            world.remotes.connections.ready(&config).is_some(),
            "the checked connection is kept"
        );
        assert!(world.finds("nas", "in-shows.txt"));
        assert!(!world.finds("nas", "in-films.txt"));
        assert_eq!(
            world.remotes.health_of("nas").status,
            crate::model::RemoteStatus::Connected
        );
    }

    #[test]
    fn a_running_job_holds_its_remote_but_not_its_name() {
        let world = World::new("remote-edit-busy");
        let films = world.folder("films");
        let shows = world.folder("shows");
        world.add("nas", &films).expect("added");
        let job = world.running_job("remote://nas/old");

        let error = world.update("nas", renamed("Shows", &shows)).unwrap_err();
        assert_eq!(error.kind, ErrorKind::RemoteBusy);
        assert!(
            error.message.contains("Deleting old films"),
            "{}",
            error.message
        );
        assert_eq!(
            world.saved("nas").unwrap().root,
            fs_remote("nas", &films).root
        );
        let error = world.delete("nas").unwrap_err();
        assert_eq!(error.kind, ErrorKind::RemoteBusy);
        assert!(world.saved("nas").is_some());

        world
            .update("nas", renamed("Films", &films))
            .expect("a rename goes through");
        assert_eq!(world.saved("nas").unwrap().name, "Films");

        world.queue.cancel(&job);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while world.queue.remote_free("nas", true).is_err() {
            assert!(std::time::Instant::now() < deadline, "the job never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
        world
            .update("nas", renamed("Shows", &shows))
            .expect("moved once it ended");
    }

    #[test]
    fn removing_a_remote_forgets_it_live_and_saved() {
        let world = World::new("remote-remove");
        let films = world.folder("films");
        world.add("nas", &films).expect("added");
        world
            .store
            .push_recent("remote://nas/a".to_string(), "a".to_string())
            .expect("recent");

        assert!(world.delete("nas").expect("removed"));

        assert!(world.remotes.config("nas").is_err());
        assert!(world.saved("nas").is_none());
        assert!(world.store.recents().expect("recents").is_empty());
        assert!(
            !world.delete("nas").expect("removed again"),
            "nothing left to remove"
        );
    }

    fn dav(options: &[(&str, &str)]) -> RemoteConfig {
        RemoteConfig {
            id: "dav".to_string(),
            name: "Dav".to_string(),
            scheme: "webdav".to_string(),
            root: None,
            options: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        }
    }

    fn changes(options: &[(&str, &str)], clear: &[&str]) -> RemoteChanges {
        RemoteChanges {
            name: "Dav".to_string(),
            root: None,
            options: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            clear: clear.iter().map(|key| key.to_string()).collect(),
        }
    }

    /// Saves `current`, then the edit `changes` as `update` would, and gives
    /// back what's saved.
    fn saved_after(current: &RemoteConfig, changes: &RemoteChanges) -> RemoteConfig {
        let world = World::new("remote-secrets");
        world.store.save_remote(current.clone()).expect("save");
        let current = world.saved("dav").expect("saved");
        let next = merged(&current, changes);
        world
            .store
            .save_remote(for_saving(&current, &next, &changes.clear))
            .expect("save the edit");
        world.saved("dav").expect("saved")
    }

    #[test]
    fn a_secret_left_blank_is_kept_a_new_one_replaces_it_and_clear_drops_it() {
        let current = dav(&[("endpoint", "https://dav.test"), ("password", "old")]);
        let option = |config: &RemoteConfig, key: &str| config.options.get(key).cloned();

        let kept = saved_after(
            &current,
            &changes(&[("endpoint", "https://dav2.test")], &[]),
        );
        assert_eq!(option(&kept, "password").as_deref(), Some("old"));
        assert_eq!(
            option(&kept, "endpoint").as_deref(),
            Some("https://dav2.test")
        );

        let replaced = saved_after(&current, &changes(&[("password", "new")], &[]));
        assert_eq!(option(&replaced, "password").as_deref(), Some("new"));

        let cleared = saved_after(&current, &changes(&[], &["password"]));
        assert_eq!(option(&cleared, "password"), None);
        assert_eq!(
            option(&cleared, "endpoint").as_deref(),
            Some("https://dav.test")
        );
    }

    #[test]
    fn an_unchanged_secret_isnt_written_again() {
        let current = dav(&[("endpoint", "https://dav.test"), ("password", "old")]);
        let next = merged(&current, &changes(&[("password", "old")], &[]));
        assert!(!for_saving(&current, &next, &[])
            .options
            .contains_key("password"));
    }

    #[test]
    fn only_a_change_of_place_points_a_remote_elsewhere() {
        let current = dav(&[("endpoint", "https://dav.test"), ("password", "old")]);
        let moved = |options: &[(&str, &str)], clear: &[&str]| {
            points_elsewhere(&current, &merged(&current, &changes(options, clear)))
        };
        assert!(!moved(&[("password", "new")], &[]));
        assert!(!moved(&[], &["password"]));
        assert!(moved(&[("endpoint", "https://other.test")], &[]));
        assert!(moved(&[("user", "someone")], &[]));
        let mut rooted = changes(&[], &[]);
        rooted.root = Some("/films".to_string());
        assert!(points_elsewhere(&current, &merged(&current, &rooted)));
    }
}
