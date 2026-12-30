//! Keep cleanup's original checks on restart. Each item still goes through
//! the usual transfer engine and its journal, including staged moves.
use std::path::Path;
use std::sync::Arc;

use super::{Kept, Outcome};
use crate::copier::Symlinks;
use crate::db::ItemPhase;
use crate::disk::cleanup::{Cleanup, CleanupAction, LinkedFile};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::{self, JobCtx};
use crate::model::{BatchReport, ItemReport};
use crate::remote::Remotes;
use crate::transfer::{self, BatchItem, Disposal};

pub(super) async fn run(
    job: &JobCtx,
    remotes: &Remotes,
    batch: Cleanup,
    kept: Option<&Kept>,
) -> Result<Outcome> {
    batch.validate()?;
    let batch = Arc::new(batch);
    let mut items = Vec::with_capacity(batch.items.len());
    let mut cancelled = false;
    let mut refreshed = std::collections::HashMap::<String, String>::new();
    for (index, item) in batch.items.iter().enumerate() {
        let from = item.path.clone();
        let to = batch.target(item);
        let phase = kept.and_then(|k| k.items.get(index)).map(|i| i.phase);
        if phase == Some(ItemPhase::Done) {
            items.push(ItemReport::done(index, from, to));
            continue;
        }
        if cancelled || job.wait(Some(Path::new(&from))).await.is_err() {
            cancelled = true;
            items.push(ItemReport::unstarted(index, from, to));
            continue;
        }
        let original_stamp = item.stamp.clone();
        let mut checked = item.clone();
        if let Some(current) = refreshed.get(&original_stamp) {
            checked.stamp.clone_from(current);
        }
        let check = Arc::clone(&batch);
        let ready = if kept.is_some() && phase != Some(ItemPhase::Pending) {
            Err(Error::new(
                ErrorKind::InvalidInput,
                "The previous attempt may have changed this item. Review both locations.",
            )
            .at(&from))
        } else {
            let candidate = checked.clone();
            jobs::blocking(move || {
                check.check(&candidate)?;
                Ok(if check.action == CleanupAction::Permanent {
                    LinkedFile::capture(&candidate)
                } else {
                    None
                })
            })
            .await
        };
        let linked = match ready {
            Ok(linked) => linked,
            Err(error) => {
                let report = ItemReport::error(index, from, to, error, false);
                job.ended(&report);
                items.push(report);
                continue;
            }
        };

        let review = batch.clone();
        let job = &job.reviewed(Arc::new(move |placed| review.recheck(&checked, placed)));
        job.meter().reset();
        let result = match batch.action {
            CleanupAction::Move => {
                let moving = BatchItem {
                    from: from.clone(),
                    to: to.clone().expect("validated destination"),
                    overwrite: false,
                    symlink_mode: Symlinks::Preserve,
                };
                transfer::relocate(job, remotes, vec![moving], None, Some(1)).await
            }
            action => {
                let disposal = if action == CleanupAction::Trash {
                    Disposal::Trash
                } else {
                    Disposal::Permanent
                };
                transfer::delete(job, remotes, vec![from.clone()], disposal, None).await
            }
        };
        let report = match result {
            Ok(report) => report,
            Err(mut error) => match error.batch.take() {
                Some(report) => report,
                None => {
                    cancelled = error.kind == ErrorKind::Cancelled;
                    let item = ItemReport::error(index, from, to, error, true);
                    job.ended(&item);
                    items.push(item);
                    continue;
                }
            },
        };
        if report
            .items
            .iter()
            .any(|r| r.status == crate::model::ItemStatus::Completed)
        {
            if let Some(stamp) = linked.and_then(LinkedFile::after_unlink) {
                refreshed.insert(original_stamp, stamp);
            }
        }
        cancelled = report.cancelled;
        for mut entry in report.items {
            entry.index = index;
            items.push(entry);
        }
    }
    transfer::settle(BatchReport::new(items, cancelled)).map(|report| Outcome::Batch { report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::db::StoredItem;
    use crate::disk::{
        cleanup::{destination, CheckedPath},
        inspect,
    };
    use std::fs;

    fn checked(path: &Path) -> CheckedPath {
        let row = inspect(path).unwrap();
        CheckedPath {
            path: row.path,
            stamp: row.stamp,
            keep: None,
        }
    }

    #[tokio::test]
    async fn ambiguous_display_names_cannot_delete_a_sibling() {
        use std::os::unix::ffi::OsStrExt;
        let d = Scratch::new("ambiguous");
        let odd = d.join(std::ffi::OsStr::from_bytes(b"file\xff.txt"));
        let valid = d.join("file�.txt");
        fs::write(&odd, "first").unwrap();
        fs::write(&valid, "other").unwrap();
        let batch = Cleanup {
            action: CleanupAction::Permanent,
            destination: None,
            items: vec![checked(&valid)],
        };
        let job = JobCtx::detached(jobs::Jobs::default(), None);
        assert!(run(&job, &Remotes::default(), batch, None).await.is_err());
        assert_eq!(fs::read_to_string(odd).unwrap(), "first");
        assert_eq!(fs::read_to_string(valid).unwrap(), "other");
    }

    #[tokio::test]
    async fn reviewed_hard_links_can_be_unlinked_in_one_batch() {
        let d = Scratch::new("linked");
        let a = d.join("a");
        fs::write(&a, "ok").unwrap();
        for name in ["b", "c", "kept"] {
            fs::hard_link(&a, d.join(name)).unwrap();
        }
        let batch = Cleanup {
            action: CleanupAction::Permanent,
            destination: None,
            items: ["a", "b", "c"]
                .iter()
                .map(|p| checked(&d.join(p)))
                .collect(),
        };
        let job = JobCtx::detached(jobs::Jobs::default(), None);
        run(&job, &Remotes::default(), batch, None).await.unwrap();
        assert_eq!(fs::read_to_string(d.join("kept")).unwrap(), "ok");
        assert_eq!(fs::read_dir(&*d).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn replacement_survives_while_independent_work_completes() {
        let d = Scratch::new("cleanup");
        let a = d.join("a");
        let b = d.join("b");
        fs::write(&a, "old").unwrap();
        fs::write(&b, "ok").unwrap();
        let batch = Cleanup {
            action: CleanupAction::Permanent,
            destination: None,
            items: vec![checked(&a), checked(&b)],
        };
        fs::rename(&a, d.join("moved")).unwrap();
        fs::write(&a, "new").unwrap();
        let job = JobCtx::detached(jobs::Jobs::default(), None);
        let err = run(&job, &Remotes::default(), batch, None)
            .await
            .unwrap_err();
        let report = err.batch.unwrap();
        assert_eq!(report.failed_count(), 1);
        assert_eq!(report.items[1].index, 1);
        assert_eq!(fs::read_to_string(a).unwrap(), "new");
        assert!(!b.exists());
    }

    #[tokio::test]
    async fn resume_only_runs_pending_moves() {
        let d = Scratch::new("resume-cleanup");
        fs::create_dir(d.join("out")).unwrap();
        let paths = ["done", "placing", "pending"].map(|name| d.join(name));
        for p in &paths {
            fs::write(p, "data").unwrap();
        }
        let batch = Cleanup {
            action: CleanupAction::Move,
            destination: Some(destination(&d.join("out")).unwrap()),
            items: paths.iter().map(|p| checked(p)).collect(),
        };
        let phases = [ItemPhase::Done, ItemPhase::Placing, ItemPhase::Pending];
        let kept = Kept {
            cursor: None,
            items: batch
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| StoredItem {
                    position: i as u32,
                    source: item.path.clone(),
                    target: batch.target(item),
                    options: None,
                    phase: phases[i],
                    stage_ino: None,
                    snapshot: None,
                    error: None,
                })
                .collect(),
        };
        let job = JobCtx::detached(jobs::Jobs::default(), None);
        use crate::jobs::queue::{rebuilt, row_of, JobRequest, JobStart};
        let start = JobStart {
            request: JobRequest::Cleanup(batch),
            label: "Move".into(),
            detail: String::new(),
            immediate: false,
        };
        let recorded = row_of("cleanup-disk-1", &start, false, 1).unwrap();
        let mut kept = kept;
        for (item, row) in kept.items.iter_mut().zip(&recorded.items) {
            item.options.clone_from(&row.options);
        }
        let request = recorded.request.unwrap();
        let Some(JobRequest::Cleanup(restored)) = rebuilt(&request, &kept.items) else {
            panic!("missing review")
        };
        if crate::identity::DISK {
            use crate::disk::cleanup::protect;
            protect(vec![d.display().to_string()]).unwrap();
            assert!(restored.check(&restored.items[2]).is_err());
            assert!(
                run(&job, &Remotes::default(), restored.clone(), Some(&kept))
                    .await
                    .is_err()
            );
            let mut deletion = restored.clone();
            deletion.action = CleanupAction::Permanent;
            deletion.destination = None;
            assert!(run(&job, &Remotes::default(), deletion, Some(&kept))
                .await
                .is_err());
            assert!(paths[2].exists());
            protect(vec![]).unwrap();
        }
        let result = run(&job, &Remotes::default(), restored, Some(&kept)).await;
        kept.items[2].options = None;
        assert!(rebuilt(&request, &kept.items).is_none());
        assert_eq!(result.unwrap_err().batch.unwrap().failed_count(), 1);
        assert!(paths[0].exists() && paths[1].exists());
        assert!(!paths[2].exists() && d.join("out/pending").exists());
    }
}
