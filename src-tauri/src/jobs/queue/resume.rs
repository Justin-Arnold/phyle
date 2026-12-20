//! Picking up a job a quit or crash cut short, from what the journal kept
//! of it.
//!
//! Each item is looked at again when the job's turn comes. What's on disk
//! decides; the phase the journal kept for an item is a hint. An item is
//! done, runs again, or is kept back with the reason why:
//!
//! - A local copy is done once the item at its destination is the stage
//!   this job put there (its inode was recorded before it went in place),
//!   or a file the same size and age as its source. Otherwise it runs
//!   again, and the copy itself refuses a destination that's taken. A
//!   folder carries on in the stage the crash left, keeping the files
//!   already whole there.
//! - A local move is done once its source is gone. When its copy was put
//!   in place but its source is still there, the source is removed only if
//!   it's unchanged since; a changed source is kept, and the item reported.
//! - A file copied to or from a remote is done once the file at its
//!   destination is the same size and age as its source, to the second, as
//!   SMB and SFTP copies keep their source's time. Otherwise it runs again,
//!   and its copy refuses a destination that's taken.
//! - An item moved to or from a remote, or anything as root, has no inode to
//!   prove it, so it runs again unless the journal says it was done; its
//!   copy refuses a destination that's there, and a source is never removed
//!   without its copy.
//! - A path to delete or trash runs again while it's still there.
//! - An item to restore runs again unless its original path is back.
//! - A batch rename carries on from the step it was about to take, or goes
//!   on putting names back, after checking whether that step happened.
//!
//! Each item keeps its place in the job, so it writes to the same stage
//! and the report lists every item, as the first run would have.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use super::request::{Delete, FolderSync, JobRequest, Rename, Restore, Transfer};
use super::run::{execute, renamed_from, RenameFrom};
use super::state::{Outcome, Phase};
use crate::backend::local;
use crate::db::{ItemPhase, StoredItem};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::{self, JobCtx};
use crate::location::Location;
use crate::model::{BatchReport, ItemReport};
use crate::paths;
use crate::provider::{self, Role, Stat};
use crate::remote::Remotes;
use crate::transfer::{BatchItem, Snapshot};

#[cfg(test)]
mod tests;

/// What the journal kept of an interrupted job, for Resume.
#[derive(Debug, Clone, Default)]
pub struct Kept {
    pub items: Vec<StoredItem>,
    /// Where a batch rename had got to.
    pub cursor: Option<String>,
}

impl Kept {
    fn item(&self, from: &str, to: Option<&str>) -> Option<&StoredItem> {
        self.items
            .iter()
            .find(|item| item.source == from && item.target.as_deref() == to)
    }
}

/// What an item needs.
#[derive(Debug)]
enum Found {
    Done,
    Run,
    Kept(Error),
}

/// What an item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Copy,
    Move,
    Delete,
    Restore,
}

/// Resumes `request`, an interrupted job's, as `job`, from what the
/// journal `kept`.
pub async fn resume(
    job: &JobCtx,
    remotes: &Remotes,
    request: JobRequest,
    kept: &Kept,
    sudo: Option<String>,
) -> Result<Outcome> {
    if let JobRequest::Cleanup(c) = request {
        return super::cleanup::run(job, remotes, c, Some(kept)).await;
    }
    if let JobRequest::Rename(rename) = request {
        let from = rename_from(remotes, &rename, kept.cursor.as_deref()).await;
        return Ok(Outcome::Renamed {
            renamed: renamed_from(job, remotes, rename, from).await,
        });
    }

    // Looking again shows as counting.
    job.phase(Phase::Counting);
    let remote = looked_up(remotes, &request).await;
    let found = {
        let (request, kept) = (request.clone(), kept.clone());
        jobs::blocking(move || Ok(find_all(&request, &kept, &remote))).await?
    };
    job.phase(Phase::Working);
    let Some(left) = left_over(&request, &found) else {
        return Err(cannot_resume());
    };
    let ran = if is_empty(&left) {
        None
    } else {
        Some(outcome_of(execute(job, remotes, left, sudo).await)?)
    };

    merged(&request, &found, ran.as_ref())
}

