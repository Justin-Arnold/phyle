//! Progress and cancelling while archives are created and unpacked: the
//! running counts, their throttled reports, and two ways of counting bytes
//! as they stream through.

use std::io::{self, Read, Write};
use std::path::Path;

use super::error::{self, CANCEL_SIGNAL};
use super::measure::Tally;
use crate::error::{Error, Result};
use crate::model::Progress;

/// How far the byte counts move before a report that isn't forced goes out.
const REPORT_STEP: u64 = 512 * 1024;

#[derive(Debug, Clone, Default)]
struct Counts {
    bytes: u64,
    total_bytes: u64,
    entries: u64,
    total_entries: u64,
    /// Bytes through the file being streamed, out of `file_total`.
    file_bytes: u64,
    file_total: u64,
    reported_bytes: u64,
    reported_file_bytes: u64,
    reported_entries: u64,
}

/// Counts work done against measured totals, reports it, and asks the job
/// whether to stop.
pub(super) struct Meter<'a> {
    counts: Counts,
    report: &'a mut dyn FnMut(Progress),
    stop: &'a mut dyn FnMut() -> bool,
}

impl<'a> Meter<'a> {
    pub(super) fn new(
        report: &'a mut dyn FnMut(Progress),
        stop: &'a mut dyn FnMut() -> bool,
    ) -> Self {
        Self {
            counts: Counts::default(),
            report,
            stop,
        }
    }

    /// Fails with a cancelled error naming `path` once the job is told to
    /// stop.
    pub(super) fn check(&mut self, path: Option<&Path>) -> Result<()> {
        if (self.stop)() {
            return Err(error::cancelled(path));
        }

        Ok(())
    }

    /// Reports the counts, working on `path`. Unless `force`d, a report goes
    /// out only once an entry finished or a byte count moved a whole step.
    pub(super) fn report(&mut self, path: Option<&Path>, force: bool) {
        let counts = &mut self.counts;
        let moved = counts.entries != counts.reported_entries
            || counts.bytes.saturating_sub(counts.reported_bytes) >= REPORT_STEP
            || counts.file_bytes.saturating_sub(counts.reported_file_bytes) >= REPORT_STEP;

        if !force && !moved {
            return;
        }

        counts.reported_bytes = counts.bytes;
        counts.reported_file_bytes = counts.file_bytes;
        counts.reported_entries = counts.entries;

        (self.report)(Progress {
            processed_bytes: counts.bytes.min(counts.total_bytes),
            total_bytes: counts.total_bytes,
            processed_entries: counts.entries.min(counts.total_entries),
            total_entries: counts.total_entries,
            current_path: path.map(|path| path.to_string_lossy().into_owned()),
            current_bytes: counts.file_bytes.min(counts.file_total),
            current_total_bytes: counts.file_total,
        });
    }

    pub(super) fn set_totals(&mut self, tally: Tally) {
        self.counts.total_bytes = tally.bytes;
        self.counts.total_entries = tally.entries;
    }

    /// Counts one more entry done, at `path`, and reports it.
    pub(super) fn entry_done(&mut self, path: &Path) {
        self.counts.entries += 1;
        self.report(Some(path), true);
    }

    /// Counts everything as done and reports it.
    pub(super) fn complete(&mut self) {
        self.counts.bytes = self.counts.total_bytes;
        self.counts.entries = self.counts.total_entries;
        self.report(None, true);
    }

    /// Copies `reader` into `writer`. Each read is preceded by a cancel check;
    /// the file's start and end are always reported.
    pub(super) fn pump(
        &mut self,
        reader: &mut dyn Read,
        writer: &mut dyn Write,
        path: &Path,
        size: u64,
    ) -> Result<()> {
        let mut buffer = [0_u8; 64 * 1024];
        self.start_file(path, size);

        loop {
            self.check(Some(path))?;
            let read = reader
                .read(&mut buffer)
                .map_err(|error| Error::io("Unable to read archive data", path, error))?;

            if read == 0 {
                break;
            }

            writer
                .write_all(&buffer[..read])
                .map_err(|error| Error::io("Unable to write archive data", path, error))?;
            self.advance(path, read);
        }

        self.end_file(path);
        Ok(())
    }

    /// Wraps `inner`, a file of `size` bytes at `path`, so that reading it
    /// counts its bytes. Once the job is told to stop, a read fails with the
    /// cancel signal instead.
    pub(super) fn tap<'m, R: Read>(
        &'m mut self,
        inner: R,
        path: &'m Path,
        size: u64,
    ) -> Tap<'m, 'a, R> {
        Tap {
            meter: self,
            inner,
            path,
            size,
        }
    }

    fn start_file(&mut self, path: &Path, size: u64) {
        self.counts.file_bytes = 0;
        self.counts.file_total = size;
        self.report(Some(path), true);
    }

    fn advance(&mut self, path: &Path, read: usize) {
        let read = read as u64;
        self.counts.bytes = self.counts.bytes.saturating_add(read);
        self.counts.file_bytes = self.counts.file_bytes.saturating_add(read);
        self.report(Some(path), false);
    }

    fn end_file(&mut self, path: &Path) {
        self.counts.file_bytes = self.counts.file_total;
        self.report(Some(path), true);
        self.counts.file_bytes = 0;
        self.counts.file_total = 0;
        self.report(Some(path), true);
    }
}

/// A reader that counts the bytes read through it; see [`Meter::tap`]. The
/// file's start is reported on the first read, unless the file is empty.
pub(super) struct Tap<'m, 'a, R> {
    meter: &'m mut Meter<'a>,
    inner: R,
    path: &'m Path,
    size: u64,
}

impl<R: Read> Read for Tap<'_, '_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if (self.meter.stop)() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, CANCEL_SIGNAL));
        }

        if self.meter.counts.file_total != self.size {
            self.meter.start_file(self.path, self.size);
        }

        let read = self.inner.read(buffer)?;

        if read == 0 {
            self.meter.end_file(self.path);
        } else {
            self.meter.advance(self.path, read);
        }

        Ok(read)
    }
}
