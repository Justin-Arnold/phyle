//! [`NameIndex`]: the candidates of recent name-only walks, kept for a few
//! seconds so a narrowing query can match them again without walking.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::walk::{Candidate, Reach};

/// How long a scan is trusted.
const LIFETIME: Duration = Duration::from_secs(8);
/// How many scans are kept at once.
const SLOTS: usize = 8;
/// A walk that meets more candidates than this is not kept.
const MAX_CANDIDATES: usize = 50_000;

/// The candidates one walk met, and when it finished.
#[derive(Debug, Clone)]
struct Scan {
    taken: Instant,
    candidates: Vec<Candidate>,
}

impl Scan {
    fn is_fresh(&self, now: Instant) -> bool {
        now.duration_since(self.taken) <= LIFETIME
    }
}

/// Recent scans by [`scan_key`]. Clones share the same scans.
#[derive(Clone, Default)]
pub struct NameIndex {
    scans: Arc<Mutex<HashMap<String, Scan>>>,
}

impl NameIndex {
    /// The candidates of a fresh scan stored under `key`.
    pub(crate) fn lookup(&self, key: &str) -> Option<Vec<Candidate>> {
        let mut scans = self.scans.lock().ok()?;
        drop_stale(&mut scans, Instant::now());
        scans.get(key).map(|scan| scan.candidates.clone())
    }

    /// Stores `candidates` under `key`, in its own slot when it has one.
    /// When every slot is taken by other keys, the oldest scan is dropped
    /// first.
    pub(crate) fn store(&self, key: String, candidates: Vec<Candidate>) {
        let Ok(mut scans) = self.scans.lock() else {
            return;
        };
        let now = Instant::now();
        drop_stale(&mut scans, now);

        if scans.len() >= SLOTS && !scans.contains_key(&key) {
            if let Some(oldest) = scans
                .iter()
                .min_by_key(|(_, scan)| scan.taken)
                .map(|(key, _)| key.clone())
            {
                scans.remove(&oldest);
            }
        }

        scans.insert(
            key,
            Scan {
                taken: now,
                candidates,
            },
        );
    }
}

fn drop_stale(scans: &mut HashMap<String, Scan>, now: Instant) {
    scans.retain(|_, scan| scan.is_fresh(now));
}

/// The key a scan is stored under: where it started and how far it reached.
/// Every walk collects files and folders alike.
pub(crate) fn scan_key(origin: &str, root: &str, reach: &Reach) -> String {
    format!(
        "{origin}\0{root}\0hidden={}\0ignore={}\0files=true\0dirs=true\0links={}\0depth={:?}",
        reach.hidden, reach.ignore_files, reach.follow_links, reach.max_depth
    )
}

/// The candidates of a walk in progress, kept for the index until there are
/// too many of them.
pub(crate) struct Capture<'a> {
    index: &'a NameIndex,
    key: String,
    candidates: Option<Vec<Candidate>>,
}

impl<'a> Capture<'a> {
    pub(crate) fn new(index: &'a NameIndex, key: String) -> Self {
        Self {
            index,
            key,
            candidates: Some(Vec::new()),
        }
    }

    /// Keeps a copy of `candidate`, or gives up on the walk once it is over
    /// the limit.
    pub(crate) fn keep(&mut self, candidate: &Candidate) {
        let Some(kept) = &mut self.candidates else {
            return;
        };

        if kept.len() < MAX_CANDIDATES {
            kept.push(candidate.clone());
        } else {
            self.candidates = None;
        }
    }

    /// Stores what was kept, unless the walk was too big.
    pub(crate) fn store(self) {
        if let Some(candidates) = self.candidates {
            self.index.store(self.key, candidates);
        }
    }
}

#[cfg(test)]
mod tests;
