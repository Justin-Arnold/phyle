//! Listing a folder as it arrives: batches handed on at a steady pace, a
//! limit on how long a folder may go quiet, and stopping a listing that's no
//! longer wanted.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::mem;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use futures::future::{AbortHandle, AbortRegistration, Abortable};
use futures::StreamExt;
use serde::Serialize;
use tokio::time::{timeout, timeout_at, Instant};

use super::{open, Listing, Role};
use crate::error::{Error, ErrorKind, Result};
use crate::model::Entry;
use crate::remote::Remotes;

/// How often a listing hands on what it has gathered, at most, unless a full
/// batch is ready sooner. A folder read in less time, and no bigger than one
/// batch, arrives in one go.
pub const FLUSH_EVERY: Duration = Duration::from_millis(100);

/// The most entries one batch holds. A batch this full goes out at once, so a
/// huge folder on a fast disk shows its first rows without waiting to read
/// 100 ms' worth, and no one message is costly to send and sort.
pub const MOST_PER_BATCH: usize = 10_000;

/// How long a folder may send nothing before its listing is given up.
pub const STALL: Duration = Duration::from_secs(30);

/// How many stops are kept for listings that haven't started.
const EARLY_STOPS: usize = 64;

/// What the UI receives of a listing: entries in no particular order, and
/// `done` on the last message.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ListingBatch {
    pub entries: Vec<Entry>,
    pub done: bool,
}

/// Reads the listing `opening` gives, handing `send` what has arrived once
/// [`FLUSH_EVERY`] has passed since the last batch (or the start), each
/// [`MOST_PER_BATCH`] entries as soon as they're here, and the rest at the
/// end. When nothing arrives for [`STALL`], counting the wait for the listing
/// to open, it ends with [`ErrorKind::TimedOut`]. An error ends it too, after
/// what came before the error has been sent.
pub async fn pace<'a>(
    opening: impl Future<Output = Result<Listing<'a>>>,
    uri: &str,
    mut send: impl FnMut(Vec<Entry>) -> Result<()>,
) -> Result<()> {
    let stalled = || {
        Error::new(
            ErrorKind::TimedOut,
            format!("The folder didn't answer for {} seconds.", STALL.as_secs()),
        )
        .at(uri)
    };
    let mut listing = timeout(STALL, opening).await.map_err(|_| stalled())??;

    let mut held: Vec<Entry> = Vec::new();
    let mut flush_at = Instant::now() + FLUSH_EVERY;
    let mut stall_at = Instant::now() + STALL;
    loop {
        let deadline = if held.is_empty() {
            stall_at
        } else {
            flush_at.min(stall_at)
        };
        match timeout_at(deadline, listing.next()).await {
            Ok(Some(Ok(batch))) => {
                let now = Instant::now();
                stall_at = now + STALL;
                held.extend(batch);
                while held.len() >= MOST_PER_BATCH {
                    let rest = held.split_off(MOST_PER_BATCH);
                    send(mem::replace(&mut held, rest))?;
                    flush_at = Instant::now() + FLUSH_EVERY;
                }
                if now >= flush_at && !held.is_empty() {
                    send(mem::take(&mut held))?;
                    flush_at = now + FLUSH_EVERY;
                }
            }
            Ok(Some(Err(error))) => {
                if !held.is_empty() {
                    send(held)?;
                }
                return Err(error);
            }
            Ok(None) => {
                if !held.is_empty() {
                    send(held)?;
                }
                return Ok(());
            }
            Err(_) if Instant::now() >= stall_at => return Err(stalled()),
            Err(_) => {
                send(mem::take(&mut held))?;
                flush_at = Instant::now() + FLUSH_EVERY;
            }
        }
    }
}

/// Lists `path` for the UI as the listing `id`, handing `send` each batch
/// and then an empty one marked done. Stopping `id` through [`Listings`]
/// ends it with [`ErrorKind::Cancelled`], whether it has started or not.
pub async fn serve(
    remotes: &Remotes,
    listings: &Listings,
    path: String,
    sudo: Option<String>,
    id: &str,
    mut send: impl FnMut(Vec<Entry>, bool) -> Result<()>,
) -> Result<()> {
    let Some((_running, registration)) = listings.start(id) else {
        return Err(stopped(&path));
    };
    let work = async {
        let at = open(remotes, &path, sudo, Role::Browse).await?;
        at.list_to(|batch| send(batch, false)).await?;
        send(Vec::new(), true)
    };

    match Abortable::new(work, registration).await {
        Ok(result) => result,
        Err(_) => Err(stopped(&path)),
    }
}

fn stopped(path: &str) -> Error {
    Error::new(ErrorKind::Cancelled, "The listing was stopped.").at(path)
}

/// The listings running for the UI, by the id it gave each, so the UI can
/// stop one it no longer wants.
#[derive(Debug, Default)]
pub struct Listings {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Each running listing's stop, with the number it started as.
    running: HashMap<String, (u64, AbortHandle)>,
    started: u64,
    /// Stops that came before their listing started, oldest first.
    early: VecDeque<String>,
}

/// A running listing; dropping it takes it off the list.
pub struct Running<'a> {
    listings: &'a Listings,
    id: String,
    number: u64,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut state = self.listings.state();
        // A newer listing under the same id stays.
        if state.running.get(&self.id).map(|(number, _)| *number) == Some(self.number) {
            state.running.remove(&self.id);
        }
    }
}

impl Listings {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts the listing `id`, or gives `None` when it was stopped before
    /// it began. Another listing with the same id is stopped.
    pub fn start(&self, id: &str) -> Option<(Running<'_>, AbortRegistration)> {
        let mut state = self.state();
        if let Some(index) = state.early.iter().position(|early| early == id) {
            state.early.remove(index);
            return None;
        }

        let (handle, registration) = AbortHandle::new_pair();
        state.started += 1;
        let number = state.started;
        if let Some((_, older)) = state.running.insert(id.to_string(), (number, handle)) {
            older.abort();
        }
        let running = Running {
            listings: self,
            id: id.to_string(),
            number,
        };
        Some((running, registration))
    }

    /// Stops the listing `id`. One that hasn't started yet won't, and one
    /// that has finished is left alone.
    pub fn stop(&self, id: &str) {
        let mut state = self.state();
        if let Some((_, handle)) = state.running.remove(id) {
            handle.abort();
            return;
        }
        if state.early.len() == EARLY_STOPS {
            state.early.pop_front();
        }
        state.early.push_back(id.to_string());
    }

    #[cfg(test)]
    fn is_running(&self, id: &str) -> bool {
        self.state().running.contains_key(id)
    }

    #[cfg(test)]
    fn early_stops(&self) -> usize {
        self.state().early.len()
    }
}

#[cfg(test)]
mod tests;
