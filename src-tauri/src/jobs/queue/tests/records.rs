//! What a job records as it runs, for Resume: how each item ended, the
//! inode of each stage before it goes in place, each batch-rename step
//! before it's taken, and the tags that go with moved items.

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use super::*;
use crate::db::ItemPhase;
use crate::jobs::{Ended, Positions};
use crate::transfer::BatchItem;

/// A runner that ends a copy's or a move's items as the real runners do,
/// through the job: an item whose source ends in `bad` fails, the rest are
/// done. A batch rename completes unless a step goes to `taken`.
struct Reporting;

impl Runner for Reporting {
    fn places<'a>(&'a self, _request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>> {
        Box::pin(async { Vec::new() })
    }

    fn run(
        &self,
        job: JobCtx,
        request: JobRequest,
        _sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>> {
        Box::pin(async move {
            match request {
                JobRequest::Copy(transfer) | JobRequest::Move(transfer) => {
                    let items = transfer
                        .items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| {
                            let (from, to) = (item.from.clone(), Some(item.to.clone()));
                            let report = if item.from.ends_with("bad") {
                                let error = Error::new(ErrorKind::Io, "It went wrong.");
                                ItemReport::error(index, from, to, error, false)
                            } else {
                                ItemReport::done(index, from, to)
                            };
                            job.ended(&report);
                            report
                        })
                        .collect();
                    Ok(Outcome::Batch {
                        report: BatchReport::new(items, false),
                    })
                }
                JobRequest::Rename(rename) => {
                    let mut renamed = Renamed::default();
                    if let Some(step) = rename.steps.iter().find(|step| step.to.ends_with("taken"))
                    {
                        renamed.failure = Some(RenameFailure {
                            item: step.item.clone(),
                            reason: Error::new(ErrorKind::Exists, "It's taken."),
                        });
                    }
                    Ok(Outcome::Renamed { renamed })
                }
                _ => panic!("a copy, a move or a rename"),
            }
        })
    }
}

fn reporting() -> (Queue, Arc<Noted>) {
    let sent = Arc::new(Sent::default());
    let noted = Noted::watching(&sent);
    let queue = Queue::new(Arc::new(Reporting), sent, noted.clone(), Jobs::default());
    (queue, noted)
}

fn transfer(items: &[(&str, &str)]) -> Transfer {
    Transfer {
        items: items
            .iter()
            .map(|(from, to)| BatchItem {
                from: (*from).to_string(),
                to: (*to).to_string(),
                overwrite: false,
                symlink_mode: Default::default(),
            })
            .collect(),
        max_concurrency: None,
    }
}

fn started(request: JobRequest) -> JobStart {
    JobStart {
        request,
        label: String::new(),
        detail: String::new(),
        immediate: true,
    }
}

/// The item phases noted for `id`, in order.
fn phases(noted: &Noted, id: &str) -> Vec<(u32, ItemPhase, Option<String>)> {
    noted
        .of(id)
        .into_iter()
        .flat_map(|note| match note {
            Note::Items { phases, .. } => phases,
            _ => Vec::new(),
        })
        .collect()
}

/// Every tag move noted, in order.
fn tag_moves(noted: &Noted) -> Vec<Vec<(String, String)>> {
    noted
        .notes
        .lock()
        .unwrap()
        .iter()
        .filter_map(|note| match note {
            Note::MoveTags { moves } => Some(moves.clone()),
            _ => None,
        })
        .collect()
}

fn pair(from: &str, to: &str) -> (String, String) {
    (from.to_string(), to.to_string())
}

#[test]
fn each_items_end_is_noted_at_its_position() {
    let (queue, noted) = reporting();

    let ended = block_on(queue.run(
        started(JobRequest::Copy(transfer(&[
            ("/a/one", "/b/one"),
            ("/a/bad", "/b/bad"),
            ("/a/two", "/b/two"),
        ]))),
        None,
    ))
    .expect("ran");

    assert_eq!(
        phases(&noted, &ended.id),
        vec![
            (0, ItemPhase::Done, None),
            (1, ItemPhase::Failed, Some("It went wrong.".to_string())),
            (2, ItemPhase::Done, None),
        ]
    );
    assert!(
        tag_moves(&noted).is_empty(),
        "a copy leaves tags where they are"
    );
}

