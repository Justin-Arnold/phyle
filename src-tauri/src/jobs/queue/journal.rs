//! The queue's journal: what each job is and how far it got, written as it
//! runs so a job a quit or crash cut short can come back and resume.
//!
//! A job's row and its items are written before it can start, and its
//! status as it changes. Most notes are written a little later, grouped
//! into one commit: progress at most once a second per job, the rest
//! within a quarter second. A note the work depends on, such as the
//! placing of an item's stage, is written before its sender goes on.
//!
//! The request is kept without its items, which are rows of their own, and
//! without passwords: [`StoredRequest`] has no field for one.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::request::{
    Archive, Delete, Extract, FolderSync, JobRequest, JobStart, Measure, Rename, RenameStep,
    Restore, Transfer,
};
use super::JobStatus;
use crate::copier::Symlinks;
use crate::db::{
    Batch, ItemPhase, ItemRow, JobFollowUp, JobRow, JournalWriter, StoredItem, StoredJob,
};
use crate::disk::cleanup::{CheckedPath, Cleanup, CleanupAction};
use crate::error::Result;
use crate::jobs::Positions;
use crate::transfer::{BatchItem, Disposal};

/// How often a job's progress is written, at most.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);
/// How long a note waits for others to share its commit, at most.
const GROUP_FOR: Duration = Duration::from_millis(250);
/// How often the log is written into the file.
const CHECKPOINT_EVERY: Duration = Duration::from_secs(30);

/// Something to write about a job.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    /// A new job and its items, before it can start.
    Begin(JobRow),
    /// A job's status changed, with its error when it failed.
    Status {
        id: String,
        status: JobStatus,
        error: Option<String>,
        follow_up: JobFollowUp,
    },
    /// A job got further.
    Progress { id: String, progress: Value },
    /// A retry queued a finished job again, to run these items.
    Requeued { id: String, items: Vec<ItemRow> },
    /// A finished job was dismissed.
    Dismissed { id: String },
    /// How far some of a job's items got.
    Items {
        id: String,
        phases: Vec<(u32, ItemPhase, Option<String>)>,
    },
    /// An item's stage is about to be put in place.
    Placing {
        id: String,
        position: u32,
        stage_ino: u64,
        snapshot: String,
    },
    /// Where a batch rename has got to.
    Cursor { id: String, cursor: String },
    /// Items that moved together take their tags with them: each `(from,
    /// to)`, all at once.
    MoveTags { moves: Vec<(String, String)> },
    /// A job's items are no longer needed: what it left was cleared up.
    Forget { id: String },
    /// An interrupted job can't resume any more: its remote now points
    /// somewhere else. Its items stay, to show until it's dismissed.
    Unresumable { id: String },
}

impl Note {
    /// Whether it can wait to share a commit with later notes.
    fn can_wait(&self) -> bool {
        matches!(self, Self::Progress { .. } | Self::Items { .. })
    }
}

/// Where the queue writes what its jobs do: the database, or a list in
/// tests.
pub trait Journal: Send + Sync + 'static {
    /// Sends `note`, to be written soon.
    fn note(&self, note: Note);

    /// Sends `note` and waits until it's written: true once it is, false if
    /// it couldn't be. Blocks, so the queue calls it off the async threads.
    fn write(&self, note: Note) -> bool;

    /// Wait for earlier notes. Only the database journal buffers writes.
    fn flush(&self) -> bool {
        true
    }

    /// Drain and close the writer on exit. Never publish a copy after a failed write.
    fn finish(&self, within: Duration) -> bool;
}

/// A journal that writes nothing, for a store whose writer couldn't open.
pub struct NoJournal;

impl Journal for NoJournal {
    fn note(&self, _note: Note) {}

    fn write(&self, _note: Note) -> bool {
        false
    }

    fn finish(&self, _within: Duration) -> bool {
        false
    }
}

enum Message {
    Note(Note),
    Write(Note, SyncSender<bool>),
    Flush(SyncSender<bool>),
    Finish(SyncSender<bool>),
}