/// What each of `request`'s items needs, by where it goes from and to.
fn find_all(
    request: &JobRequest,
    kept: &Kept,
    remote: &HashMap<String, Option<Stat>>,
) -> HashMap<(String, Option<String>), Found> {
    let mut found = HashMap::new();
    let mut look = |work: Work, from: &str, to: Option<&str>, overwrite: bool| {
        let item = Item {
            from,
            to,
            overwrite,
            kept: kept.item(from, to),
        };
        found.insert(
            (from.to_string(), to.map(str::to_string)),
            find(work, &item, remote),
        );
    };
    match request {
        JobRequest::Copy(transfer) => {
            for item in &transfer.items {
                look(Work::Copy, &item.from, Some(&item.to), item.overwrite);
            }
        }
        JobRequest::Move(transfer) => {
            for item in &transfer.items {
                look(Work::Move, &item.from, Some(&item.to), item.overwrite);
            }
        }
        JobRequest::Delete(delete) => {
            for path in &delete.paths {
                look(Work::Delete, path, None, false);
            }
        }
        JobRequest::Restore(restore) => {
            for path in &restore.paths {
                look(Work::Restore, path, None, false);
            }
        }
        JobRequest::Sync(sync) => {
            for path in &sync.trash {
                look(Work::Delete, path, None, false);
            }
            for item in &sync.items {
                look(Work::Copy, &item.from, Some(&item.to), item.overwrite);
            }
        }
        _ => {}
    }
    found
}

/// One of a job's items, and what the journal kept of it.
struct Item<'a> {
    from: &'a str,
    to: Option<&'a str>,
    overwrite: bool,
    kept: Option<&'a StoredItem>,
}

/// What one item needs: see the module documentation. `remote` holds what
/// was at each remote path the job names, `None` where nothing was.
fn find(work: Work, item: &Item<'_>, remote: &HashMap<String, Option<Stat>>) -> Found {
    let Item {
        from,
        to,
        overwrite,
        kept,
    } = *item;
    if kept.is_some_and(|item| item.phase == ItemPhase::Done) {
        return Found::Done;
    }
    let gone = |path: &str| match local_path(path) {
        Some(_) => on_disk(path).map(|found| found.is_none()),
        None => remote.get(path).map(Option::is_none),
    };

    match work {
        Work::Delete => match gone(from) {
            Some(true) => Found::Done,
            _ => Found::Run,
        },
        Work::Restore => match on_disk(from) {
            Some(Some(_)) => Found::Done,
            _ => Found::Run,
        },
        Work::Copy => {
            let Some(to) = to else {
                return Found::Run;
            };
            if on_disk(to)
                .flatten()
                .is_some_and(|placed| placed_by(kept, &placed))
            {
                return Found::Done;
            }
            let same = file_at(from, remote)
                .zip(file_at(to, remote))
                .is_some_and(|(source, placed)| source.copied_as(&placed));
            if same && !overwrite {
                Found::Done
            } else {
                Found::Run
            }
        }
        Work::Move => {
            // A source goes only once its copy is in place, so one that's
            // gone was moved. Only a destination that's missing too says
            // otherwise, and running it again reports that.
            if gone(from) == Some(true) {
                return match to.and_then(gone) {
                    Some(true) => Found::Run,
                    _ => Found::Done,
                };
            }
            let (Some(Some(_)), Some(to)) = (on_disk(from), to) else {
                return Found::Run;
            };
            let ours = on_disk(to)
                .flatten()
                .is_some_and(|placed| placed_by(kept, &placed));
            if !ours {
                return Found::Run;
            }
            if !unchanged(kept, from, to) {
                return Found::Kept(not_like_its_copy(to));
            }
            match local_path(from).map(|path| local::remove(&path)) {
                Some(Ok(())) | None => Found::Done,
                Some(Err(error)) => Found::Kept(error),
            }
        }
    }
}

/// What's at the local path `path`: `Some(None)` when nothing is, and
/// `None` when it's elsewhere or can't be told.
fn on_disk(path: &str) -> Option<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(local_path(path)?) {
        Ok(metadata) => Some(Some(metadata)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
        Err(_) => None,
    }
}

/// A file's length and modified time, on disk or on a remote.
struct FileAt {
    size: u64,
    modified: Option<SystemTime>,
    remote: bool,
}

