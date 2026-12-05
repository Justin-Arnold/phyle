//! Reading archives. Each format has one reader that walks its entries in
//! stored order, and browsing, copying out, measuring and unpacking all walk
//! it; the rules for which entries each of them takes live on [`Item`].

mod sevenz;
mod tar;
mod zip;

use std::io::Read;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use super::entry::Info;
use super::error;
use super::PackFormat;
use crate::error::{Error, ErrorKind, Result};
use crate::model::EntryKind;

/// Whether a walk goes on to the next entry.
pub(super) type Flow = ControlFlow<()>;

/// What a walk is for, which settles the wording of some failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    /// Browsing an archive, or copying entries out of it.
    Entry,
    /// Measuring or unpacking the whole archive.
    Whole,
}

/// What a walk does with the entries a reader finds.
pub(super) trait Walk {
    /// Runs before each entry is taken from the archive.
    fn ahead(&mut self) -> Result<()> {
        Ok(())
    }

    /// Takes one entry, with its contents; a scan gives empty contents
    /// where the format lists entries without decoding them.
    fn entry(&mut self, item: &Item, contents: &mut dyn Read) -> Result<Flow>;
}

/// A walk that is only a closure over each entry.
pub(super) struct Visit<F>(F);

pub(super) fn visit<F>(each: F) -> Visit<F>
where
    F: FnMut(&Item, &mut dyn Read) -> Result<Flow>,
{
    Visit(each)
}

impl<F> Walk for Visit<F>
where
    F: FnMut(&Item, &mut dyn Read) -> Result<Flow>,
{
    fn entry(&mut self, item: &Item, contents: &mut dyn Read) -> Result<Flow> {
        (self.0)(item, contents)
    }
}

/// One format's way through an archive, used for a single walk.
pub(super) trait Reader {
    /// Walks the entries with their contents.
    fn read(&mut self, walk: &mut dyn Walk) -> Result<()>;

    /// Walks the entries for their headers alone.
    fn scan(&mut self, walk: &mut dyn Walk) -> Result<()> {
        self.read(walk)
    }
}

/// The reader for `file`, an archive of `format`.
pub(super) fn open(file: &Path, format: PackFormat, scope: Scope) -> Result<Box<dyn Reader + '_>> {
    Ok(match format {
        PackFormat::Zip => Box::new(zip::ZipReader::open(file, scope)?),
        PackFormat::SevenZ => Box::new(sevenz::SevenZReader { file, scope }),
        PackFormat::Tar | PackFormat::TarGz | PackFormat::TarZst => {
            Box::new(tar::TarReader::open(file, format)?)
        }
    })
}

/// One entry as its reader found it, before any rule is applied.
pub(super) struct Item {
    format: PackFormat,
    /// The name as stored, which errors about the entry quote.
    stored: String,
    /// A zip entry's name as the zip library vouches for it, which zips are
    /// unpacked by.
    enclosed: Option<PathBuf>,
    /// The name as a safe inner path; `None` when it is unsafe.
    safe: Option<String>,
    kind: EntryKind,
    size: u64,
    modified_at: Option<u64>,
    /// The permission bits an unpacked file gets.
    pub(super) mode: Option<u32>,
    /// Whether this is a 7z anti-item, which marks a deletion and holds
    /// nothing.
    anti: bool,
}

impl Item {
    /// The safe inner path, `None` for a nameless entry. An unsafe name is
    /// an error.
    pub(super) fn path(&self) -> Result<Option<&str>> {
        match self.safe.as_deref() {
            None => Err(error::unsafe_entry(self.format, &self.stored)),
            Some("") => Ok(None),
            Some(path) => Ok(Some(path)),
        }
    }

    /// The entry as a listing shows it; anti-items and nameless entries are
    /// left out.
    pub(super) fn listed(&self) -> Result<Option<Info>> {
        if self.anti {
            return Ok(None);
        }

        Ok(self.path()?.map(|path| self.info(path)))
    }

    /// The entry as it can be extracted: a file or folder. Links and other
    /// kinds are refused.
    pub(super) fn extractable(&self) -> Result<Option<Info>> {
        if self.anti {
            return Ok(None);
        }

        // A zip refuses a link by its stored name, before its path is read.
        if self.format == PackFormat::Zip && self.kind == EntryKind::Symlink {
            return Err(error::link_entry(&self.stored));
        }

        let Some(path) = self.path()? else {
            return Ok(None);
        };

        match self.kind {
            EntryKind::File | EntryKind::Directory => Ok(Some(self.info(path))),
            EntryKind::Symlink => Err(error::link_entry(path)),
            EntryKind::Other => Err(Error::new(
                ErrorKind::Unsupported,
                "This tar archive entry type is not supported for extraction.",
            )
            .at(path)),
        }
    }

    /// Where the entry lands inside the folder `archive` unpacks into, with
    /// its kind and size. A zip goes by the zip library's own checks.
    pub(super) fn unpacked(&self, archive: &Path) -> Result<Option<(PathBuf, EntryKind, u64)>> {
        if self.format != PackFormat::Zip {
            return Ok(self.extractable()?.map(|info| {
                let size = info.size.unwrap_or(0);
                (PathBuf::from(info.path), info.kind, size)
            }));
        }

        if self.kind == EntryKind::Symlink {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Zip entries that create symbolic links are not supported.",
            )
            .at(archive.to_string_lossy().into_owned()));
        }

        let relative = self
            .enclosed
            .clone()
            .ok_or_else(|| error::unsafe_entry(self.format, &self.stored))?;

        Ok(Some((relative, self.kind, self.size)))
    }

    fn info(&self, path: &str) -> Info {
        Info {
            path: path.to_string(),
            kind: self.kind,
            size: (self.kind == EntryKind::File).then_some(self.size),
            modified_at: self.modified_at,
            is_symlink: self.kind == EntryKind::Symlink,
        }
    }
}
