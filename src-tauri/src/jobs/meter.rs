//! A job's progress: the totals its counting phase found, and the counts
//! its workers report, each as it goes.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::model::Progress;

/// One job's progress, shared by its workers.
///
/// Workers report either deltas ([`Meter::add`]) or their own running
/// counts ([`Meter::feed`]), which the meter turns into deltas, so several
/// at once add up. The totals are the ones counted before the work began
/// ([`Meter::counted`]); a job that didn't count shows the totals its
/// workers report.
#[derive(Debug, Default)]
pub struct Meter {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    counted: Option<Counts>,
    done: Counts,
    slots: HashMap<usize, Slot>,
    current_path: Option<String>,
    current_bytes: u64,
    current_total_bytes: u64,
    reported: Option<Instant>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Counts {
    bytes: u64,
    entries: u64,
}

/// What one worker reported last.
#[derive(Debug, Default)]
struct Slot {
    done: Counts,
    totals: Counts,
}

impl Meter {
    /// Sets the totals the counting phase found.
    pub fn counted(&self, bytes: u64, entries: u64) {
        self.lock().counted = Some(Counts { bytes, entries });
    }

    /// Whether the totals were counted.
    pub fn is_counted(&self) -> bool {
        self.lock().counted.is_some()
    }

    /// Shows how far a job got before Phyle last closed: `processed` of
    /// `totals`, each in bytes and entries.
    pub fn restore(&self, processed: (u64, u64), totals: (u64, u64)) {
        let mut state = self.lock();
        state.counted = Some(Counts {
            bytes: totals.0,
            entries: totals.1,
        });
        state.done = Counts {
            bytes: processed.0,
            entries: processed.1,
        };
    }

    /// Starts again from nothing, for the next part of a job.
    pub fn reset(&self) {
        *self.lock() = State::default();
    }

    /// Adds `bytes` and `entries` done.
    pub fn add(&self, bytes: u64, entries: u64) {
        let mut state = self.lock();
        state.done.bytes = state.done.bytes.saturating_add(bytes);
        state.done.entries = state.done.entries.saturating_add(entries);
    }

    /// Takes back `bytes` counted for work that is starting again.
    pub fn take_back(&self, bytes: u64) {
        let mut state = self.lock();
        state.done.bytes = state.done.bytes.saturating_sub(bytes);
    }

    /// Whether the progress is due to be reported: the first time, then at
    /// most once every `every`. Saying yes starts the wait for the next.
    pub fn due(&self, every: Duration) -> bool {
        let mut state = self.lock();
        let due = state
            .reported
            .is_none_or(|reported| reported.elapsed() >= every);
        if due {
            state.reported = Some(Instant::now());
        }
        due
    }

    /// Names the item being worked on, with how far into it the work is.
    pub fn current(&self, path: Option<String>, bytes: u64, total_bytes: u64) {
        let mut state = self.lock();
        state.current_path = path;
        state.current_bytes = bytes;
        state.current_total_bytes = total_bytes;
    }

    /// Takes the running counts of worker `slot`: what grew since its last
    /// report is added, and its current item becomes the job's.
    pub fn feed(&self, slot: usize, progress: &Progress) {
        let mut state = self.lock();
        let entry = state.slots.entry(slot).or_default();
        let bytes = progress.processed_bytes.saturating_sub(entry.done.bytes);
        let entries = progress
            .processed_entries
            .saturating_sub(entry.done.entries);
        entry.done = Counts {
            bytes: progress.processed_bytes,
            entries: progress.processed_entries,
        };
        entry.totals = Counts {
            bytes: progress.total_bytes,
            entries: progress.total_entries,
        };

        state.done.bytes = state.done.bytes.saturating_add(bytes);
        state.done.entries = state.done.entries.saturating_add(entries);
        state.current_path.clone_from(&progress.current_path);
        state.current_bytes = progress.current_bytes;
        state.current_total_bytes = progress.current_total_bytes;
    }

