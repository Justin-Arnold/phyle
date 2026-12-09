//! What the UI is told while a search runs: job progress, and the best
//! results so far, at most every 100 ms unless forced.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::events;
use crate::jobs::JobCtx;
use crate::model::Progress;

use super::unified::Hit;

/// The shortest time between two unforced reports.
const INTERVAL: Duration = Duration::from_millis(100);
/// The operation named in job progress.
const OPERATION: &str = "unified-search";

/// How far a search has got.
#[derive(Debug, Default)]
pub(crate) struct Counts {
    pub scanned: u64,
    pub matched: u64,
    /// The path of the entry being looked at.
    pub current: Option<String>,
}

/// The payload of [`events::SEARCH_RESULTS`]: the best results so far.
#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchBatch {
    job_id: String,
    root: String,
    query: String,
    scanned_entries: u64,
    matched_entries: u64,
    done: bool,
    results: Vec<Hit>,
}

/// Says whether enough time has passed since it last let something through.
struct Throttle {
    last: Instant,
}

impl Throttle {
    /// A throttle that lets the first check through.
    fn new() -> Self {
        Self {
            last: Instant::now()
                .checked_sub(INTERVAL)
                .unwrap_or_else(Instant::now),
        }
    }

    fn ready(&mut self, force: bool) -> bool {
        if !force && self.last.elapsed() < INTERVAL {
            return false;
        }

        self.last = Instant::now();
        true
    }
}

/// Reports one search's progress and results to the UI.
pub(crate) struct Reporter<'a> {
    job: &'a JobCtx,
    root: &'a str,
    query: &'a str,
    throttle: Throttle,
}

impl<'a> Reporter<'a> {
    pub(crate) fn new(job: &'a JobCtx, root: &'a str, query: &'a str) -> Self {
        Self {
            job,
            root,
            query,
            throttle: Throttle::new(),
        }
    }

    /// Sends `counts` and the results `top` gives, when forced or when the
    /// last report is old enough. `top` is only called when there is an app
    /// to send them to.
    pub(crate) fn report(
        &mut self,
        counts: &Counts,
        force: bool,
        done: bool,
        top: impl FnOnce() -> Vec<Hit>,
    ) {
        if !self.throttle.ready(force) || self.job.app().is_none() {
            return;
        }

        self.job.progress(
            OPERATION,
            Progress {
                processed_entries: counts.scanned,
                current_path: counts.current.clone(),
                current_bytes: counts.matched,
                ..Progress::default()
            },
        );

        let (Some(app), Some(job_id)) = (self.job.app(), self.job.id()) else {
            return;
        };

        events::emit(
            app,
            SearchBatch {
                job_id: job_id.to_string(),
                root: self.root.to_string(),
                query: self.query.to_string(),
                scanned_entries: counts.scanned,
                matched_entries: counts.matched,
                done,
                results: top(),
            },
        );
    }
}
