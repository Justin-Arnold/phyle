//! A job's control: whether it should run, pause or stop, which the workers
//! of the job wait on at their checkpoints. Blocking workers wait on a
//! condvar, async ones on a watch channel, and anyone can watch whether a
//! worker has actually stopped for a pause.

use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;

use crate::error::{Error, ErrorKind, Result};

/// What the job has been asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Run,
    Pause,
    Cancel,
}

/// What a watcher sees: the signal, and whether a worker has stopped at a
/// checkpoint because of a pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub signal: Signal,
    pub parked: bool,
}

#[derive(Debug)]
struct State {
    signal: Signal,
    parked: usize,
}

/// One job's control, shared by its workers and the registry.
#[derive(Debug)]
pub struct Control {
    state: Mutex<State>,
    wake: Condvar,
    seen: watch::Sender<Seen>,
}

impl Default for Control {
    fn default() -> Self {
        Self::new(Signal::Run)
    }
}

impl Control {
    pub fn new(signal: Signal) -> Self {
        let (seen, _) = watch::channel(Seen {
            signal,
            parked: false,
        });

        Self {
            state: Mutex::new(State { signal, parked: 0 }),
            wake: Condvar::new(),
            seen,
        }
    }

    pub fn signal(&self) -> Signal {
        self.lock().signal
    }

    pub fn is_cancelled(&self) -> bool {
        self.signal() == Signal::Cancel
    }

    /// Whether a worker is stopped at a checkpoint because of a pause.
    pub fn is_parked(&self) -> bool {
        self.lock().parked > 0
    }

    /// Asks the workers to stop at their next checkpoint until resumed. A
    /// cancelled job stays cancelled.
    pub fn pause(&self) {
        self.set(|signal| match signal {
            Signal::Run => Signal::Pause,
            other => other,
        });
    }

    /// Lifts a pause. A cancel stays in effect.
    pub fn resume(&self) {
        self.set(|signal| match signal {
            Signal::Pause => Signal::Run,
            other => other,
        });
    }

    /// Asks the workers to stop at their next checkpoint, waking any that
    /// wait out a pause.
    pub fn cancel(&self) {
        self.set(|_| Signal::Cancel);
    }

    /// Watches the signal and whether a worker is parked.
    pub fn watch(&self) -> watch::Receiver<Seen> {
        self.seen.subscribe()
    }

    /// Fails with [`ErrorKind::Cancelled`] at `path` if the job was
    /// cancelled, without waiting out a pause: for work that must not wait,
    /// like a scan inside async code.
    pub fn check(&self, path: Option<&Path>) -> Result<()> {
        match self.signal() {
            Signal::Cancel => Err(cancelled(path)),
            Signal::Run | Signal::Pause => Ok(()),
        }
    }

    /// Blocks while the job is paused, then fails with
    /// [`ErrorKind::Cancelled`] at `path` if it was cancelled.
    pub fn checkpoint(&self, path: Option<&Path>) -> Result<()> {
        let mut state = self.lock();
        let mut parked = false;

        loop {
            match state.signal {
                Signal::Pause => {
                    if !parked {
                        parked = true;
                        state.parked += 1;
                        self.publish(&state);
                    }
                    state = self
                        .wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                signal => {
                    if parked {
                        state.parked -= 1;
                        self.publish(&state);
                    }
                    return match signal {
                        Signal::Cancel => Err(cancelled(path)),
                        _ => Ok(()),
                    };
                }
            }
        }
    }

    /// [`Control::checkpoint`] for async code: waits out a pause without
    /// blocking a runtime worker.
    pub async fn wait(&self, path: Option<&Path>) -> Result<()> {
        let mut seen = self.seen.subscribe();
        let mut parked: Option<Parked<'_>> = None;

        loop {
            let signal = seen.borrow_and_update().signal;
            match signal {
                Signal::Cancel => return Err(cancelled(path)),
                Signal::Run => return Ok(()),
                Signal::Pause => {
                    if parked.is_none() {
                        parked = Some(self.park());
                    }
                }
            }

            // The sender lives in `self`, so the channel can't close here.
            if seen.changed().await.is_err() {
                return Ok(());
            }
        }
    }

    /// Resolves once the job is cancelled: for racing a call that might not
    /// come back, so a cancel needn't wait for it.
    pub async fn cancelled(&self) {
        let mut seen = self.seen.subscribe();
        loop {
            if seen.borrow_and_update().signal == Signal::Cancel {
                return;
            }
            // The sender lives in `self`, so the channel can't close here.
            if seen.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    /// Counts an async worker as parked until the returned guard drops, so a
    /// dropped future doesn't leave the job looking stopped.
    fn park(&self) -> Parked<'_> {
        let mut state = self.lock();
        state.parked += 1;
        self.publish(&state);
        Parked { control: self }
    }

    fn set(&self, change: impl FnOnce(Signal) -> Signal) {
        let mut state = self.lock();
        let signal = change(state.signal);

        if signal != state.signal {
            state.signal = signal;
            self.publish(&state);
            self.wake.notify_all();
        }
    }

    fn publish(&self, state: &State) {
        self.seen.send_replace(Seen {
            signal: state.signal,
            parked: state.parked > 0,
        });
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Parked<'a> {
    control: &'a Control,
}

impl Drop for Parked<'_> {
    fn drop(&mut self) {
        let mut state = self.control.lock();
        state.parked -= 1;
        self.control.publish(&state);
    }
}

/// The error a cancelled job stops with.
pub fn cancelled(path: Option<&Path>) -> Error {
    Error::new(ErrorKind::Cancelled, "The file operation was cancelled.")
        .with_path(path.map(|path| path.to_string_lossy().into_owned()))
}
