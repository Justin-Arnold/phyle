//! Closing Phyle while jobs run: the window asks first, and quits only
//! once told to.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

/// Whether closing with jobs running was asked about, and the answer.
#[derive(Debug, Default)]
pub struct QuitGate {
    /// The question is showing.
    asked: AtomicBool,
    /// Quit was chosen, so the next close goes ahead.
    confirmed: AtomicBool,
}

impl QuitGate {
    /// What a close does with `running` jobs going: `Some(running)` when it
    /// asks first, `None` when the window closes. A second close while the
    /// question shows closes, so a page that stopped answering can't keep
    /// Phyle open.
    pub fn on_close(&self, running: usize) -> Option<usize> {
        if running == 0 || self.confirmed.load(Ordering::SeqCst) {
            return None;
        }
        if self.asked.swap(true, Ordering::SeqCst) {
            return None;
        }
        Some(running)
    }

    /// Quit was chosen: the next close goes ahead.
    pub fn confirm(&self) {
        self.confirmed.store(true, Ordering::SeqCst);
    }

    /// Keep running was chosen: the next close asks again.
    pub fn stay(&self) {
        self.asked.store(false, Ordering::SeqCst);
    }
}

/// The payload of [`crate::events::QUIT_ASKED`]: closing waits for an
/// answer, since this many jobs are going.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct QuitAsked {
    pub running: u32,
    pub commands: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_with_nothing_running_never_asks() {
        assert_eq!(QuitGate::default().on_close(0), None);
    }

    #[test]
    fn closing_with_jobs_running_asks_until_quit_is_chosen() {
        let gate = QuitGate::default();
        assert_eq!(gate.on_close(2), Some(2));
        gate.stay();
        assert_eq!(gate.on_close(1), Some(1));
        gate.confirm();
        assert_eq!(gate.on_close(1), None);
    }

    #[test]
    fn a_second_close_while_asking_closes() {
        let gate = QuitGate::default();
        assert_eq!(gate.on_close(3), Some(3));
        assert_eq!(gate.on_close(3), None);
    }
}