impl FileAt {
    /// Whether `copy` looks like this file's copy: the same length and
    /// modified time, to the second when either is on a remote, as remotes
    /// keep no finer.
    fn copied_as(&self, copy: &Self) -> bool {
        let (Some(source), Some(copied)) = (self.modified, copy.modified) else {
            return false;
        };
        let seconds = |time: SystemTime| time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs());
        let same_time = if self.remote || copy.remote {
            seconds(source).is_some() && seconds(source) == seconds(copied)
        } else {
            source == copied
        };
        self.size == copy.size && same_time
    }
}

/// The file at `path`, on disk or as `remote` found it; `None` for anything
/// else, nothing, or what can't be told.
fn file_at(path: &str, remote: &HashMap<String, Option<Stat>>) -> Option<FileAt> {
    if local_path(path).is_some() {
        let found = on_disk(path).flatten()?;
        return found.is_file().then(|| FileAt {
            size: found.len(),
            modified: found.modified().ok(),
            remote: false,
        });
    }
    let found = remote.get(path)?.as_ref()?;
    found.is_file().then(|| FileAt {
        size: found.size,
        modified: found
            .modified_at
            .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds)),
        remote: true,
    })
}

/// Whether `placed` is the stage the job put in place, by the inode the
/// journal kept before it went there.
fn placed_by(kept: Option<&StoredItem>, placed: &std::fs::Metadata) -> bool {
    kept.and_then(|item| item.stage_ino) == Some(placed.ino())
}

/// Whether the source `from` of a move is as it was when it was copied to
/// `to`, so removing it loses nothing: a file unchanged, or a folder whose
/// files that are left are each the same size and age as their copies. A
/// folder's own times change as its removal goes, so only it being the
/// same folder counts.
fn unchanged(kept: Option<&StoredItem>, from: &str, to: &str) -> bool {
    let same_item = kept
        .and_then(|item| item.snapshot.as_deref())
        .and_then(Snapshot::from_stored)
        .zip(Snapshot::take(from))
        .is_some_and(|(then, now)| {
            if then.is_folder() {
                then.same_item(&now)
            } else {
                then.matches(&now)
            }
        });
    let (Some(from), Some(to)) = (local_path(from), local_path(to)) else {
        return false;
    };
    same_item && copied_whole(&from, &to)
}

/// Whether `copy` holds everything `source` does: each file the same size
/// and age, each link to the same place.
fn copied_whole(source: &std::path::Path, copy: &std::path::Path) -> bool {
    let (Ok(source_meta), Ok(copy_meta)) = (
        std::fs::symlink_metadata(source),
        std::fs::symlink_metadata(copy),
    ) else {
        return false;
    };
    let (kind, copy_kind) = (source_meta.file_type(), copy_meta.file_type());
    if kind.is_symlink() {
        return copy_kind.is_symlink()
            && std::fs::read_link(source).ok() == std::fs::read_link(copy).ok();
    }
    if kind.is_dir() {
        let Ok(entries) = std::fs::read_dir(source) else {
            return false;
        };
        return copy_kind.is_dir()
            && entries.into_iter().all(|entry| {
                entry.is_ok_and(|entry| copied_whole(&entry.path(), &copy.join(entry.file_name())))
            });
    }
    copy_kind.is_file()
        && source_meta.len() == copy_meta.len()
        && source_meta.modified().ok() == copy_meta.modified().ok()
}

/// What was at each remote path `request` names, `None` where nothing was,
/// as far as could be told. A copy's source is looked at only when
/// something is at its destination.
async fn looked_up(remotes: &Remotes, request: &JobRequest) -> HashMap<String, Option<Stat>> {
    let mut paths: Vec<&String> = Vec::new();
    let mut copies: Vec<&BatchItem> = Vec::new();
    match request {
        JobRequest::Copy(transfer) => copies.extend(&transfer.items),
        JobRequest::Move(transfer) => transfer.items.iter().for_each(|item| {
            paths.push(&item.from);
            paths.push(&item.to);
        }),
        JobRequest::Delete(delete) => paths.extend(&delete.paths),
        JobRequest::Sync(sync) => {
            paths.extend(&sync.trash);
            copies.extend(&sync.items);
        }
        _ => {}
    }

    let mut found = HashMap::new();
    for path in paths {
        look_at(remotes, path, &mut found).await;
    }
    for item in copies {
        look_at(remotes, &item.to, &mut found).await;
        let placed = match local_path(&item.to) {
            Some(_) => {
                let to = item.to.clone();
                jobs::blocking(move || Ok(matches!(on_disk(&to), Some(Some(_)))))
                    .await
                    .unwrap_or(false)
            }
            None => matches!(found.get(&item.to), Some(Some(_))),
        };
        if placed {
            look_at(remotes, &item.from, &mut found).await;
        }
    }
    found
}

