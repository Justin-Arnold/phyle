//! Byte and entry counts for one sequential copy or move, and when they are
//! worth reporting.

use std::path::Path;

use super::plan::Size;
use crate::model::Progress;

/// Bytes a count must grow by before it is reported again.
pub(super) const STEP: u64 = 512 * 1024;

/// Running counts for a whole batch and for the item being copied, and the
/// counts last reported, so small steps aren't each sent.
#[derive(Debug, Clone, Default)]
pub(super) struct Tally {
    pub(super) processed_bytes: u64,
    pub(super) total_bytes: u64,
    pub(super) processed_entries: u64,
    pub(super) total_entries: u64,
    pub(super) current_bytes: u64,
    pub(super) current_total_bytes: u64,
    pub(super) sent_bytes: u64,
    pub(super) sent_current_bytes: u64,
    pub(super) sent_entries: u64,
}

impl Tally {
    pub(super) fn sized(size: Size) -> Self {
        Self {
            total_bytes: size.bytes,
            total_entries: size.entries,
            ..Self::default()
        }
    }

    /// Counts with no totals to stop at, for a worker whose counts join a
    /// batch's.
    pub(super) fn unbounded() -> Self {
        Self {
            total_bytes: u64::MAX,
            total_entries: u64::MAX,
            ..Self::default()
        }
    }

    /// A folder or a symlink finished; it has no bytes of its own.
    pub(super) fn entry_done(&mut self) {
        self.current_bytes = 0;
        self.current_total_bytes = 0;
        self.processed_entries = self.processed_entries.saturating_add(1);
    }

    pub(super) fn file_started(&mut self, len: u64) {
        self.current_bytes = 0;
        self.current_total_bytes = len;
    }

    pub(super) fn advance(&mut self, bytes: u64) {
        self.processed_bytes = self.processed_bytes.saturating_add(bytes);
        self.current_bytes = self.current_bytes.saturating_add(bytes);
    }

    pub(super) fn file_done(&mut self) {
        self.current_bytes = self.current_total_bytes;
        self.processed_entries = self.processed_entries.saturating_add(1);
    }

    /// An item moved by rename: everything it holds is done at once.
    pub(super) fn moved(&mut self, size: Size) {
        self.processed_bytes = self.processed_bytes.saturating_add(size.bytes);
        self.processed_entries = self.processed_entries.saturating_add(size.entries);
        self.current_bytes = size.bytes;
        self.current_total_bytes = size.bytes;
    }

    /// The batch ended: the totals are reached, whatever was skipped.
    pub(super) fn complete(&mut self) {
        self.processed_bytes = self.total_bytes;
        self.processed_entries = self.total_entries;
        self.current_bytes = 0;
        self.current_total_bytes = 0;
    }

    /// Reports the counts, never above their totals, when `force` is on, an
    /// entry finished, or a byte count grew by a [`STEP`] since the last
    /// report.
    pub(super) fn emit(
        &mut self,
        current: Option<&Path>,
        force: bool,
        report: &mut impl FnMut(Progress),
    ) {
        let grown = self.processed_bytes.saturating_sub(self.sent_bytes);
        let current_grown = self.current_bytes.saturating_sub(self.sent_current_bytes);
        let entries_changed = self.processed_entries != self.sent_entries;

        if !force && !entries_changed && grown < STEP && current_grown < STEP {
            return;
        }

        self.sent_bytes = self.processed_bytes;
        self.sent_current_bytes = self.current_bytes;
        self.sent_entries = self.processed_entries;

        report(Progress {
            processed_bytes: self.processed_bytes.min(self.total_bytes),
            total_bytes: self.total_bytes,
            processed_entries: self.processed_entries.min(self.total_entries),
            total_entries: self.total_entries,
            current_path: current.map(|path| path.to_string_lossy().into_owned()),
            current_bytes: self.current_bytes.min(self.current_total_bytes),
            current_total_bytes: self.current_total_bytes,
        });
    }
}
