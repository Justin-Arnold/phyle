//! The one walk over the files and folders handed to `pack`. It feeds each
//! to a sink, which writes it into an archive or only counts it.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use crate::archive::progress::Meter;
use crate::error::{Error, ErrorKind, Result};

/// Where the walk puts what it finds.
pub(crate) trait Sink {
    /// Takes a folder, before anything inside it.
    fn add_dir(
        &mut self,
        meter: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        metadata: &Metadata,
    ) -> Result<()>;

    /// Takes a regular file.
    fn add_file(
        &mut self,
        meter: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        metadata: &Metadata,
    ) -> Result<()>;

    /// Notes one more entry taken, at `source`; a writer reports it.
    fn added(&mut self, meter: &mut Meter<'_>, source: &Path) {
        meter.entry_done(source);
    }
}

/// Walks sources into a sink, following links to folders but refusing to go
/// round a cycle of them. Sources that don't exist, broken links among
/// them, are skipped.
pub(crate) struct Walker<'w, 'a, S: Sink + ?Sized> {
    sink: &'w mut S,
    meter: &'w mut Meter<'a>,
    entered: HashSet<PathBuf>,
}

impl<'w, 'a, S: Sink + ?Sized> Walker<'w, 'a, S> {
    pub(crate) fn new(sink: &'w mut S, meter: &'w mut Meter<'a>) -> Self {
        Self {
            sink,
            meter,
            entered: HashSet::new(),
        }
    }

    /// Feeds each source under its own name, or a lone folder's children
    /// when `keep_top` is false.
    pub(crate) fn write(&mut self, sources: &[PathBuf], keep_top: bool) -> Result<()> {
        self.each_source(sources, keep_top, |walker, source, _| {
            let name = root_name(source)?;
            walker.visit(source, &name)
        })
    }

    /// Feeds the sources as [`Walker::write`] does, but each from the
    /// metadata already read and without names, which a count doesn't need.
    pub(crate) fn measure(&mut self, sources: &[PathBuf], keep_top: bool) -> Result<()> {
        self.each_source(sources, keep_top, |walker, source, metadata| {
            walker.take(source, Path::new(""), metadata)
        })
    }

    fn each_source(
        &mut self,
        sources: &[PathBuf],
        keep_top: bool,
        mut feed: impl FnMut(&mut Self, &Path, Metadata) -> Result<()>,
    ) -> Result<()> {
        for source in sources {
            let Some(metadata) = source_metadata(source)? else {
                continue;
            };

            if sources.len() == 1 && metadata.is_dir() && !keep_top {
                self.meter.check(Some(source))?;
                self.enter(source)?;
                self.children(source, Path::new(""))?;
            } else {
                feed(self, source, metadata)?;
            }
        }

        Ok(())
    }

    fn visit(&mut self, path: &Path, name: &Path) -> Result<()> {
        self.meter.check(Some(path))?;

        match source_metadata(path)? {
            Some(metadata) => self.take(path, name, metadata),
            None => Ok(()),
        }
    }

    fn take(&mut self, path: &Path, name: &Path, metadata: Metadata) -> Result<()> {
        if metadata.is_dir() {
            self.enter(path)?;
            self.sink.add_dir(self.meter, path, name, &metadata)?;
            self.sink.added(self.meter, path);
            return self.children(path, name);
        }

        if metadata.is_file() {
            self.sink.add_file(self.meter, path, name, &metadata)?;
            self.sink.added(self.meter, path);
            return Ok(());
        }

        Err(Error::new(
            ErrorKind::Unsupported,
            "Only regular files and folders can be archived.",
        )
        .at(path.to_string_lossy().into_owned()))
    }

    /// Marks the folder entered, refusing one entered before.
    fn enter(&mut self, folder: &Path) -> Result<()> {
        let real = fs::canonicalize(folder)
            .map_err(|error| Error::io("Unable to resolve archive directory", folder, error))?;

        if !self.entered.insert(real) {
            return Err(
                Error::new(ErrorKind::Cycle, "Refusing to archive a directory cycle.")
                    .at(folder.to_string_lossy().into_owned()),
            );
        }

        Ok(())
    }

    fn children(&mut self, folder: &Path, name: &Path) -> Result<()> {
        let listing = fs::read_dir(folder)
            .map_err(|error| Error::io("Unable to read archive directory", folder, error))?;

        for child in listing {
            let child = child.map_err(|error| {
                Error::io("Unable to read archive directory entry", folder, error)
            })?;
            self.visit(&child.path(), &name.join(child.file_name()))?;
        }

        Ok(())
    }
}

/// The metadata of `path`, following a link; `None` when it, or what it
/// links to, doesn't exist.
fn source_metadata(path: &Path) -> Result<Option<Metadata>> {
    let read = |metadata: io::Result<Metadata>| match metadata {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(
            "Unable to read archive source metadata",
            path,
            error,
        )),
    };

    match read(fs::symlink_metadata(path))? {
        Some(metadata) if metadata.file_type().is_symlink() => read(fs::metadata(path)),
        found => Ok(found),
    }
}

/// The name a source goes into the archive under: its own file name.
fn root_name(source: &Path) -> Result<PathBuf> {
    source.file_name().map(PathBuf::from).ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidInput,
            "Unable to archive a path without a file name.",
        )
        .at(source.to_string_lossy().into_owned())
    })
}
