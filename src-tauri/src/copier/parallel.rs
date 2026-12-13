//! The parallel copy: the batch is walked once into a flat plan, then its
//! folders are made, its files copied across a pool of worker threads, its
//! symlinks made, and its folders' times and permissions set.

use std::cell::Cell;
use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use super::file::carry_metadata;
use super::left;
use super::plan::{enter, refuse_folder_at, resolve_source, Planned, Source};
use super::progress::{Tally, STEP};
use super::stage::{unstaged, StagedReplace};
use super::symlink::copy_link;
use super::walk::{make_folder, Walk};
use super::{is_cancel, settle, CopyItem, Placing, Symlinks};
use crate::error::{Error, Result};
use crate::model::Progress;
use crate::paths;

/// One item of the flat plan.
struct Step {
    from: PathBuf,
    to: PathBuf,
    overwrite: bool,
    /// A folder already there, in a stage an earlier run left.
    kept: bool,
}

/// A batch walked into the folders to make and files to copy, each with its
/// source's metadata, and the links to make, with what couldn't be planned.
#[derive(Default)]
struct FlatPlan {
    folders: Vec<(Step, fs::Metadata)>,
    files: Vec<(Step, fs::Metadata)>,
    links: Vec<Step>,
    total_bytes: u64,
    total_entries: u64,
    /// What an earlier run already copied, in a stage it left.
    kept_bytes: u64,
    kept_entries: u64,
    failures: Vec<Error>,
}

impl FlatPlan {
    /// Adds `from` and everything below it. A child that can't be planned
    /// joins the failures, and the rest of the tree is still planned.
    /// With `continuing`, it goes into a stage an earlier run left, and
    /// what's there is kept or removed as [`left`] says.
    fn add(
        &mut self,
        from: &Path,
        to: &Path,
        overwrite: bool,
        symlinks: Symlinks,
        continuing: bool,
        entered: &mut HashSet<PathBuf>,
    ) -> Result<()> {
        let step = |kept: bool| Step {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            overwrite,
            kept,
        };

        let metadata = match resolve_source(from, symlinks)? {
            Source::Link => {
                if continuing {
                    left::keep(from, to, None)?;
                }
                paths::ensure_free(to, overwrite)?;
                self.links.push(step(false));
                self.total_entries = self.total_entries.saturating_add(1);
                return Ok(());
            }
            Source::Item(metadata) => metadata,
        };

        let kept = continuing && left::keep(from, to, Some(&metadata))?;
        if !kept {
            paths::ensure_free(to, overwrite)?;
        }

        if !metadata.is_dir() {
            self.total_bytes = self.total_bytes.saturating_add(metadata.len());
            self.total_entries = self.total_entries.saturating_add(1);
            if kept {
                self.kept_bytes = self.kept_bytes.saturating_add(metadata.len());
                self.kept_entries = self.kept_entries.saturating_add(1);
                return Ok(());
            }
            refuse_folder_at(to, overwrite)?;
            self.files.push((step(false), metadata));
            return Ok(());
        }

        if !kept && overwrite && paths::exists(to)? {
            return Err(paths::wrong_type(to));
        }

        enter(from, entered)?;
        self.folders.push((step(kept), metadata));
        self.total_entries = self.total_entries.saturating_add(1);

        let children = fs::read_dir(from)
            .map_err(|error| Error::io("Unable to read source directory", from, error))?;

        for child in children {
            let child = match child {
                Ok(child) => child,
                Err(error) => {
                    self.failures.push(Error::io(
                        "Unable to read source directory entry",
                        from,
                        error,
                    ));
                    continue;
                }
            };

            if let Err(error) = self.add(
                &child.path(),
                &to.join(child.file_name()),
                overwrite,
                symlinks,
                continuing,
                entered,
            ) {
                self.failures.push(error);
            }
        }

        Ok(())
    }
}

/// Destination folders that couldn't be made; nothing below them is tried.
#[derive(Default)]
struct Blocked(Vec<PathBuf>);

impl Blocked {
    fn covers(&self, path: &Path) -> bool {
        self.0.iter().any(|blocked| path.starts_with(blocked))
    }
}

/// An item copied into its stage, to be placed once its contents are.
struct Staged {
    item: Planned,
    stage: StagedReplace,
    folder: bool,
}

impl Staged {
    /// Whether `error` is about this item: it names its source or a path in
    /// its stage.
    fn owns(&self, error: &Error) -> bool {
        error.path.as_deref().is_some_and(|path| {
            Path::new(path).starts_with(&self.item.from)
                || Path::new(path).starts_with(self.stage.path())
        })
    }