/// The payload of [`crate::events::TAGS_MOVED`]: tags moved with items a
/// job moved, so the UI reads them again.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct TagsMoved;

/// A committed change to the Log's entries or their eligibility for clearing.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct JournalChanged;

/// The journal in the database, written on a thread of its own.
pub struct DbJournal {
    sender: Sender<Message>,
}

impl DbJournal {
    /// Starts the writer thread. Notify the UI of tag moves and Log changes
    /// only after a successful commit, when it can read the new values.
    pub fn start(
        writer: JournalWriter,
        tags_moved: impl Fn() + Send + 'static,
        journal_changed: impl Fn() + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name("phyle-journal".into())
            .spawn(move || serve(writer, receiver, tags_moved, journal_changed));
        if let Err(error) = spawned {
            eprintln!("phyle: the job journal couldn't start: {error}");
        }
        Self { sender }
    }
}

impl Journal for DbJournal {
    fn note(&self, note: Note) {
        let _ = self.sender.send(Message::Note(note));
    }

    fn write(&self, note: Note) -> bool {
        let (done, written) = mpsc::sync_channel(1);
        if self.sender.send(Message::Write(note, done)).is_err() {
            return false;
        }
        written.recv().unwrap_or(false)
    }

    fn flush(&self) -> bool {
        let (done, flushed) = mpsc::sync_channel(1);
        self.sender.send(Message::Flush(done)).is_ok() && flushed.recv().unwrap_or(false)
    }

    fn finish(&self, within: Duration) -> bool {
        let (done, flushed) = mpsc::sync_channel(1);
        self.sender.send(Message::Finish(done)).is_ok()
            && flushed.recv_timeout(within).unwrap_or(false)
    }
}

/// What the writer thread holds between commits.
#[derive(Default)]
struct Waiting {
    /// Notes in the order they came, but progress.
    notes: Vec<Note>,
    /// Whose writes wait on the next commit.
    acks: Vec<SyncSender<bool>>,
    finish: Option<SyncSender<bool>>,
    failed: bool,
    /// Each job's latest progress not yet written.
    progress: HashMap<String, Value>,
    /// When the first note that can wait came.
    since: Option<Instant>,
}

impl Waiting {
    fn take(&mut self, message: Message) {
        match message {
            Message::Note(Note::Progress { id, progress }) => {
                self.progress.insert(id, progress);
                self.since.get_or_insert_with(Instant::now);
            }
            Message::Note(note) => {
                if note.can_wait() {
                    self.since.get_or_insert_with(Instant::now);
                } else {
                    self.since = Some(Instant::now() - GROUP_FOR);
                }
                self.notes.push(note);
            }
            Message::Write(note, ack) => {
                self.notes.push(note);
                self.acks.push(ack);
            }
            Message::Flush(ack) => self.acks.push(ack),
            Message::Finish(done) => self.finish = Some(done),
        }
    }

    /// Whether a commit is due: someone waits on one, or a note has waited
    /// long enough.
    fn due(&self) -> bool {
        !self.acks.is_empty()
            || self.finish.is_some()
            || self.since.is_some_and(|since| since.elapsed() >= GROUP_FOR)
    }
}

fn serve(
    mut writer: JournalWriter,
    receiver: Receiver<Message>,
    tags_moved: impl Fn(),
    journal_changed: impl Fn(),
) {
    let mut waiting = Waiting::default();
    let mut progress_written: HashMap<String, Instant> = HashMap::new();
    let mut checkpointed = Instant::now();

    loop {
        let open = match receiver.recv_timeout(GROUP_FOR) {
            Ok(message) => {
                waiting.take(message);
                true
            }
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => false,
        };
        while let Ok(message) = receiver.try_recv() {
            waiting.take(message);
        }

        let flushing = waiting.finish.is_some() || !open;
        let progress_due = waiting.progress.keys().any(|id| {
            progress_written
                .get(id)
                .is_none_or(|at| at.elapsed() >= PROGRESS_EVERY)
        });
        if waiting.due() || flushing || progress_due {
            let moves = writer.tag_moves();
            if commit(&mut writer, &mut waiting, &mut progress_written, flushing) {
                journal_changed();
            }
            if writer.tag_moves() != moves {
                tags_moved();
            }
        }
        if flushing {
            drop(writer);
            if let Some(done) = waiting.finish.take() {
                let _ = done.send(!waiting.failed);
            }
            return;
        }
        if checkpointed.elapsed() >= CHECKPOINT_EVERY {
            let _ = writer.checkpoint();
            checkpointed = Instant::now();
        }
    }
}

