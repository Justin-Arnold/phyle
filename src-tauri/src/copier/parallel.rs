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
use super::plan::{enter, refuse_folder_at, resolve_source, Planned, Source};
use super::progress::{Tally, STEP};
use super::symlink::copy_link;
use super::walk::{make_folder, Walk};
use super::{is_cancel, settle, CopyItem, Symlinks};
use crate::error::{Error, ErrorKind, Result};
use crate::model::Progress;
use crate::paths;

/// One item of the flat plan.
struct Step {
    from: PathBuf,
    to: PathBuf,
    overwrite: bool,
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
    failures: Vec<Error>,
}

impl FlatPlan {
    /// Adds `from` and everything below it. A child that can't be planned
    /// joins the failures, and the rest of the tree is still planned.
    fn add(
        &mut self,
        from: &Path,
        to: &Path,
        overwrite: bool,
        symlinks: Symlinks,
        entered: &mut HashSet<PathBuf>,
    ) -> Result<()> {
        let step = || Step {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            overwrite,
        };

        let metadata = match resolve_source(from, symlinks)? {
            Source::Link => {
                paths::ensure_free(to, overwrite)?;
                self.links.push(step());
                self.total_entries = self.total_entries.saturating_add(1);
                return Ok(());
            }
            Source::Item(metadata) => metadata,
        };

        paths::ensure_free(to, overwrite)?;

        if !metadata.is_dir() {
            refuse_folder_at(to, overwrite)?;
            self.total_bytes = self.total_bytes.saturating_add(metadata.len());
            self.total_entries = self.total_entries.saturating_add(1);
            self.files.push((step(), metadata));
            return Ok(());
        }

        if overwrite && paths::exists(to)? {
            return Err(paths::wrong_type(to));
        }

        enter(from, entered)?;
        self.folders.push((step(), metadata));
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

/// Copies a batch with `workers` threads copying files at once, each file
/// copied as [`super::copy_all`] copies it. Failures are collected as there;
/// a cancel stops everything. For solid-state or remote storage: on a
/// spinning disk the threads fight over the head, so use `copy_all`.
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

    for item in Planned::resolve_all(items)? {
        checkpoint(Some(&item.from))?;

        if let Err(error) = plan.add(
            &item.from,
            &item.to,
            item.overwrite,
            item.symlinks,
            &mut entered,
        ) {
            if is_cancel(&error) {
                return Err(error);
            }

            plan.failures.push(error);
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

    report(0, 0, Current::none());

    let mut failures = std::mem::take(&mut plan.failures);
    let mut blocked = Blocked::default();
    let mut entries = 0_u64;

    // Folders first, outermost first. Each is made fresh, so a copy never
    // merges into a folder that appeared after planning.
    for (folder, _) in &plan.folders {
        checkpoint(Some(&folder.from))?;

        if blocked.covers(&folder.to) {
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
        bytes: AtomicU64::new(0),
        entries: AtomicU64::new(entries),
        reported: AtomicU64::new(0),
        cancelled: AtomicBool::new(false),
        failures: Mutex::new(Vec::new()),
    };
    pool.run(workers, total_bytes, &checkpoint, &report);

    let mut file_failures = pool.failures.into_inner().expect("copy failures lock");
    if file_failures.iter().any(is_cancel) {
        return Err(Error::new(
            ErrorKind::Cancelled,
            "The file operation was cancelled.",
        ));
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

    report(total_bytes, total_entries, Current::none());
    settle(failures)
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
