use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::{advance, Instant};

use super::*;
use crate::backend::scratch::Scratch;
use crate::model::EntryDetails;
use crate::provider::{Listing, Provider};

fn none() -> HashSet<String> {
    HashSet::new()
}

fn ids(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

/// A book keeping `ids`, and how many changes it sent.
fn book(ids: &[&str]) -> (Health, Arc<AtomicUsize>) {
    let health = Health::default();
    let sent = Arc::new(AtomicUsize::new(0));
    let counter = sent.clone();
    health.on_change(move |_, _| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    for id in ids {
        health.add(id);
    }
    (health, sent)
}

#[tokio::test(start_paused = true)]
async fn an_unchecked_remote_is_due_at_once_and_a_running_check_never() {
    let (health, _) = book(&["a", "b"]);
    let mut due = health.due(Instant::now(), &none());
    due.sort();
    assert_eq!(due, ["a", "b"]);

    health.begin("a", false);
    assert_eq!(health.due(Instant::now(), &none()), ["b"]);
    assert_eq!(
        health.get("a").status,
        RemoteStatus::Unknown,
        "a scheduled check shows nothing"
    );
}

#[tokio::test(start_paused = true)]
async fn a_remote_in_use_is_checked_every_minute_and_others_every_five() {
    let (health, _) = book(&["used", "spare"]);
    health.record("used", RemoteStatus::Connected, None);
    health.record("spare", RemoteStatus::Idle, None);
    let in_use = ids(&["used"]);

    advance(IN_USE_EVERY - Duration::from_secs(1)).await;
    assert!(health.due(Instant::now(), &in_use).is_empty());
    advance(Duration::from_secs(1)).await;
    assert_eq!(health.due(Instant::now(), &in_use), ["used"]);

    advance(IDLE_EVERY - IN_USE_EVERY).await;
    assert_eq!(health.due(Instant::now(), &in_use), ["used", "spare"]);
    assert_eq!(
        health.next_wake(&in_use),
        Some(Instant::now() - (IDLE_EVERY - IN_USE_EVERY)),
        "the longest overdue comes first"
    );
}

#[test]
fn failures_back_off_through_two_four_eight_and_fifteen_minutes() {
    let minutes = |failures| backoff(failures).as_secs() / 60;
    assert_eq!(backoff(0), Duration::ZERO);
    assert_eq!(
        (1..=7).map(minutes).collect::<Vec<_>>(),
        [2, 4, 8, 15, 15, 15, 15]
    );
    assert_eq!(minutes(u32::MAX), 15);
}

#[tokio::test(start_paused = true)]
async fn a_failed_check_backs_off_and_a_good_one_clears_it() {
    let (health, _) = book(&["a"]);
    let in_use = ids(&["a"]);
    health.record("a", RemoteStatus::Offline, Some("gone".to_string()));
    health.record("a", RemoteStatus::Error, Some("broken".to_string()));

    advance(Duration::from_secs(4 * 60 - 1)).await;
    assert!(health.due(Instant::now(), &in_use).is_empty());
    advance(Duration::from_secs(1)).await;
    assert_eq!(health.due(Instant::now(), &in_use), ["a"]);

    health.record("a", RemoteStatus::Connected, None);
    assert_eq!(
        health.next_wake(&in_use),
        Some(Instant::now() + IN_USE_EVERY)
    );
}

#[tokio::test(start_paused = true)]
async fn a_remote_that_waits_for_the_user_is_never_due_on_its_own() {
    let (health, _) = book(&["login", "key"]);
    health.record("login", RemoteStatus::AuthRequired, None);
    health.record("key", RemoteStatus::Untrusted, None);
    advance(Duration::from_secs(24 * 60 * 60)).await;
    assert!(health.due(Instant::now(), &none()).is_empty());
    assert_eq!(health.next_wake(&none()), None);

    health.record("login", RemoteStatus::Unknown, None);
    assert_eq!(health.due(Instant::now(), &none()), ["login"]);
}

#[tokio::test(start_paused = true)]
async fn a_check_that_ends_after_its_remote_went_brings_nothing_back() {
    let (health, sent) = book(&["a"]);
    health.begin("a", true);
    health.remove("a");
    health.record("a", RemoteStatus::Connected, None);
    health.used("a", Ok(()));
    assert!(health.due(Instant::now(), &none()).is_empty());
    assert_eq!(health.get("a"), RemoteHealth::default());
    assert_eq!(sent.load(Ordering::SeqCst), 1, "only the Checking");
}

#[tokio::test(start_paused = true)]
async fn changes_are_sent_once_each() {
    let (health, sent) = book(&["a"]);
    health.begin("a", true);
    health.record("a", RemoteStatus::Connected, None);
    health.record("a", RemoteStatus::Connected, None);
    health.used("a", Ok(()));
    assert_eq!(sent.load(Ordering::SeqCst), 2, "Checking, then Connected");
    assert_eq!(health.get("a").status, RemoteStatus::Connected);
    assert!(health.get("a").checked_at.is_some());

    health.record("a", RemoteStatus::Offline, Some("one".to_string()));
    health.record("a", RemoteStatus::Offline, Some("two".to_string()));
    assert_eq!(sent.load(Ordering::SeqCst), 4, "a new message is a change");
}

#[tokio::test(start_paused = true)]
async fn use_counts_only_when_it_is_about_the_connection() {
    let (health, _) = book(&["a"]);
    let error = |kind| Error::new(kind, "it went wrong");

    for kind in [
        ErrorKind::Denied,
        ErrorKind::RemoteFailed,
        ErrorKind::RemoteStatFailed,
        ErrorKind::Missing,
    ] {
        health.used("a", Err(&error(kind)));
        assert_eq!(health.get("a").status, RemoteStatus::Unknown, "{kind}");
    }

    health.used("a", Err(&error(ErrorKind::RemoteUnreachable)));
    assert_eq!(health.get("a").status, RemoteStatus::Offline);
    health.used("a", Ok(()));
    assert_eq!(health.get("a").status, RemoteStatus::Connected);
    health.used("a", Err(&error(ErrorKind::RemoteLoginRefused)));
    assert_eq!(health.get("a").status, RemoteStatus::AuthRequired);
    health.used("a", Ok(()));
    health.used("a", Err(&error(ErrorKind::RemoteSignInNeeded)));
    assert_eq!(
        health.get("a").status,
        RemoteStatus::AuthRequired,
        "a code nobody answered"
    );
    health.used("a", Err(&error(ErrorKind::RemoteHostKeyUnknown)));
    assert_eq!(health.get("a").status, RemoteStatus::Untrusted);
}

#[tokio::test(start_paused = true)]
async fn using_a_connected_remote_puts_its_next_check_off() {
    let (health, _) = book(&["a"]);
    let in_use = ids(&["a"]);
    health.record("a", RemoteStatus::Connected, None);
    advance(IN_USE_EVERY - Duration::from_secs(1)).await;
    health.used("a", Ok(()));
    advance(Duration::from_secs(1)).await;
    assert!(health.due(Instant::now(), &in_use).is_empty());
}

#[test]
fn a_check_reads_a_loosely_worded_refusal_as_a_sign_in_refused() {
    let failed = |message: &str| Error::new(ErrorKind::RemoteFailed, message);
    assert_eq!(
        RemoteStatus::of_check(&failed("403 Permission denied")),
        RemoteStatus::AuthRequired
    );
    assert_eq!(
        RemoteStatus::of_check(&failed("server said 500")),
        RemoteStatus::Error
    );
    assert_eq!(
        RemoteStatus::of_check(&Error::new(ErrorKind::RemoteUnreachable, "denied")),
        RemoteStatus::Offline,
        "a typed failure wins"
    );
    assert_eq!(RemoteStatus::of_error(&failed("Permission denied")), None);
}

/// Jobs and saved settings, as a test sets them.
#[derive(Default)]
struct FakeUsers {
    jobs: Mutex<HashSet<String>>,
    saved: Mutex<HashMap<String, RemoteConfig>>,
}

impl Users for FakeUsers {
    fn remotes_in_use(&self) -> HashSet<String> {
        self.jobs.lock().unwrap().clone()
    }

    fn saved(&self, id: &str) -> Option<RemoteConfig> {
        self.saved.lock().unwrap().get(id).cloned()
    }
}

fn folder(id: &str, root: &std::path::Path) -> RemoteConfig {
    RemoteConfig {
        id: id.to_string(),
        name: format!("Folder {id}"),
        scheme: "fs".to_string(),
        root: Some(root.to_string_lossy().into_owned()),
        options: HashMap::new(),
    }
}

/// Each health change sent: the remote's id and its status.
type SentLog = Arc<Mutex<Vec<(String, RemoteStatus)>>>;

fn remotes_with(users: Arc<FakeUsers>) -> (Arc<Remotes>, SentLog) {
    let remotes = Arc::new(Remotes::default());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    remotes.install(users, move |id, health| {
        log.lock().unwrap().push((id.to_string(), health.status));
    });
    (remotes, sent)
}

#[test]
fn a_check_the_user_asks_for_shows_checking_then_the_outcome() {
    let root = Scratch::new("health-check-now");
    let (remotes, sent) = remotes_with(Arc::default());
    remotes.register(folder("a", &root)).unwrap();

    let health = tauri::async_runtime::block_on(remotes.check_now("a"));

    assert_eq!(
        health.status,
        RemoteStatus::Idle,
        "nothing uses it, so nothing is kept"
    );
    assert_eq!(
        *sent.lock().unwrap(),
        [
            ("a".to_string(), RemoteStatus::Checking),
            ("a".to_string(), RemoteStatus::Idle)
        ]
    );
}

#[test]
fn a_folder_remote_whose_folder_is_gone_is_offline_and_not_made_again() {
    let root = Scratch::new("health-gone");
    let gone = root.join("gone");
    std::fs::create_dir(&gone).unwrap();
    let (remotes, _) = remotes_with(Arc::default());
    remotes.register(folder("a", &gone)).unwrap();
    std::fs::remove_dir(&gone).unwrap();

    let health = tauri::async_runtime::block_on(remotes.check_now("a"));

    assert_eq!(health.status, RemoteStatus::Offline);
    assert!(!gone.exists());
}

#[test]
fn a_remote_in_use_is_checked_over_its_live_connection() {
    let root = Scratch::new("health-live");
    let (remotes, _) = remotes_with(Arc::default());
    remotes.register(folder("a", &root)).unwrap();
    remotes.set_active_ids(ids(&["a"])).unwrap();
    let live = tauri::async_runtime::block_on(remotes.unrecorded("a", Role::Browse)).unwrap();

    let health = tauri::async_runtime::block_on(remotes.check_now("a"));

    assert_eq!(health.status, RemoteStatus::Connected);
    let after = tauri::async_runtime::block_on(remotes.unrecorded("a", Role::Browse)).unwrap();
    assert!(std::ptr::addr_eq(Arc::as_ptr(&live), Arc::as_ptr(&after)));
}

#[test]
fn a_new_connection_is_kept_when_a_job_uses_the_remote() {
    let root = Scratch::new("health-job");
    let users = Arc::new(FakeUsers::default());
    users.jobs.lock().unwrap().insert("a".to_string());
    let (remotes, _) = remotes_with(users);
    remotes.register(folder("a", &root)).unwrap();

    let health = tauri::async_runtime::block_on(remotes.check_now("a"));

    assert_eq!(health.status, RemoteStatus::Connected);
    assert!(remotes.connections.is_live("a"));
}

#[test]
fn closing_its_last_tab_keeps_a_remote_a_job_works_on() {
    let root = Scratch::new("health-tab-closed");
    let users = Arc::new(FakeUsers::default());
    let (remotes, _) = remotes_with(users.clone());
    remotes.register(folder("a", &root)).unwrap();
    remotes.register(folder("b", &root)).unwrap();
    remotes.set_active_ids(ids(&["a", "b"])).unwrap();
    for id in ["a", "b"] {
        tauri::async_runtime::block_on(remotes.provider(id, Role::Browse)).unwrap();
    }
    users.jobs.lock().unwrap().insert("a".to_string());

    let released = remotes.set_active_ids(none()).unwrap();

    assert_eq!(
        released
            .iter()
            .map(|config| config.id.as_str())
            .collect::<Vec<_>>(),
        ["b"]
    );
    assert!(remotes.connections.is_live("a"));
    assert!(!remotes.connections.is_live("b"));
    assert_eq!(remotes.in_use(), ids(&["a"]));
}

#[test]
fn the_sweep_shows_the_remotes_it_closed_idle() {
    let root = Scratch::new("health-sweep");
    let users = Arc::new(FakeUsers::default());
    let (remotes, _) = remotes_with(users.clone());
    remotes.register(folder("a", &root)).unwrap();
    remotes.register(folder("b", &root)).unwrap();
    for id in ["a", "b"] {
        tauri::async_runtime::block_on(remotes.provider(id, Role::Browse)).unwrap();
        remotes.record_health(id, RemoteStatus::Connected, None);
    }
    users.jobs.lock().unwrap().insert("b".to_string());

    for id in remotes.connections.sweep(Duration::ZERO, &remotes.in_use()) {
        remotes.mark_idle(&id, "closed");
    }

    assert_eq!(remotes.health_of("a").status, RemoteStatus::Idle);
    assert_eq!(remotes.health_of("b").status, RemoteStatus::Connected);
}

#[test]
fn closing_a_remote_shows_it_idle_only_if_it_showed_connected() {
    let root = Scratch::new("health-closed");
    let (remotes, _) = remotes_with(Arc::new(FakeUsers::default()));
    for id in ["a", "b", "c"] {
        remotes.register(folder(id, &root)).unwrap();
    }
    remotes.record_health("a", RemoteStatus::Connected, None);
    remotes.record_health("b", RemoteStatus::Offline, Some("gone".to_string()));
    remotes.record_health("c", RemoteStatus::AuthRequired, None);
    for id in ["a", "b", "c"] {
        remotes.mark_closed(id, "closed");
    }
    assert_eq!(remotes.health_of("a").status, RemoteStatus::Idle);
    assert_eq!(remotes.health_of("b").status, RemoteStatus::Offline);
    assert_eq!(remotes.health_of("b").message.as_deref(), Some("gone"));
    assert_eq!(remotes.health_of("c").status, RemoteStatus::AuthRequired);
}

#[test]
fn a_check_over_a_live_folder_connection_sees_its_folder_go() {
    let root = Scratch::new("health-folder-gone");
    let top = root.join("top");
    std::fs::create_dir(&top).unwrap();
    let users = Arc::new(FakeUsers::default());
    let (remotes, _) = remotes_with(users.clone());
    remotes.register(folder("a", &top)).unwrap();
    users.jobs.lock().unwrap().insert("a".to_string());
    let health = tauri::async_runtime::block_on(remotes.check_now("a"));
    assert_eq!(health.status, RemoteStatus::Connected);

    std::fs::remove_dir(&top).unwrap();
    let health = tauri::async_runtime::block_on(remotes.check_now("a"));
    assert_eq!(health.status, RemoteStatus::Offline);
    assert!(
        health
            .message
            .as_deref()
            .unwrap_or("")
            .contains("isn't there"),
        "{:?}",
        health.message
    );
}

#[test]
fn a_refused_sign_in_reads_the_saved_settings_again() {
    let root = Scratch::new("health-reload");
    let users = Arc::new(FakeUsers::default());
    let (remotes, _) = remotes_with(users.clone());
    let live = folder("a", &root);
    remotes.register(live.clone()).unwrap();
    assert!(!remotes.reload_saved("a"), "nothing saved to read");

    let mut saved = live.clone();
    saved
        .options
        .insert("password".to_string(), "test-only-unlocked".to_string());
    users.saved.lock().unwrap().insert("a".to_string(), saved);

    assert!(remotes.reload_saved("a"));
    assert_eq!(
        remotes.config("a").unwrap().options["password"],
        "test-only-unlocked"
    );
    assert!(!remotes.reload_saved("a"), "already live");
}

#[test]
fn a_listing_that_fails_to_connect_shows_at_once() {
    let (remotes, _) = remotes_with(Arc::default());
    let mut config = folder("a", std::path::Path::new("/"));
    config.scheme = "webdav".to_string();
    config.root = None;
    // Nothing listens on port 9 of this machine.
    config
        .options
        .insert("endpoint".to_string(), "http://127.0.0.1:9".to_string());
    remotes.register(config).unwrap();

    let provider = tauri::async_runtime::block_on(remotes.provider("a", Role::Browse)).unwrap();
    let error = tauri::async_runtime::block_on(provider.stat("x")).unwrap_err();

    assert_eq!(error.kind, ErrorKind::RemoteUnreachable);
    assert_eq!(remotes.health_of("a").status, RemoteStatus::Offline);
}

/// A provider whose calls fail as a test says.
struct Failing(Mutex<Option<Error>>);

#[async_trait]
impl Provider for Failing {
    fn uri(&self, inner: &str) -> String {
        format!("remote://a/{inner}")
    }

    async fn list(&self, _inner: &str) -> crate::error::Result<Listing<'_>> {
        let failure = self.0.lock().unwrap().clone();
        let batches = vec![Ok(Vec::new())]
            .into_iter()
            .chain(failure.map(Err))
            .collect::<Vec<_>>();
        Ok(futures::stream::iter(batches).boxed())
    }

    async fn details(&self, inner: &str) -> crate::error::Result<EntryDetails> {
        Err(self
            .0
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| self.unsupported("Details", inner)))
    }

    async fn create_folder(&self, _inner: &str) -> crate::error::Result<()> {
        Ok(())
    }

    async fn create_file(&self, _inner: &str) -> crate::error::Result<()> {
        Ok(())
    }

    async fn rename(&self, _from: &str, _to: &str) -> crate::error::Result<()> {
        Ok(())
    }

    async fn delete(&self, _inner: &str) -> crate::error::Result<()> {
        Ok(())
    }
}