/// Puts what's at `path` in `found`, if it's a remote path not looked at
/// yet and what's there can be told.
async fn look_at(remotes: &Remotes, path: &str, found: &mut HashMap<String, Option<Stat>>) {
    if !matches!(Location::parse(path), Location::Remote(_)) || found.contains_key(path) {
        return;
    }
    if let Some(there) = remote_lookup(remotes, path).await {
        found.insert(path.to_string(), there);
    }
}

/// What's at the remote path `path`; `None` when that can't be told.
async fn remote_lookup(remotes: &Remotes, path: &str) -> Option<Option<Stat>> {
    let at = provider::open(remotes, path, None, Role::Browse)
        .await
        .ok()?;
    at.provider().lookup(at.inner()).await.ok()
}

/// The local path `path` names, `~` expanded; `None` for one elsewhere.
fn local_path(path: &str) -> Option<PathBuf> {
    match Location::parse(path) {
        Location::Local(_) => paths::expand(path).ok(),
        _ => None,
    }
}

fn not_like_its_copy(at: &str) -> Error {
    Error::new(
        ErrorKind::Exists,
        "The item is already at the destination, but the original changed after it was \
         copied, or the copy is incomplete, so the original was kept.",
    )
    .at(at)
}

fn cannot_resume() -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        "This kind of job can't be resumed. Dismiss it instead.",
    )
}

fn needs_running(
    found: &HashMap<(String, Option<String>), Found>,
    from: &str,
    to: Option<&str>,
) -> bool {
    matches!(
        found.get(&(from.to_string(), to.map(str::to_string))),
        None | Some(Found::Run)
    )
}

/// `request` with only the items that run again.
fn left_over(
    request: &JobRequest,
    found: &HashMap<(String, Option<String>), Found>,
) -> Option<JobRequest> {
    let items = |items: &[BatchItem]| {
        items
            .iter()
            .filter(|item| needs_running(found, &item.from, Some(&item.to)))
            .cloned()
            .collect::<Vec<_>>()
    };
    let paths = |paths: &[String]| {
        paths
            .iter()
            .filter(|path| needs_running(found, path, None))
            .cloned()
            .collect::<Vec<_>>()
    };
    Some(match request {
        JobRequest::Copy(transfer) => JobRequest::Copy(Transfer {
            items: items(&transfer.items),
            max_concurrency: transfer.max_concurrency,
        }),
        JobRequest::Move(transfer) => JobRequest::Move(Transfer {
            items: items(&transfer.items),
            max_concurrency: transfer.max_concurrency,
        }),
        JobRequest::Delete(delete) => JobRequest::Delete(Delete {
            paths: paths(&delete.paths),
            disposal: delete.disposal,
        }),
        JobRequest::Restore(restore) => JobRequest::Restore(Restore {
            paths: paths(&restore.paths),
        }),
        JobRequest::Sync(sync) => JobRequest::Sync(FolderSync {
            trash: paths(&sync.trash),
            items: items(&sync.items),
            max_concurrency: sync.max_concurrency,
        }),
        _ => return None,
    })
}

fn is_empty(request: &JobRequest) -> bool {
    match request {
        JobRequest::Copy(transfer) | JobRequest::Move(transfer) => transfer.items.is_empty(),
        JobRequest::Delete(delete) => delete.paths.is_empty(),
        JobRequest::Restore(restore) => restore.paths.is_empty(),
        JobRequest::Sync(sync) => sync.trash.is_empty() && sync.items.is_empty(),
        _ => false,
    }
}

/// The outcome of a run, with a batch that ended in an error as its report.
fn outcome_of(result: Result<Outcome>) -> Result<Outcome> {
    match result {
        Ok(outcome) => Ok(outcome),
        Err(mut error) => match error.batch.take() {
            Some(report) => Ok(Outcome::Batch { report }),
            None => Err(error),
        },
    }
}