    /// Puts the stage in place, after `failed` said whether some of it
    /// failed: a file that failed is thrown away, a folder placed with what
    /// copied.
    fn place(self, failed: bool) -> Result<()> {
        let Self {
            item,
            stage,
            folder,
        } = self;
        if failed && !folder {
            return Ok(());
        }
        // A folder that couldn't be made has nothing to place.
        if folder && failed && !stage.path().is_dir() {
            return Ok(());
        }
        let replacing = item.overwrite && !folder;
        if replacing {
            stage.flush(&item.to)?;
        }
        Placing::before(item.placing.as_ref(), stage.path());
        if replacing {
            stage.finish(&item.to)
        } else {
            stage.place_new(&item.to)
        }
    }
}

/// Copies a batch with `workers` threads copying files at once, each item
/// into its stage and then into place, as [`super::copy_all`] does.
/// Failures are collected as there; a cancel stops everything and throws
/// the stages away. For solid-state or remote storage: on a spinning disk
/// the threads fight over the head, so use `copy_all`.
pub fn copy_parallel<F, C>(
    items: &[CopyItem],
    workers: usize,
    on_progress: F,
    checkpoint: C,
) -> Result<()>
where
    F: Fn(Progress) + Sync,
    C: Fn(Option<&Path>) -> Result<()> + Sync,
{
    let mut plan = FlatPlan::default();
    let mut entered = HashSet::new();
    let mut staged = Vec::new();

    for item in Planned::resolve_all(items)? {
        checkpoint(Some(&item.from))?;

        match stage_item(&mut plan, item, &mut entered) {
            Ok(Some(item)) => staged.push(item),
            Ok(None) => {}
            Err(error) if is_cancel(&error) => return Err(error),
            Err(error) => plan.failures.push(error),
        }
    }

    let (total_bytes, total_entries) = (plan.total_bytes, plan.total_entries);
    let report = |bytes: u64, entries: u64, current: Current| {
        on_progress(Progress {
            processed_bytes: bytes.min(total_bytes),
            total_bytes,
            processed_entries: entries.min(total_entries),
            total_entries,
            current_path: current.path,
            current_bytes: current.bytes.min(current.total_bytes),
            current_total_bytes: current.total_bytes,
        });
    };

    report(plan.kept_bytes, plan.kept_entries, Current::none());

    let mut failures = std::mem::take(&mut plan.failures);
    let mut blocked = Blocked::default();

    // Folders first, outermost first. Each is made fresh, so a copy never
    // merges into a folder that appeared after planning; only one an
    // earlier run of the job left in its stage is carried on in.
    let mut entries = plan.kept_entries;
    for (folder, _) in &plan.folders {
        checkpoint(Some(&folder.from))?;

        if blocked.covers(&folder.to) {
            continue;
        }
        if folder.kept {
            entries += 1;
            continue;
        }

        match make_folder(&folder.to) {
            Ok(()) => entries += 1,
            Err(error) => {
                blocked.0.push(folder.to.clone());
                failures.push(error);
            }
        }
    }

    let pool = Pool {
        files: &plan.files,
        blocked: &blocked,
        next: AtomicUsize::new(0),
        bytes: AtomicU64::new(plan.kept_bytes),
        entries: AtomicU64::new(entries),
        reported: AtomicU64::new(0),
        cancelled: AtomicBool::new(false),
        failures: Mutex::new(Vec::new()),
    };
    pool.run(workers, total_bytes, &checkpoint, &report);

    let mut file_failures = pool.failures.into_inner().expect("copy failures lock");
    // The cancel the workers caught, with the path it stopped at.
    if let Some(index) = file_failures.iter().position(is_cancel) {
        return Err(file_failures.swap_remove(index));
    }

    failures.append(&mut file_failures);
    let copied = pool.bytes.into_inner();
    let mut entries = pool.entries.into_inner();

    for link in &plan.links {
        checkpoint(Some(&link.from))?;

        if blocked.covers(&link.to) {
            continue;
        }

        match copy_link(&link.from, &link.to, link.overwrite) {
            Ok(()) => {
                entries += 1;
                report(copied, entries, Current::at(&link.from));
            }
            Err(error) => failures.push(error),
        }
    }

    // Folder times and permissions last, now that their contents exist.
    for (folder, metadata) in &plan.folders {
        if blocked.covers(&folder.to) {
            continue;
        }

        if let Ok(handle) = File::open(&folder.to) {
            carry_metadata(&handle, metadata);
        }
    }

    // Each stage goes in place, its failures named at its destination.
    let mut placed = Vec::new();
    for item in staged {
        let mut failed = false;
        for failure in &mut failures {
            if item.owns(failure) {
                failed = true;
                *failure = unstaged(failure.clone(), item.stage.path(), &item.item.to);
            }
        }
        checkpoint(Some(&item.item.from))?;
        if let Err(error) = item.place(failed) {
            placed.push(error);
        }
    }
    failures.append(&mut placed);

    report(total_bytes, total_entries, Current::none());
    settle(failures)
}