#[test]
fn a_moved_items_tag_goes_with_it_but_a_failed_ones_stays() {
    let (queue, noted) = reporting();

    block_on(queue.run(
        started(JobRequest::Move(transfer(&[
            ("/a/one", "/b/one"),
            ("/a/bad", "/b/bad"),
        ]))),
        None,
    ))
    .expect("ran");

    assert_eq!(tag_moves(&noted), vec![vec![pair("/a/one", "/b/one")]]);
}

#[test]
fn a_job_the_journal_refused_still_moves_tags_but_records_nothing() {
    let (queue, noted) = reporting();
    noted.refusing.store(true, Ordering::SeqCst);

    let ended = block_on(queue.run(
        started(JobRequest::Move(transfer(&[("/a/one", "/b/one")]))),
        None,
    ))
    .expect("ran");

    assert!(phases(&noted, &ended.id).is_empty());
    assert_eq!(tag_moves(&noted), vec![vec![pair("/a/one", "/b/one")]]);
}

fn renaming(steps: &[(&str, &str, &str)]) -> JobRequest {
    JobRequest::Rename(Rename {
        steps: steps
            .iter()
            .map(|(item, from, to)| RenameStep {
                from: (*from).to_string(),
                to: (*to).to_string(),
                item: (*item).to_string(),
            })
            .collect(),
    })
}

#[test]
fn a_rename_moves_each_item_from_its_first_name_to_its_last() {
    let JobRequest::Rename(swap) = renaming(&[
        ("/f/a", "/f/a", "/f/t0"),
        ("/f/b", "/f/b", "/f/t1"),
        ("/f/c", "/f/c", "/f/t2"),
        ("/f/a", "/f/t0", "/f/b"),
        ("/f/b", "/f/t1", "/f/a"),
        ("/f/c", "/f/t2", "/f/c"),
    ]) else {
        unreachable!()
    };

    assert_eq!(
        swap.moves(),
        vec![pair("/f/a", "/f/b"), pair("/f/b", "/f/a")],
        "an item back under its own name doesn't move"
    );
}

#[test]
fn a_completed_rename_moves_its_tags_together_and_a_failed_one_none() {
    let (queue, noted) = reporting();

    block_on(queue.run(
        started(renaming(&[
            ("/f/a", "/f/a", "/f/t0"),
            ("/f/b", "/f/b", "/f/a"),
            ("/f/a", "/f/t0", "/f/b"),
        ])),
        None,
    ))
    .expect("ran");
    assert_eq!(
        tag_moves(&noted),
        vec![vec![pair("/f/a", "/f/b"), pair("/f/b", "/f/a")]],
        "one note, so the swap happens all at once"
    );

    noted.notes.lock().unwrap().clear();
    let ended =
        block_on(queue.run(started(renaming(&[("/f/a", "/f/a", "/f/taken")])), None)).expect("ran");
    assert_eq!(ended.status, JobStatus::Failed);
    assert!(tag_moves(&noted).is_empty());
}

/// A sink that keeps what a job tells it, and checks each stage is
/// recorded before it goes in place.
#[derive(Default)]
struct Heard {
    ended: Mutex<Vec<(u32, ItemPhase)>>,
    /// Each placing record: the position, the stage's inode, the snapshot.
    placing: Mutex<Vec<(u32, u64, String)>>,
    cursors: Mutex<Vec<String>>,
    /// The destination of each position, which must still be free when
    /// its stage is recorded.
    destinations: Vec<PathBuf>,
}

impl Sink for Heard {
    fn progressed(&self, _id: &str) {}

    fn phase(&self, _id: &str, _phase: Phase) {}

    fn item(&self, _id: &str, ended: Ended<'_>) {
        self.ended
            .lock()
            .unwrap()
            .push((ended.position, ended.phase));
    }

    fn placing(&self, _id: &str, position: u32, stage_ino: u64, snapshot: String) -> bool {
        assert!(
            !self.destinations[position as usize].exists(),
            "recorded before it goes in place"
        );
        self.placing
            .lock()
            .unwrap()
            .push((position, stage_ino, snapshot));
        true
    }

    fn cursor(&self, _id: &str, cursor: String) -> bool {
        self.cursors.lock().unwrap().push(cursor);
        true
    }
}