/// The job's whole outcome: each item of `request` in its place, done or
/// kept back as found, or as the run `ran` reported it.
fn merged(
    request: &JobRequest,
    found: &HashMap<(String, Option<String>), Found>,
    ran: Option<&Outcome>,
) -> Result<Outcome> {
    let (ran_trash, ran_items) = match ran {
        Some(Outcome::Batch { report }) => (None, Some(report)),
        Some(Outcome::Synced { trashed, copied }) => (Some(trashed), Some(copied)),
        _ => (None, None),
    };
    let pairs = |items: &[BatchItem]| {
        items
            .iter()
            .map(|item| (item.from.clone(), Some(item.to.clone())))
            .collect::<Vec<_>>()
    };
    let singles = |paths: &[String]| {
        paths
            .iter()
            .map(|path| (path.clone(), None))
            .collect::<Vec<_>>()
    };

    Ok(match request {
        JobRequest::Copy(transfer) | JobRequest::Move(transfer) => Outcome::Batch {
            report: whole(&pairs(&transfer.items), found, ran_items, false),
        },
        JobRequest::Delete(Delete { paths, .. }) | JobRequest::Restore(Restore { paths }) => {
            Outcome::Batch {
                report: whole(&singles(paths), found, ran_items, false),
            }
        }
        JobRequest::Sync(sync) => Outcome::Synced {
            trashed: whole(&singles(&sync.trash), found, ran_trash, false),
            // A copy the run left out was blocked by its trash, as at first.
            copied: whole(&pairs(&sync.items), found, ran_items, true),
        },
        _ => return Err(cannot_resume()),
    })
}

/// One report for `items`, in order.
fn whole(
    items: &[(String, Option<String>)],
    found: &HashMap<(String, Option<String>), Found>,
    ran: Option<&BatchReport>,
    leave_out_unreported: bool,
) -> BatchReport {
    let mut reported: HashMap<(String, Option<String>), ItemReport> = ran
        .map(|report| {
            report
                .items
                .iter()
                .map(|item| ((item.from.clone(), item.to.clone()), item.clone()))
                .collect()
        })
        .unwrap_or_default();
    let mut index = 0;
    let mut reports = Vec::new();
    for (from, to) in items {
        let key = (from.clone(), to.clone());
        let report = match found.get(&key) {
            Some(Found::Done) => ItemReport::done(index, from.clone(), to.clone()),
            Some(Found::Kept(error)) => {
                ItemReport::error(index, from.clone(), to.clone(), error.clone(), false)
            }
            _ => match reported.remove(&key) {
                Some(report) => ItemReport { index, ..report },
                None if leave_out_unreported => continue,
                None => ItemReport::unstarted(index, from.clone(), to.clone()),
            },
        };
        reports.push(report);
        index += 1;
    }
    BatchReport::new(reports, ran.is_some_and(|report| report.cancelled))
}

/// Where a batch rename was, as [`super::run::cursor`] wrote it.
#[derive(Debug, Deserialize)]
struct Cursor {
    step: usize,
    back: bool,
}

/// Where an interrupted batch rename starts again: past the step the
/// journal says it was about to take, if that step happened, or at it.
async fn rename_from(remotes: &Remotes, rename: &Rename, cursor: Option<&str>) -> RenameFrom {
    let Some(Cursor { step, back }) = cursor.and_then(|cursor| serde_json::from_str(cursor).ok())
    else {
        return RenameFrom::Step(0);
    };
    let Some(at) = rename.steps.get(step) else {
        return RenameFrom::Step(0);
    };
    // Going forward, the step renamed `from` to `to`; going back, the
    // other way.
    let (left, reached) = if back {
        (&at.to, &at.from)
    } else {
        (&at.from, &at.to)
    };
    let happened = !exists(remotes, left).await.unwrap_or(true)
        && exists(remotes, reached).await.unwrap_or(false);
    match (back, happened) {
        (false, true) => RenameFrom::Step(step + 1),
        (false, false) => RenameFrom::Step(step),
        (true, true) => RenameFrom::Undoing(step),
        (true, false) => RenameFrom::Undoing(step + 1),
    }
}

/// Whether anything is at `path`, local or on a remote; `None` when that
/// can't be told.
async fn exists(remotes: &Remotes, path: &str) -> Option<bool> {
    if let Some(local) = local_path(path) {
        return jobs::blocking(move || Ok(std::fs::symlink_metadata(local).is_ok()))
            .await
            .ok();
    }
    if !matches!(Location::parse(path), Location::Remote(_)) {
        return None;
    }
    let at = provider::open(remotes, path, None, Role::Browse)
        .await
        .ok()?;
    at.provider()
        .lookup(at.inner())
        .await
        .ok()
        .map(|found| found.is_some())
}

