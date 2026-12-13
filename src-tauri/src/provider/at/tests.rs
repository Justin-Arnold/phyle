//! Measuring a remote folder: as a job, which pauses, stops and gives up on
//! a server that stops answering.

use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;

use super::*;
use crate::backend::scratch::Scratch;
use crate::jobs::Jobs;
use crate::model::EntryDetails;
use crate::provider::dal::Dal;
use crate::provider::{Listing, Stat};
use crate::remote::RemoteConfig;

/// An fs remote rooted at `root`, whose stat of `stalls` never answers, and
/// which counts its stats.
struct Stalling {
    dal: Dal,
    stalls: String,
    stats: AtomicU64,
}

impl Stalling {
    fn over(root: &Path, stalls: &str) -> Arc<Self> {
        let dal = Dal::open(&RemoteConfig {
            id: "test".to_string(),
            name: "Test".to_string(),
            scheme: "fs".to_string(),
            root: Some(root.to_string_lossy().into_owned()),
            options: HashMap::new(),
        })
        .expect("open the remote");
        Arc::new(Self {
            dal,
            stalls: stalls.to_string(),
            stats: AtomicU64::new(0),
        })
    }
}

#[async_trait]
impl Provider for Stalling {
    fn uri(&self, inner: &str) -> String {
        self.dal.uri(inner)
    }
    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        self.dal.list(inner).await
    }
    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.stats.fetch_add(1, Ordering::SeqCst);
        if inner == self.stalls {
            std::future::pending::<()>().await;
        }
        self.dal.stat(inner).await
    }
    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        self.dal.details(inner).await
    }
    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.dal.create_folder(inner).await
    }
    async fn create_file(&self, inner: &str) -> Result<()> {
        self.dal.create_file(inner).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.dal.rename(from, to).await
    }
    async fn delete(&self, inner: &str) -> Result<()> {
        self.dal.delete(inner).await
    }
}

/// A folder of three files and a subfolder of one.
fn tree() -> Scratch {
    let scratch = Scratch::new("remote-measure");
    fs::create_dir(scratch.join("sub")).expect("folder");
    for (name, bytes) in [("a", 1), ("b", 2), ("c", 3), ("sub/d", 4)] {
        fs::write(scratch.join(name), vec![0; bytes]).expect("file");
    }
    scratch
}

fn at<'a>(provider: Arc<Stalling>, remotes: &'a Remotes) -> At<'a> {
    At {
        provider,
        inner: String::new(),
        remote: None,
        remotes,
    }
}

#[tokio::test]
async fn a_measure_counts_and_reports_as_it_goes() {
    let scratch = tree();
    let remotes = Remotes::default();
    let job = JobCtx::detached(Jobs::default(), Some("measure".into()));
    let mut measured = Measured::default();
    let mut reports = Vec::new();

    at(Stalling::over(&scratch, "never"), &remotes)
        .measure(&job, &mut measured, |so_far, uri| {
            reports.push((so_far.processed_entries, uri.to_string()));
        })
        .await
        .expect("measured");

    assert_eq!((measured.files, measured.directories), (4, 2));
    assert_eq!(measured.logical_bytes, 10);
    assert_eq!(measured.processed_entries, 6);
    assert_eq!(
        reports.len(),
        1,
        "one report in the first {MEASURE_REPORT_EVERY}"
    );
    assert_eq!(reports[0].0, 1);
}

#[tokio::test]
async fn a_cancelled_measure_stops_at_the_next_item() {
    let scratch = tree();
    let remotes = Remotes::default();
    let jobs = Jobs::default();
    let job = JobCtx::detached(jobs.clone(), Some("measure".into()));
    jobs.cancel("measure");
    let provider = Stalling::over(&scratch, "never");

    let error = at(provider.clone(), &remotes)
        .measure(&job, &mut Measured::default(), |_, _| {})
        .await
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(provider.stats.load(Ordering::SeqCst), 0, "nothing was read");
}

#[tokio::test(start_paused = true)]
async fn a_paused_measure_waits_and_carries_on() {
    let scratch = tree();
    let jobs = Jobs::default();
    let job = JobCtx::detached(jobs.clone(), Some("measure".into()));
    jobs.pause("measure");
    let provider = Stalling::over(&scratch, "never");
    let counting = provider.clone();
    let measuring = tokio::spawn(async move {
        let remotes = Remotes::default();
        let mut measured = Measured::default();
        at(counting, &remotes)
            .measure(&job, &mut measured, |_, _| {})
            .await
            .map(|()| measured.files)
    });

    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(
        provider.stats.load(Ordering::SeqCst),
        0,
        "paused before reading"
    );
    jobs.resume("measure");

    assert_eq!(measuring.await.expect("ran").expect("measured"), 4);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_stops_answering_ends_the_measure() {
    let scratch = tree();
    let remotes = Remotes::default();
    let job = JobCtx::detached(Jobs::default(), Some("measure".into()));
    let started = tokio::time::Instant::now();

    let error = at(Stalling::over(&scratch, "sub"), &remotes)
        .measure(&job, &mut Measured::default(), |_, _| {})
        .await
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::TimedOut, "{}", error.message);
    assert!(error.message.contains("30 seconds"), "{}", error.message);
    assert_eq!(started.elapsed(), listing::STALL);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_doesnt_wait_for_a_server_that_stopped_answering() {
    let scratch = tree();
    let jobs = Jobs::default();
    let job = JobCtx::detached(jobs.clone(), Some("measure".into()));
    let measuring = tokio::spawn(async move {
        let remotes = Remotes::default();
        at(Stalling::over(&scratch, "sub"), &remotes)
            .measure(&job, &mut Measured::default(), |_, _| {})
            .await
    });
    let started = tokio::time::Instant::now();
    tokio::time::sleep(Duration::from_secs(5)).await;

    jobs.cancel("measure");

    let error = measuring.await.expect("ran").unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(started.elapsed() < listing::STALL);
}
