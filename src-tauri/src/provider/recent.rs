//! What remotes said a moment ago: folder listings and item details, kept
//! for [`KEEP`] so quick repeats from the UI don't go back over the network.
//!
//! Each remote counts its changes. A read stores its answer only if the
//! count is where it was when the read began, so a slow listing can't put
//! back what a write made stale while it ran.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::object;
use crate::model::{Entry, EntryDetails};
use crate::remote::RemoteRef;

/// How long an answer is kept.
pub const KEEP: Duration = Duration::from_secs(2);

/// How many answers of each sort are kept at most; the oldest go first.
const MOST: usize = 512;

/// A remote's id and an item's clean path on it.
type Key = (String, String);

#[derive(Debug, Default)]
pub struct Recent {
    kept: Mutex<Kept>,
}

#[derive(Debug, Default)]
struct Kept {
    listings: HashMap<Key, Dated<Vec<Entry>>>,
    details: HashMap<Key, Dated<EntryDetails>>,
    changes: HashMap<String, u64>,
}

#[derive(Debug)]
struct Dated<T> {
    value: T,
    at: Instant,
}

impl Recent {
    /// The count of changes to `remote`, to hand back when storing an answer.
    pub fn changes(&self, remote: &str) -> u64 {
        self.kept().changes.get(remote).copied().unwrap_or(0)
    }

    pub fn listing(&self, item: &RemoteRef) -> Option<Vec<Entry>> {
        fresh(&self.kept().listings, &key(item))
    }

    pub fn details(&self, item: &RemoteRef) -> Option<EntryDetails> {
        fresh(&self.kept().details, &key(item))
    }

    /// Keeps the listing of `item`, unless `remote` changed since `changes`.
    pub fn keep_listing(&self, item: &RemoteRef, entries: Vec<Entry>, changes: u64) {
        let mut kept = self.kept();
        if kept.changes.get(&item.remote).copied().unwrap_or(0) == changes {
            store(&mut kept.listings, key(item), entries);
        }
    }

    /// Keeps the details of `item`, unless `remote` changed since `changes`.
    pub fn keep_details(&self, item: &RemoteRef, details: EntryDetails, changes: u64) {
        let mut kept = self.kept();
        if kept.changes.get(&item.remote).copied().unwrap_or(0) == changes {
            store(&mut kept.details, key(item), details);
        }
    }

    /// Forgets what was said about `item`, its folder and everything in it.
    pub fn forget(&self, item: &RemoteRef) {
        let (remote, inner) = key(item);
        let folder = object::parent(&inner);
        let stale = |(id, path): &Key| {
            id == &remote
                && (path == &inner
                    || folder.as_deref() == Some(path.as_str())
                    || object::is_inside(path, &inner))
        };

        let mut kept = self.kept();
        *kept.changes.entry(remote.clone()).or_default() += 1;
        kept.listings.retain(|key, _| !stale(key));
        kept.details.retain(|key, _| !stale(key));
    }

    /// Forgets everything said about the remote `id`.
    pub fn forget_remote(&self, id: &str) {
        let mut kept = self.kept();
        *kept.changes.entry(id.to_string()).or_default() += 1;
        kept.listings.retain(|(remote, _), _| remote != id);
        kept.details.retain(|(remote, _), _| remote != id);
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        // What's kept stays consistent even if a holder panicked.
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn key(item: &RemoteRef) -> Key {
    (item.remote.clone(), object::clean(&item.inner))
}

fn fresh<T: Clone>(map: &HashMap<Key, Dated<T>>, key: &Key) -> Option<T> {
    map.get(key)
        .filter(|dated| dated.at.elapsed() < KEEP)
        .map(|dated| dated.value.clone())
}

fn store<T>(map: &mut HashMap<Key, Dated<T>>, key: Key, value: T) {
    map.insert(
        key,
        Dated {
            value,
            at: Instant::now(),
        },
    );

    if map.len() > MOST {
        let mut ages: Vec<(Key, Instant)> = map
            .iter()
            .map(|(key, dated)| (key.clone(), dated.at))
            .collect();
        ages.sort_by_key(|(_, at)| *at);
        for (key, _) in ages.into_iter().take(map.len() - MOST) {
            map.remove(&key);
        }
    }
}