/// Clears up after the interrupted job `id`, dismissed, or one a crash cut
/// short as it cancelled: removes its stages, local ones by name and root's
/// by their prefix, remote ones as far as the remote lets it. A batch
/// rename puts its names back instead.
pub async fn discard(remotes: &Remotes, id: &str, request: JobRequest, kept: &Kept) {
    if let JobRequest::Rename(rename) = request {
        let from = match rename_from(remotes, &rename, kept.cursor.as_deref()).await {
            RenameFrom::Step(taken) => RenameFrom::Undoing(taken),
            undoing => undoing,
        };
        let job = JobCtx::detached(jobs::Jobs::default(), None);
        let renamed = renamed_from(&job, remotes, rename, from).await;
        if let Some(stuck) = renamed.stuck {
            eprintln!(
                "phyle: putting back the names of {id} stopped: {}",
                stuck.reason.message
            );
        }
        return;
    }

    let mut folders = kept
        .items
        .iter()
        .filter_map(|item| item.target.as_deref())
        .filter_map(parent_of)
        .collect::<Vec<_>>();
    match &request {
        JobRequest::Archive(archive) => folders.extend(parent_of(&archive.destination)),
        JobRequest::Extract(extract) => folders.push(extract.destination_directory.clone()),
        _ => {}
    }
    folders.sort();
    folders.dedup();

    let local = folders
        .iter()
        .filter_map(|folder| local_path(folder))
        .collect::<Vec<_>>();
    let owner = id.to_string();
    let _ = jobs::blocking(move || {
        for folder in local {
            remove_stages_in(&folder, &owner);
        }
        Ok(())
    })
    .await;

    // A remote folder is listed once, as a job may have many items there.
    for folder in folders
        .iter()
        .filter(|folder| matches!(Location::parse(folder), Location::Remote(_)))
    {
        let Ok(at) = provider::open(remotes, folder, None, Role::Transfer).await else {
            continue;
        };
        let listing = match at.provider().list(at.inner()).await {
            Ok(listing) => futures::TryStreamExt::try_concat(listing).await,
            Err(error) => Err(error),
        };
        for entry in listing.unwrap_or_default() {
            if is_stage_of(&entry.name, id) {
                let stage = crate::provider::object::join(at.inner(), &entry.name);
                if let Err(error) = at.provider().delete(&stage).await {
                    eprintln!(
                        "phyle: {} couldn't be removed: {}",
                        entry.name, error.message
                    );
                }
            }
        }
    }
}

/// The folder `path` is in, as a path of the same kind.
fn parent_of(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('/');
    let (parent, _) = trimmed.rsplit_once('/')?;
    Some(
        if parent.is_empty() || parent.ends_with(':') || parent.ends_with("//") {
            format!("{parent}/")
        } else {
            parent.to_string()
        },
    )
}

/// Removes job `id`'s stages in `folder`. One that belongs to another user,
/// root's after a sudo item, is left and said.
fn remove_stages_in(folder: &std::path::Path, id: &str) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    // SAFETY: geteuid has no preconditions and can't fail.
    let me = unsafe { libc::geteuid() };
    for entry in entries.flatten() {
        if !is_stage_of(&entry.file_name().to_string_lossy(), id) {
            continue;
        }
        let path = entry.path();
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.uid() != me => eprintln!(
                "phyle: {} belongs to another user, so it was left there",
                path.display()
            ),
            Ok(_) => {
                if let Err(error) = local::remove(&path) {
                    eprintln!(
                        "phyle: {} couldn't be removed: {}",
                        path.display(),
                        error.message
                    );
                }
            }
            Err(_) => {}
        }
    }
}

/// Whether `name` is one of job `id`'s stages: `.phyle-<id>.…` for the one
/// thing it makes, `.phyle-<id>-<position>.…` for one of its items.
fn is_stage_of(name: &str, id: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(".phyle-")
        .and_then(|rest| rest.strip_prefix(id))
    else {
        return false;
    };
    if rest.starts_with('.') {
        return true;
    }
    rest.strip_prefix('-')
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(position, _)| {
            !position.is_empty() && position.bytes().all(|byte| byte.is_ascii_digit())
        })
}