    /// The job's progress now. Counts never pass their totals.
    pub fn snapshot(&self) -> Progress {
        let state = self.lock();
        let totals = state.counted.unwrap_or_else(|| {
            let reported = state
                .slots
                .values()
                .fold(Counts::default(), |sum, slot| Counts {
                    bytes: sum.bytes.saturating_add(slot.totals.bytes),
                    entries: sum.entries.saturating_add(slot.totals.entries),
                });
            Counts {
                bytes: reported.bytes.max(state.done.bytes),
                entries: reported.entries.max(state.done.entries),
            }
        });

        Progress {
            processed_bytes: state.done.bytes.min(totals.bytes),
            total_bytes: totals.bytes,
            processed_entries: state.done.entries.min(totals.entries),
            total_entries: totals.entries,
            current_path: state.current_path.clone(),
            current_bytes: state.current_bytes.min(state.current_total_bytes),
            current_total_bytes: state.current_total_bytes,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(processed: u64, total: u64, current: &str) -> Progress {
        Progress {
            processed_bytes: processed,
            total_bytes: total,
            processed_entries: processed / 10,
            total_entries: total / 10,
            current_path: Some(current.to_string()),
            current_bytes: processed,
            current_total_bytes: total,
        }
    }

    #[test]
    fn workers_running_counts_add_up_and_the_latest_names_the_current_item() {
        let meter = Meter::default();

        meter.feed(0, &progress(100, 200, "/a"));
        meter.feed(2, &progress(30, 50, "/c"));
        let summed = meter.snapshot();

        assert_eq!(summed.processed_bytes, 130);
        assert_eq!(summed.total_bytes, 250);
        assert_eq!(summed.processed_entries, 13);
        assert_eq!(summed.total_entries, 25);
        assert_eq!(summed.current_path.as_deref(), Some("/c"));
        assert_eq!(summed.current_bytes, 30);
        assert_eq!(summed.current_total_bytes, 50);

        meter.feed(0, &progress(150, 200, "/a"));
        let replaced = meter.snapshot();
        assert_eq!(replaced.processed_bytes, 180, "only the growth is added");
        assert_eq!(replaced.current_path.as_deref(), Some("/a"));
    }

    #[test]
    fn counted_totals_stay_put_however_the_workers_report() {
        let meter = Meter::default();
        meter.counted(1_000, 40);

        meter.feed(0, &progress(100, 200, "/a"));
        meter.feed(1, &progress(50, 60, "/b"));
        meter.add(25, 1);
        let snapshot = meter.snapshot();

        assert!(meter.is_counted());
        assert_eq!(snapshot.total_bytes, 1_000);
        assert_eq!(snapshot.total_entries, 40);
        assert_eq!(snapshot.processed_bytes, 175);
        assert_eq!(snapshot.processed_entries, 16);
    }

    #[test]
    fn counts_never_pass_their_totals() {
        let meter = Meter::default();
        meter.counted(100, 2);

        meter.add(150, 5);
        meter.current(Some("/grew".to_string()), 90, 60);
        let snapshot = meter.snapshot();

        assert_eq!(snapshot.processed_bytes, 100);
        assert_eq!(snapshot.processed_entries, 2);
        assert_eq!(snapshot.current_bytes, 60);
    }

    #[test]
    fn a_worker_that_starts_again_from_zero_adds_only_new_growth() {
        let meter = Meter::default();
        meter.counted(1_000, 10);

        meter.feed(0, &progress(100, 100, "/a"));
        meter.feed(0, &progress(0, 300, "/b"));
        meter.feed(0, &progress(40, 300, "/b"));

        assert_eq!(meter.snapshot().processed_bytes, 140);
    }

    #[test]
    fn bytes_taken_back_leave_the_count() {
        let meter = Meter::default();
        meter.counted(100, 1);
        meter.add(60, 0);

        meter.take_back(40);
        meter.take_back(500);

        assert_eq!(meter.snapshot().processed_bytes, 0);
    }

    #[test]
    fn progress_is_due_first_then_once_a_wait_has_passed() {
        let meter = Meter::default();

        assert!(meter.due(Duration::from_millis(40)));
        assert!(!meter.due(Duration::from_millis(40)));
        std::thread::sleep(Duration::from_millis(50));
        assert!(meter.due(Duration::from_millis(40)));
        assert!(meter.due(Duration::ZERO));
    }

    #[test]
    fn without_counted_totals_the_totals_cover_the_deltas_too() {
        let meter = Meter::default();

        meter.add(70, 3);

        let snapshot = meter.snapshot();
        assert_eq!(snapshot.total_bytes, 70);
        assert_eq!(snapshot.total_entries, 3);
        assert_eq!(snapshot.processed_bytes, 70);
    }
}