/// A job run by the queue, as `id`, telling `heard`, with the positions of
/// `request`'s items.
fn heard_job(id: &str, heard: &Arc<Heard>, request: &JobRequest) -> JobCtx {
    JobCtx::queued(
        id.to_string(),
        Arc::new(Control::default()),
        Arc::new(Meter::default()),
        heard.clone(),
    )
    .with_positions(Arc::new(super::super::journal::positions(request)))
}

#[test]
fn each_copied_stage_is_recorded_by_inode_before_it_goes_in_place() {
    let root = Scratch::new("records-copy");
    let (from, to) = (root.join("from"), root.join("to"));
    std::fs::create_dir_all(from.join("folder")).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    std::fs::write(from.join("file.txt"), b"file").unwrap();
    std::fs::write(from.join("folder/inner.txt"), b"inner").unwrap();
    let names = ["file.txt", "folder"];
    let request = JobRequest::Copy(Transfer {
        items: names
            .iter()
            .map(|name| BatchItem {
                from: Scratch::text(&from.join(name)),
                to: Scratch::text(&to.join(name)),
                overwrite: false,
                symlink_mode: Default::default(),
            })
            .collect(),
        max_concurrency: Some(1),
    });
    let heard = Arc::new(Heard {
        destinations: names.iter().map(|name| to.join(name)).collect(),
        ..Heard::default()
    });
    let job = heard_job("copy-1", &heard, &request);

    block_on(execute(&job, &Remotes::default(), request, None)).expect("copied");

    let placing = heard.placing.lock().unwrap().clone();
    assert_eq!(placing.len(), 2);
    for (position, inode, snapshot) in placing {
        let name = names[position as usize];
        let placed = std::fs::symlink_metadata(to.join(name)).unwrap();
        assert_eq!(inode, placed.ino(), "the stage became the destination");
        let source = std::fs::symlink_metadata(from.join(name)).unwrap();
        assert!(
            snapshot.contains(&format!("\"inode\":{}", source.ino())),
            "the source is kept as it was: {snapshot}"
        );
        assert!(!snapshot.contains("device"));
    }
    let mut ended = heard.ended.lock().unwrap().clone();
    ended.sort_by_key(|(position, _)| *position);
    assert_eq!(ended, vec![(0, ItemPhase::Done), (1, ItemPhase::Done)]);
}

/// The cursors of steps `(step, back)`, as the journal keeps them.
fn cursors(steps: &[(usize, bool)]) -> Vec<String> {
    steps
        .iter()
        .map(|(step, back)| super::super::run::cursor(*step, *back))
        .collect()
}

#[test]
fn each_rename_step_and_each_undo_is_recorded_before_it_is_taken() {
    let root = Scratch::new("records-rename");
    std::fs::write(root.join("a"), "a").unwrap();
    std::fs::write(root.join("b"), "b").unwrap();
    std::fs::write(root.join("taken"), "taken").unwrap();
    let folder = root.join("");

    let done = JobRequest::Rename(steps(&folder, &[("a", "t0"), ("b", "a"), ("t0", "b")]));
    let heard = Arc::new(Heard::default());
    block_on(execute(
        &heard_job("rename-1", &heard, &done),
        &Remotes::default(),
        done,
        None,
    ))
    .expect("renamed");
    assert_eq!(
        *heard.cursors.lock().unwrap(),
        cursors(&[(0, false), (1, false), (2, false)])
    );

    let failed = JobRequest::Rename(steps(&folder, &[("a", "t0"), ("b", "t1"), ("t0", "taken")]));
    let heard = Arc::new(Heard::default());
    block_on(execute(
        &heard_job("rename-2", &heard, &failed),
        &Remotes::default(),
        failed,
        None,
    ))
    .expect("ran");
    assert_eq!(
        *heard.cursors.lock().unwrap(),
        cursors(&[(0, false), (1, false), (2, false), (1, true), (0, true)]),
        "the undo goes back newest first"
    );
}

#[test]
fn positions_come_from_the_request_not_the_order_items_end_in() {
    let positions = Positions::new([
        (0, "/a".to_string(), Some("/b".to_string())),
        (1, "/c".to_string(), Some("/d".to_string())),
    ]);
    assert_eq!(positions.of("/c", Some("/d")), Some(1));
    assert_eq!(positions.of("/c", None), None);
}