/// Plans `item` into `plan`, bound for its stage. What's in the way at its
/// destination is refused here, before anything copies. A link is planned
/// in place, since making one is a single step: `None`.
fn stage_item(
    plan: &mut FlatPlan,
    item: Planned,
    entered: &mut HashSet<PathBuf>,
) -> Result<Option<Staged>> {
    let (from, to, overwrite) = (item.from.as_path(), item.to.as_path(), item.overwrite);
    let metadata = match resolve_source(from, item.symlinks)? {
        Source::Link => {
            plan.add(from, to, overwrite, item.symlinks, false, entered)?;
            return Ok(None);
        }
        Source::Item(metadata) => metadata,
    };

    paths::ensure_free(to, overwrite)?;
    if metadata.is_dir() {
        if overwrite && paths::exists(to)? {
            return Err(paths::wrong_type(to));
        }
    } else {
        refuse_folder_at(to, overwrite)?;
    }

    let (stage, left) =
        StagedReplace::continued(to, item.stage.as_deref(), "copy", metadata.is_dir())?;
    plan.add(from, stage.path(), false, item.symlinks, left, entered)
        .map_err(|error| unstaged(error, stage.path(), to))?;
    Ok(Some(Staged {
        folder: metadata.is_dir(),
        item,
        stage,
    }))
}

/// The file a report names, with how far into it the copy is.
struct Current {
    path: Option<String>,
    bytes: u64,
    total_bytes: u64,
}

impl Current {
    fn none() -> Self {
        Self {
            path: None,
            bytes: 0,
            total_bytes: 0,
        }
    }

    fn at(path: &Path) -> Self {
        Self {
            path: Some(path.to_string_lossy().into_owned()),
            ..Self::none()
        }
    }
}

/// The file copies of one parallel batch, shared by its workers.
struct Pool<'a> {
    files: &'a [(Step, fs::Metadata)],
    blocked: &'a Blocked,
    next: AtomicUsize,
    bytes: AtomicU64,
    entries: AtomicU64,
    /// The byte count last reported.
    reported: AtomicU64,
    cancelled: AtomicBool,
    failures: Mutex<Vec<Error>>,
}

impl Pool<'_> {
    /// Copies every file with up to `workers` threads, each taking the next
    /// file until none is left or one was cancelled.
    fn run<C, R>(&self, workers: usize, total_bytes: u64, checkpoint: &C, report: &R)
    where
        C: Fn(Option<&Path>) -> Result<()> + Sync,
        R: Fn(u64, u64, Current) + Sync,
    {
        let workers = workers.max(1).min(self.files.len().max(1));

        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| self.work(total_bytes, checkpoint, report));
            }
        });
    }

    fn work<C, R>(&self, total_bytes: u64, checkpoint: &C, report: &R)
    where
        C: Fn(Option<&Path>) -> Result<()> + Sync,
        R: Fn(u64, u64, Current) + Sync,
    {
        // The worker's own walk counts the bytes of each file as they copy;
        // what it grew by since its last report joins the batch's count.
        let seen = Cell::new(0_u64);
        let mut walk = Walk::new(
            |progress: Progress| {
                let grown = progress.processed_bytes.saturating_sub(seen.get());
                seen.set(progress.processed_bytes);
                let bytes = self.bytes.fetch_add(grown, Ordering::Relaxed) + grown;
                let entries = self.entries.load(Ordering::Relaxed);
                self.report_step(bytes, entries, total_bytes, report, || Current {
                    path: progress.current_path.clone(),
                    bytes: progress.current_bytes,
                    total_bytes: progress.current_total_bytes,
                });
            },
            checkpoint,
        );
        walk.tally = Tally::unbounded();

        while !self.cancelled.load(Ordering::Relaxed) {
            let Some((file, metadata)) = self.files.get(self.next.fetch_add(1, Ordering::Relaxed))
            else {
                break;
            };

            if self.blocked.covers(&file.to) {
                continue;
            }

            match walk.write_file(&file.from, &file.to, metadata, file.overwrite) {
                Ok(()) => {
                    let entries = self.entries.fetch_add(1, Ordering::Relaxed) + 1;
                    let bytes = self.bytes.load(Ordering::Relaxed);
                    self.report_step(bytes, entries, total_bytes, report, || {
                        Current::at(&file.from)
                    });
                }
                Err(error) => {
                    if is_cancel(&error) {
                        self.cancelled.store(true, Ordering::Relaxed);
                    }

                    self.failures
                        .lock()
                        .expect("copy failures lock")
                        .push(error);
                }
            }
        }
    }

    /// Reports when the byte count grew by a [`STEP`] since the last report,
    /// or reached the total. One worker claims each step, so reports stay
    /// sparse however many workers copy at once.
    fn report_step<R>(
        &self,
        bytes: u64,
        entries: u64,
        total_bytes: u64,
        report: &R,
        current: impl FnOnce() -> Current,
    ) where
        R: Fn(u64, u64, Current) + Sync,
    {
        let last = self.reported.load(Ordering::Relaxed);
        if (bytes.saturating_sub(last) >= STEP || (bytes >= total_bytes && last < total_bytes))
            && self
                .reported
                .compare_exchange(last, bytes, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            report(bytes, entries, current());
        }
    }
}
