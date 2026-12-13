//! A cancel while a remote folder is still being listed for a copy.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::jobs::{JobCtx, Jobs};
use crate::model::EntryDetails;
use crate::provider::{Listing, Walked};

/// The folder remote, whose walk never answers, like a huge tree on a slow
/// server.
struct Unwalkable(Dal);

#[async_trait::async_trait]
impl Provider for Unwalkable {
    fn uri(&self, inner: &str) -> String {
        self.0.uri(inner)
    }
    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        self.0.list(inner).await
    }
    async fn walk(&self, _inner: &str) -> Result<Vec<Walked>> {
        std::future::pending().await
    }
    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.0.stat(inner).await
    }
    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        self.0.lookup(inner).await
    }
    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        self.0.details(inner).await
    }
    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.0.create_folder(inner).await
    }
    async fn create_file(&self, inner: &str) -> Result<()> {
        self.0.create_file(inner).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.0.rename(from, to).await
    }
    async fn delete(&self, inner: &str) -> Result<()> {
        self.0.delete(inner).await
    }
}

/// A remote holding `folder/a.txt`, whose walk never answers.
fn unwalkable() -> (Scratch, Unwalkable) {
    let root = Scratch::new("walk-cancel");
    fs::create_dir(root.join("folder")).expect("create the folder");
    fs::write(root.join("folder").join("a.txt"), "a").expect("write a file");
    let remote = Unwalkable(folder_remote(&root));
    (root, remote)
}

/// Runs `copy` as the job `walk`, cancelling it after five seconds, and
/// returns how it ended. Gives up after a minute, so a copy that doesn't
/// stop fails the test rather than hanging it.
async fn cancelled_during<F>(copy: impl FnOnce(TransferControl) -> F) -> Result<()>
where
    F: Future<Output = Result<()>>,
{
    let jobs = Jobs::default();
    let job = JobCtx::detached(jobs.clone(), Some("walk".to_string()));
    let copying = tokio::time::timeout(Duration::from_secs(60), copy(TransferControl::of(&job)));
    let cancelling = async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        jobs.cancel("walk");
    };
    let (copied, ()) = tokio::join!(copying, cancelling);
    copied.expect("the cancel waited for the listing")
}

#[tokio::test(start_paused = true)]
async fn a_cancel_doesnt_wait_for_a_folder_download_to_be_listed() {
    let (_root, source) = unwalkable();
    let local = Scratch::new("walk-cancel-down");
    let to = local.join("folder");

    let error =
        cancelled_during(
            |ctl| async move { copy_down(&source, &at("folder"), &to, false, &ctl).await },
        )
        .await
        .unwrap_err();

    assert_eq!(error.kind, ErrorKind::Cancelled, "{}", error.message);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_doesnt_wait_for_a_folder_copied_across_to_be_listed() {
    let (_root, source) = unwalkable();
    let other = Scratch::new("walk-cancel-across");
    let to = RemoteRef {
        remote: "other".to_string(),
        inner: "folder".to_string(),
    };

    let error = cancelled_during(|ctl| async move {
        let target = || async { Ok(Arc::new(folder_remote(&other)) as Arc<dyn Provider>) };
        copy_across(&source, &at("folder"), &to, target, false, &ctl).await
    })
    .await
    .unwrap_err();

    assert_eq!(error.kind, ErrorKind::Cancelled, "{}", error.message);
}