/// Writes what's waiting in one commit. Progress is written when it's due,
/// when its job's status changes, and when `flushing`.
/// Returns whether the Log needs refreshing. Progress alone doesn't change it.
fn commit(
    writer: &mut JournalWriter,
    waiting: &mut Waiting,
    progress_written: &mut HashMap<String, Instant>,
    flushing: bool,
) -> bool {
    let notes = std::mem::take(&mut waiting.notes);
    let mut progress = std::mem::take(&mut waiting.progress);
    let now = Instant::now();
    let at = now_millis();

    let result = writer.write(|batch| {
        for note in &notes {
            if let Note::Status { id, .. } = note {
                if let Some(value) = progress.remove(id) {
                    batch.set_progress(id, &value, at)?;
                    progress_written.insert(id.clone(), now);
                }
            }
            write_note(batch, note, at)?;
        }
        let due: Vec<String> = progress
            .keys()
            .filter(|id| {
                flushing
                    || progress_written
                        .get(*id)
                        .is_none_or(|written| written.elapsed() >= PROGRESS_EVERY)
            })
            .cloned()
            .collect();
        for id in due {
            if let Some(value) = progress.remove(&id) {
                batch.set_progress(&id, &value, at)?;
                progress_written.insert(id, now);
            }
        }
        Ok(())
    });
    if let Err(error) = &result {
        eprintln!(
            "phyle: the job journal couldn't be written: {}",
            error.message
        );
    }

    // Progress not yet due waits for the next commit.
    waiting.since = (!progress.is_empty()).then_some(now);
    waiting.progress = progress;
    for ack in waiting.acks.drain(..) {
        let _ = ack.send(result.is_ok());
    }
    waiting.failed |= result.is_err();
    // A finished job's progress is never written again.
    progress_written.retain(|id, _| !notes.iter().any(|note| finishes(note, id)));
    result.is_ok()
        && notes.iter().any(|note| {
            matches!(
                note,
                Note::Begin(_)
                    | Note::Status { .. }
                    | Note::Requeued { .. }
                    | Note::Dismissed { .. }
                    | Note::Forget { .. }
            )
        })
}

fn finishes(note: &Note, job: &str) -> bool {
    matches!(note, Note::Status { id, status, .. } if id == job && status.is_finished())
}