#[test]
fn a_recorded_provider_tells_failures_about_the_connection_from_the_rest() {
    tauri::async_runtime::block_on(async {
        let health = Arc::new(Health::default());
        health.add("a");
        let failing = Arc::new(Failing(Mutex::new(Some(Error::new(
            ErrorKind::Denied,
            "Permission denied",
        )))));
        let provider = super::super::Recorded::wrap(failing.clone(), "a", health.clone());

        provider.create_folder("x").await.unwrap();
        assert_eq!(health.get("a").status, RemoteStatus::Connected);
        provider.details("x").await.unwrap_err();
        assert_eq!(
            health.get("a").status,
            RemoteStatus::Connected,
            "one file it can't read says nothing about the connection"
        );

        *failing.0.lock().unwrap() = Some(Error::new(ErrorKind::RemoteUnreachable, "gone"));
        let batches: Vec<_> = provider.list("").await.unwrap().collect().await;
        assert!(batches[1].is_err());
        assert_eq!(
            health.get("a").status,
            RemoteStatus::Offline,
            "a failure partway counts"
        );
    });
}

#[tokio::test(start_paused = true)]
async fn the_monitor_checks_remotes_as_they_come_due() {
    let root = Scratch::new("health-monitor");
    let gone = root.join("gone");
    std::fs::create_dir(&gone).unwrap();
    let (remotes, _) = remotes_with(Arc::default());
    remotes.register(folder("a", &gone)).unwrap();
    let monitor = tokio::spawn({
        let remotes = remotes.clone();
        async move { remotes.monitor().await }
    });

    settle(&remotes, "a", RemoteStatus::Idle).await;
    std::fs::remove_dir(&gone).unwrap();
    advance(IDLE_EVERY).await;
    settle(&remotes, "a", RemoteStatus::Offline).await;
    monitor.abort();
}

/// Waits, yielding to the monitor, until `id` shows `status`.
async fn settle(remotes: &Remotes, id: &str, status: RemoteStatus) {
    for _ in 0..2000 {
        if remotes.health_of(id).status == status {
            return;
        }
        // Real time, for the blocking pool to open the folder.
        std::thread::sleep(Duration::from_millis(1));
        tokio::task::yield_now().await;
    }
    panic!("{id} never showed {status:?}: {:?}", remotes.health_of(id));
}
