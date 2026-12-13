//! Sizing up work before it starts, for its progress totals: the files and
//! folders `pack` will write, and the entries `unpack` will extract.

use std::fs::Metadata;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::create::{Sink, Walker};
use super::progress::Meter;
use super::read::{self, Flow, Item, Scope, Walk};
use super::unpack;
use crate::error::Result;
use crate::model::EntryKind;

/// A count of entries and of the bytes in their files.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Tally {
    pub bytes: u64,
    pub entries: u64,
}

impl Tally {
    fn add(&mut self, other: Tally) {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.entries = self.entries.saturating_add(other.entries);
    }

    fn count(&mut self, bytes: u64) {
        self.add(Tally { bytes, entries: 1 });
    }
}

/// Counts what `pack` will write, without writing or reporting anything.
impl Sink for Tally {
    fn add_dir(&mut self, _: &mut Meter<'_>, _: &Path, _: &Path, _: &Metadata) -> Result<()> {
        self.count(0);
        Ok(())
    }

    fn add_file(
        &mut self,
        _: &mut Meter<'_>,
        _: &Path,
        _: &Path,
        metadata: &Metadata,
    ) -> Result<()> {
        self.count(metadata.len());
        Ok(())
    }

    fn added(&mut self, _: &mut Meter<'_>, _: &Path) {}
}

/// Measures the sources `pack` is handed. The meter is only asked whether
/// to stop.
pub(super) fn sources(sources: &[PathBuf], keep_top: bool, meter: &mut Meter<'_>) -> Result<Tally> {
    let mut tally = Tally::default();
    Walker::new(&mut tally, meter).measure(sources, keep_top)?;
    Ok(tally)
}

/// Measures the archives `unpack` is handed, refusing any that isn't one or
/// holds an entry it cannot extract.
pub(super) fn archives(paths: &[PathBuf], meter: &mut Meter<'_>) -> Result<Tally> {
    let mut tally = Tally::default();

    for path in paths {
        meter.check(Some(path))?;
        let format = unpack::archive_format(path)?;
        let mut census = Census {
            archive: path,
            meter,
            tally: Tally::default(),
        };
        read::open(path, format, Scope::Whole)?.scan(&mut census)?;
        tally.add(census.tally);
    }

    Ok(tally)
}

/// Counts the entries of one archive as `unpack` will extract them.
struct Census<'w, 'a> {
    archive: &'w Path,
    meter: &'w mut Meter<'a>,
    tally: Tally,
}

impl Walk for Census<'_, '_> {
    fn ahead(&mut self) -> Result<()> {
        self.meter.check(Some(self.archive))
    }

    fn entry(&mut self, item: &Item, _: &mut dyn Read) -> Result<Flow> {
        if let Some((_, kind, size)) = item.unpacked(self.archive)? {
            self.tally
                .count(if kind == EntryKind::File { size } else { 0 });
        }

        Ok(Flow::Continue(()))
    }
}
