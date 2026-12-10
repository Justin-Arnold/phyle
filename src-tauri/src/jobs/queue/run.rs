//! Running a job's request: the work of each kind of job.

use std::collections::HashSet;
use std::path::Path;

use futures::future::BoxFuture;
use tauri::{AppHandle, Manager};

use super::places::{places_of, Place};
use super::request::{FolderSync, JobRequest, Rename, RenameStep};
use super::state::{LeftItem, Outcome, RenameFailure, Renamed, StuckRename};
use super::{Emitter, JobState, Runner};
use crate::archive::task;
use crate::desktop::size;
use crate::error::{ErrorKind, Result};
use crate::events;
use crate::jobs::JobCtx;
use crate::model::{BatchReport, ItemStatus};
use crate::remote::Remotes;
use crate::transfer::{self, Disposal};

/// The runner of the app: jobs work on the app's remotes.
pub struct AppRunner {
    app: AppHandle,
}

impl AppRunner {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Runner for AppRunner {
    fn places<'a>(&'a self, request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>> {
        Box::pin(async move { places_of(request, &self.app.state::<Remotes>()).await })
    }

    fn run(
        &self,
        job: JobCtx,
        request: JobRequest,
        sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>> {
        let app = self.app.clone();
        Box::pin(async move { execute(&job, &app.state::<Remotes>(), request, sudo).await })
    }
}

/// Sends each job's state to the UI as [`events::JOB_CHANGED`].
pub struct AppEmitter {
    app: AppHandle,
}

impl AppEmitter {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl Emitter for AppEmitter {
    fn changed(&self, state: &JobState) {
        events::emit(&self.app, JobChanged(state.clone()));
    }
}

/// The payload of [`events::JOB_CHANGED`]: a job's state.
#[derive(Debug, Clone, serde::Serialize, specta::Type)]
pub struct JobChanged(pub JobState);

/// Does what `request` asks, as `job`.
pub async fn execute(
    job: &JobCtx,
    remotes: &Remotes,
    request: JobRequest,
    sudo: Option<String>,
) -> Result<Outcome> {
    let batch = |report| Outcome::Batch { report };

    match request {
        JobRequest::Copy(copy) => {
            transfer::copy(job, remotes, copy.items, sudo, copy.max_concurrency)
                .await
                .map(batch)
        }
        JobRequest::Move(moving) => {
            transfer::relocate(job, remotes, moving.items, sudo, moving.max_concurrency)
                .await
                .map(batch)
        }
        JobRequest::Delete(delete) => {
            transfer::delete(job, remotes, delete.paths, delete.disposal, sudo)
                .await
                .map(batch)
        }
        JobRequest::Restore(restore) => transfer::restore(job, restore.paths).await.map(batch),
        JobRequest::Sync(sync) => synced(job, remotes, sync, sudo).await,
        JobRequest::Archive(archive) => task::create(
            job,
            remotes,
            archive.paths,
            archive.destination,
            archive.options,
            archive.overwrite,
            sudo,
        )
        .await
        .map(|()| Outcome::Packed),
        JobRequest::Extract(extract) => task::extract(
            job,
            remotes,
            extract.paths,
            extract.destination_directory,
            sudo,
        )
        .await
        .map(|paths| Outcome::Extracted { paths }),
        JobRequest::Rename(rename) => Ok(Outcome::Renamed {
            renamed: renamed(job, remotes, rename).await,
        }),
        JobRequest::Measure(measure) => size::measure(job, remotes, measure.paths)
            .await
            .map(|sizes| Outcome::Measured { sizes }),
    }
}

/// A batch's report, whether it came back as a success or with its error.
fn report_of(result: Result<BatchReport>) -> Result<BatchReport> {
    match result {
        Ok(report) => Ok(report),
        Err(mut error) => error.batch.take().ok_or(error),
    }
}

/// Moves `sync.trash` to the Trash, then copies the items, leaving out an
/// item whose destination was to be trashed and wasn't: its copy would
/// fail. Run as root, only the copies are.
async fn synced(
    job: &JobCtx,
    remotes: &Remotes,
    sync: FolderSync,
    sudo: Option<String>,
) -> Result<Outcome> {
    let trashed = if sync.trash.is_empty() {
        BatchReport::new(Vec::new(), false)
    } else {
        report_of(transfer::delete(job, remotes, sync.trash, Disposal::Trash, None).await)?
    };

    if trashed.cancelled {
        return Ok(Outcome::Synced {
            trashed,
            copied: BatchReport::new(Vec::new(), true),
        });
    }

    let blocked = trashed
        .items
        .iter()
        .filter(|item| item.status != ItemStatus::Completed)
        .map(|item| item.from.as_str())
        .collect::<HashSet<_>>();
    let items = sync
        .items
        .into_iter()
        .filter(|item| !blocked.contains(item.to.as_str()))
        .collect::<Vec<_>>();

    // The copy is counted afresh: the trash's progress was its own.
    job.meter().reset();
    let copied = if items.is_empty() {
        BatchReport::new(Vec::new(), false)
    } else {
        report_of(transfer::copy(job, remotes, items, sudo, sync.max_concurrency).await)?
    };

    Ok(Outcome::Synced { trashed, copied })
}

/// Runs a batch rename's steps in turn. When one fails or the job is
/// cancelled, the steps done are undone, newest first, stopping at the
/// first undo that fails, since going on could rename onto an item still
/// there. Undoing doesn't stop for a pause or cancel.
async fn renamed(job: &JobCtx, remotes: &Remotes, rename: Rename) -> Renamed {
    let steps = rename.steps;
    job.meter().counted(0, steps.len() as u64);
    let mut done: Vec<&RenameStep> = Vec::new();
    let mut renamed = Renamed::default();

    for step in &steps {
        if job.wait(Some(Path::new(&step.from))).await.is_err() {
            renamed.cancelled = true;
            break;
        }

        match transfer::rename(remotes, step.from.clone(), step.to.clone(), None).await {
            Ok(()) => {
                done.push(step);
                job.meter().add(0, 1);
                job.report();
            }
            Err(error) if error.kind == ErrorKind::Cancelled => {
                renamed.cancelled = true;
                break;
            }
            Err(reason) => {
                renamed.failure = Some(RenameFailure {
                    item: step.item.clone(),
                    reason,
                });
                break;
            }
        }
    }

    if renamed.failure.is_none() && !renamed.cancelled {
        return renamed;
    }

    let undo = done.into_iter().rev().collect::<Vec<_>>();
    for (position, step) in undo.iter().enumerate() {
        if let Err(reason) =
            transfer::rename(remotes, step.to.clone(), step.from.clone(), None).await
        {
            renamed.stuck = Some(StuckRename {
                item: step.item.clone(),
                reason,
                left: left_over(&undo[position..]),
            });
            break;
        }
    }

    renamed
}

/// Where items are left when undoing stopped at the first of `remaining`,
/// the steps not undone: each item once, under the name its newest step
/// gave it.
fn left_over(remaining: &[&RenameStep]) -> Vec<LeftItem> {
    let mut seen = HashSet::new();
    remaining
        .iter()
        .filter(|step| seen.insert(step.item.as_str()))
        .map(|step| LeftItem {
            item: step.item.clone(),
            at: step.to.clone(),
        })
        .collect()
}