fn write_note(batch: &Batch<'_>, note: &Note, at: i64) -> Result<()> {
    match note {
        Note::Begin(row) => batch.insert_job(row),
        Note::Status {
            id,
            status,
            error,
            follow_up,
        } => batch.set_status(id, status.word(), error.as_deref(), *follow_up, at),
        Note::Progress { id, progress } => batch.set_progress(id, progress, at),
        Note::Requeued { id, items } => {
            batch.set_status(id, JobStatus::Queued.word(), None, JobFollowUp::None, at)?;
            batch.add_items(id, items)
        }
        Note::Dismissed { id } => batch.dismiss(id, at),
        Note::Items { id, phases } => batch.item_phases(id, phases),
        Note::Placing {
            id,
            position,
            stage_ino,
            snapshot,
        } => batch.placing(id, *position, *stage_ino, snapshot),
        Note::Cursor { id, cursor } => batch.cursor(id, cursor),
        Note::MoveTags { moves } => batch.move_tags(moves),
        Note::Forget { id } => batch.forget_items(id),
        Note::Unresumable { id } => batch.unresumable(id),
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// The version of [`StoredRequest`] this Phyle writes. A row of another
/// version can't resume.
const STORED_VERSION: u32 = 1;

/// A job's request as the journal keeps it: what isn't in its items, and
/// never a password.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredRequest {
    pub v: u32,
    #[serde(flatten)]
    pub kind: StoredKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StoredKind {
    Cleanup {
        action: CleanupAction,
        destination: Option<CheckedPath>,
    },
    #[serde(rename_all = "camelCase")]
    Copy {
        max_concurrency: Option<u32>,
    },
    #[serde(rename_all = "camelCase")]
    Move {
        max_concurrency: Option<u32>,
    },
    Delete {
        permanent: bool,
    },
    Restore,
    /// The first `trash` items are trashed; the rest are copied.
    #[serde(rename_all = "camelCase")]
    Sync {
        trash: u32,
        max_concurrency: Option<u32>,
    },
    /// Not resumed; kept so a stage left behind can be found.
    Archive {
        destination: String,
    },
    /// Not resumed; kept so a stage left behind can be found.
    #[serde(rename_all = "camelCase")]
    Extract {
        destination_directory: String,
    },
    Rename,
}

/// An item's own settings, as the journal keeps them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemOptions {
    #[serde(default, skip_serializing_if = "is_false")]
    overwrite: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    follow_symlinks: bool,
    /// A batch rename step's item as named before the job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    item: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// The row to write for job `id` as it starts, or `None` for a job the
/// journal doesn't keep: measuring sizes.
pub fn row_of(id: &str, start: &JobStart, as_root: bool, created_at: u64) -> Option<JobRow> {
    let (kind, items) = stored(&start.request)?;
    let request = serde_json::to_string(&StoredRequest {
        v: STORED_VERSION,
        kind,
    })
    .ok();
    Some(JobRow {
        id: id.to_string(),
        operation: start.request.kind().word().to_string(),
        label: start.label.clone(),
        detail: start.detail.clone(),
        request,
        as_root,
        created_at: i64::try_from(created_at).unwrap_or(i64::MAX),
        items: items
            .into_iter()
            .enumerate()
            .map(|(position, item)| ItemRow {
                position: position as u32,
                ..item
            })
            .collect(),
    })
}

/// The items of `original` that `again`, its retry, runs, at their places
/// in `original`: what a retry writes again. They're found by where they go
/// from and to, since a sync's retry numbers only the copies it runs.
pub fn items_at(original: &JobRequest, again: &JobRequest) -> Vec<ItemRow> {
    let (Some((_, all)), Some((_, wanted))) = (stored(original), stored(again)) else {
        return Vec::new();
    };
    wanted
        .iter()
        .filter_map(|want| {
            all.iter()
                .enumerate()
                .find(|(_, item)| item.source == want.source && item.target == want.target)
                .map(|(position, item)| ItemRow {
                    position: position as u32,
                    ..item.clone()
                })
        })
        .collect()
}

/// Where each item of `request` sits in the journal.
pub fn positions(request: &JobRequest) -> Positions {
    let items = stored(request).map(|(_, items)| items).unwrap_or_default();
    Positions::new(
        items
            .into_iter()
            .enumerate()
            .map(|(position, item)| (position as u32, item.source, item.target)),
    )
}

/// What's kept of `request`, and its items in order; `None` for a measure.
fn stored(request: &JobRequest) -> Option<(StoredKind, Vec<ItemRow>)> {
    Some(match request {
        JobRequest::Cleanup(c) => (
            StoredKind::Cleanup {
                action: c.action,
                destination: c.destination.clone(),
            },
            c.items
                .iter()
                .map(|item| ItemRow {
                    position: 0,
                    source: item.path.clone(),
                    target: c.target(item),
                    options: Some(serde_json::to_string(item).expect("path and stamp")),
                })
                .collect(),
        ),
        JobRequest::Copy(transfer) => (
            StoredKind::Copy {
                max_concurrency: transfer.max_concurrency,
            },
            transfer.items.iter().map(batch_item).collect(),
        ),
        JobRequest::Move(transfer) => (
            StoredKind::Move {
                max_concurrency: transfer.max_concurrency,
            },
            transfer.items.iter().map(batch_item).collect(),
        ),
        JobRequest::Delete(delete) => (
            StoredKind::Delete {
                permanent: delete.disposal == Disposal::Permanent,
            },
            delete.paths.iter().map(|path| path_item(path)).collect(),
        ),
        JobRequest::Restore(restore) => (
            StoredKind::Restore,
            restore.paths.iter().map(|path| path_item(path)).collect(),
        ),
        JobRequest::Sync(sync) => (
            StoredKind::Sync {
                trash: sync.trash.len() as u32,
                max_concurrency: sync.max_concurrency,
            },
            sync.trash
                .iter()
                .map(|path| path_item(path))
                .chain(sync.items.iter().map(batch_item))
                .collect(),
        ),
        JobRequest::Archive(archive) => (
            StoredKind::Archive {
                destination: archive.destination.clone(),
            },
            archive.paths.iter().map(|path| path_item(path)).collect(),
        ),
        JobRequest::Extract(extract) => (
            StoredKind::Extract {
                destination_directory: extract.destination_directory.clone(),
            },
            extract.paths.iter().map(|path| path_item(path)).collect(),
        ),
        JobRequest::Rename(rename) => (
            StoredKind::Rename,
            rename
                .steps
                .iter()
                .map(|step| ItemRow {
                    position: 0,
                    source: step.from.clone(),
                    target: Some(step.to.clone()),
                    options: options_text(&ItemOptions {
                        item: Some(step.item.clone()),
                        ..ItemOptions::default()
                    }),
                })
                .collect(),
        ),
        JobRequest::Measure(_) => return None,
    })
}

fn batch_item(item: &BatchItem) -> ItemRow {
    ItemRow {
        position: 0,
        source: item.from.clone(),
        target: Some(item.to.clone()),
        options: options_text(&ItemOptions {
            overwrite: item.overwrite,
            follow_symlinks: matches!(item.symlink_mode, Symlinks::Follow),
            item: None,
        }),
    }
}

fn path_item(path: &str) -> ItemRow {
    ItemRow {
        position: 0,
        source: path.to_string(),
        target: None,
        options: None,
    }
}

/// `options` as JSON, or `None` when they're all as by default.
fn options_text(options: &ItemOptions) -> Option<String> {
    (options != &ItemOptions::default())
        .then(|| serde_json::to_string(options).ok())
        .flatten()
}

/// The request a stored job runs again, from its kept request and the items
/// to run; `None` when it can't resume: a pack or an extract, or a row
/// another Phyle wrote that this one can't read.
pub fn rebuilt(request: &str, items: &[StoredItem]) -> Option<JobRequest> {
    let stored: StoredRequest = serde_json::from_str(request).ok()?;
    if stored.v != STORED_VERSION {
        return None;
    }
    let batch = |items: &[StoredItem]| -> Option<Vec<BatchItem>> {
        items
            .iter()
            .map(|item| {
                let options = item_options(item);
                Some(BatchItem {
                    from: item.source.clone(),
                    to: item.target.clone()?,
                    overwrite: options.overwrite,
                    symlink_mode: if options.follow_symlinks {
                        Symlinks::Follow
                    } else {
                        Symlinks::Preserve
                    },
                })
            })
            .collect()
    };
    let paths = |items: &[StoredItem]| items.iter().map(|item| item.source.clone()).collect();

    Some(match stored.kind {
        StoredKind::Cleanup {
            action,
            destination,
        } => {
            let batch = Cleanup {
                action,
                destination,
                items: items
                    .iter()
                    .map(|item| {
                        let path: CheckedPath =
                            serde_json::from_str(item.options.as_deref()?).ok()?;
                        (path.path == item.source).then_some(path)
                    })
                    .collect::<Option<Vec<_>>>()?,
            };
            batch.validate().ok()?;
            if items
                .iter()
                .zip(&batch.items)
                .any(|(row, path)| row.target != batch.target(path))
            {
                return None;
            }
            JobRequest::Cleanup(batch)
        }
        StoredKind::Copy { max_concurrency } => JobRequest::Copy(Transfer {
            items: batch(items)?,
            max_concurrency,
        }),
        StoredKind::Move { max_concurrency } => JobRequest::Move(Transfer {
            items: batch(items)?,
            max_concurrency,
        }),
        StoredKind::Delete { permanent } => JobRequest::Delete(Delete {
            paths: paths(items),
            disposal: if permanent {
                Disposal::Permanent
            } else {
                Disposal::Trash
            },
        }),
        StoredKind::Restore => JobRequest::Restore(Restore {
            paths: paths(items),
        }),
        StoredKind::Sync {
            trash,
            max_concurrency,
        } => {
            let (trashed, copied): (Vec<&StoredItem>, Vec<&StoredItem>) =
                items.iter().partition(|item| item.position < trash);
            let copied: Vec<StoredItem> = copied.into_iter().cloned().collect();
            JobRequest::Sync(FolderSync {
                trash: trashed.iter().map(|item| item.source.clone()).collect(),
                items: batch(&copied)?,
                max_concurrency,
            })
        }
        StoredKind::Rename => JobRequest::Rename(Rename {
            steps: items
                .iter()
                .map(|item| {
                    Some(RenameStep {
                        from: item.source.clone(),
                        to: item.target.clone()?,
                        item: item_options(item).item.unwrap_or_default(),
                    })
                })
                .collect::<Option<_>>()?,
        }),
        StoredKind::Archive { .. } | StoredKind::Extract { .. } => return None,
    })
}

/// The request a job the journal kept shows as, and whether it can resume:
/// rebuilt when it can, or else what's known of it, for its kind and items.
pub fn shown(job: &StoredJob) -> (JobRequest, bool) {
    if let Some(request) = job
        .request
        .as_deref()
        .and_then(|text| rebuilt(text, &job.items))
    {
        return (request, true);
    }
    let paths: Vec<String> = job.items.iter().map(|item| item.source.clone()).collect();
    let stored = job
        .request
        .as_deref()
        .and_then(|text| serde_json::from_str::<StoredRequest>(text).ok());
    let request = match stored.map(|stored| stored.kind) {
        Some(StoredKind::Archive { destination }) => JobRequest::Archive(Archive {
            paths,
            destination,
            options: None,
            overwrite: false,
        }),
        Some(StoredKind::Extract {
            destination_directory,
        }) => JobRequest::Extract(Extract {
            paths,
            destination_directory,
        }),
        _ => of_kind(&job.operation, paths),
    };
    (request, false)
}

/// A request of the kind `operation` names, on `paths` where it takes
/// them: what's known of a job whose request wasn't kept.
fn of_kind(operation: &str, paths: Vec<String>) -> JobRequest {
    let transfer = || Transfer {
        items: Vec::new(),
        max_concurrency: None,
    };
    match operation {
        "copy" => JobRequest::Copy(transfer()),
        "move" => JobRequest::Move(transfer()),
        "delete" => JobRequest::Delete(Delete {
            paths,
            disposal: Disposal::Trash,
        }),
        "restore" => JobRequest::Restore(Restore { paths }),
        "sync" => JobRequest::Sync(FolderSync {
            trash: Vec::new(),
            items: Vec::new(),
            max_concurrency: None,
        }),
        "archive" => JobRequest::Archive(Archive {
            paths,
            destination: String::new(),
            options: None,
            overwrite: false,
        }),
        "extract" => JobRequest::Extract(Extract {
            paths,
            destination_directory: String::new(),
        }),
        "rename" => JobRequest::Rename(Rename { steps: Vec::new() }),
        _ => JobRequest::Measure(Measure { paths }),
    }
}

/// How far a stored job got, as `((bytes, entries) done, (bytes, entries)
/// in all)`, from the progress the journal kept.
pub fn progress_of(progress: &Value) -> ((u64, u64), (u64, u64)) {
    let number = |name: &str| progress.get(name).and_then(Value::as_u64).unwrap_or(0);
    (
        (number("processedBytes"), number("processedEntries")),
        (number("totalBytes"), number("totalEntries")),
    )
}

fn item_options(item: &StoredItem) -> ItemOptions {
    item.options
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
