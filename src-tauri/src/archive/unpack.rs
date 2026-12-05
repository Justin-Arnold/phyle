//! Unpacking whole archives, each into a new folder of its own named after
//! it. Unpacked files keep the permission bits zips and tars store.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::measure;
use super::progress::Meter;
use super::read::{self, Flow, Item, Scope, Walk};
use super::PackFormat;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{EntryKind, Progress};
use crate::paths;

/// The folder name used when an archive's own name leaves nothing.
const FALLBACK_NAME: &str = "Archive";

/// How many numbered names are tried for an archive's folder.
const NAME_TRIES: usize = 999;

/// Unpacks each archive in `paths` into a new folder inside
/// `destination_directory`, which is created first if need be, and returns
/// those folders. A failed archive's folder is removed.
pub fn unpack<F, C>(
    paths: &[String],
    destination_directory: &str,
    mut on_progress: F,
    mut should_cancel: C,
) -> Result<Vec<String>>
where
    F: FnMut(Progress),
    C: FnMut() -> bool,
{
    if paths.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Select at least one archive to extract.",
        ));
    }

    let destination = paths::expand(destination_directory)?;
    fs::create_dir_all(&destination)
        .map_err(|error| Error::io("Unable to create extraction directory", &destination, error))?;

    let archives = paths
        .iter()
        .map(|path| paths::expand(path))
        .collect::<Result<Vec<_>>>()?;
    let mut meter = Meter::new(&mut on_progress, &mut should_cancel);
    meter.report(Some(&destination), true);
    let tally = measure::archives(&archives, &mut meter)?;
    meter.set_totals(tally);
    meter.report(None, true);

    let mut folders = Vec::new();

    for archive in &archives {
        let format = archive_format(archive)?;
        let folder = free_folder(&destination, archive)?;
        fs::create_dir(&folder)
            .map_err(|error| Error::io("Unable to create extraction folder", &folder, error))?;

        let mut unpacker = Unpacker {
            archive,
            folder: &folder,
            meter: &mut meter,
        };
        let unpacked = read::open(archive, format, Scope::Whole)
            .and_then(|mut reader| reader.read(&mut unpacker));

        if let Err(error) = unpacked {
            let _ = fs::remove_dir_all(&folder);
            return Err(error);
        }

        folders.push(folder.to_string_lossy().into_owned());
    }

    meter.complete();
    Ok(folders)
}

/// The format of `path`, which must be an archive file that can be unpacked.
pub(super) fn archive_format(path: &Path) -> Result<PackFormat> {
    let metadata = fs::metadata(path)
        .map_err(|error| Error::io("Unable to read archive metadata", path, error))?;
    let refuse = |message: &str| {
        Error::new(ErrorKind::InvalidInput, message).at(path.to_string_lossy().into_owned())
    };

    if !metadata.is_file() {
        return Err(refuse("Only archive files can be extracted."));
    }

    PackFormat::from_path(path)
        .ok_or_else(|| refuse("This archive format is not supported for extraction."))
}

/// The first free name in `parent` for `archive`'s folder: its name without
/// the archive ending, then that name with 2, 3 and so on after it.
pub(super) fn free_folder(parent: &Path, archive: &Path) -> Result<PathBuf> {
    let base = PackFormat::stem(archive)
        .map(|stem| folder_name(&stem))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| FALLBACK_NAME.to_string());

    (1..=NAME_TRIES)
        .map(|number| match number {
            1 => parent.join(&base),
            _ => parent.join(format!("{base} {number}")),
        })
        .find(|candidate| !candidate.exists())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::Io,
                "Unable to choose a unique extraction folder.",
            )
            .at(parent.to_string_lossy().into_owned())
        })
}

/// `name` made fit to name a folder: separators and NULs become `_`, and
/// spaces and then dots are trimmed from the ends.
fn folder_name(name: &str) -> String {
    name.chars()
        .map(|character| match character {
            '/' | '\\' | '\0' => '_',
            _ => character,
        })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .to_string()
}

/// Writes each entry of one archive into its folder.
struct Unpacker<'w, 'a> {
    archive: &'w Path,
    folder: &'w Path,
    meter: &'w mut Meter<'a>,
}

impl Walk for Unpacker<'_, '_> {
    fn ahead(&mut self) -> Result<()> {
        self.meter.check(Some(self.archive))
    }

    fn entry(&mut self, item: &Item, contents: &mut dyn Read) -> Result<Flow> {
        let Some((relative, kind, size)) = item.unpacked(self.archive)? else {
            return Ok(Flow::Continue(()));
        };
        let output = self.folder.join(relative);

        match kind {
            EntryKind::Directory => {
                fs::create_dir_all(&output).map_err(|error| {
                    Error::io("Unable to create extracted directory", &output, error)
                })?;
                self.meter.entry_done(&output);
            }
            EntryKind::File => {
                self.write_file(contents, &output, size)?;
                self.meter.entry_done(&output);

                if let Some(mode) = item.mode {
                    fs::set_permissions(&output, fs::Permissions::from_mode(mode & 0o777))
                        .map_err(|error| {
                            Error::io("Unable to apply extracted file permissions", &output, error)
                        })?;
                }
            }
            EntryKind::Symlink | EntryKind::Other => self.meter.entry_done(&output),
        }

        Ok(Flow::Continue(()))
    }
}

impl Unpacker<'_, '_> {
    /// Writes a new file at `output`, refusing to replace anything there.
    fn write_file(&mut self, contents: &mut dyn Read, output: &Path, size: u64) -> Result<()> {
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                Error::io("Unable to create extracted parent directory", parent, error)
            })?;
        }

        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)
            .map_err(|error| Error::io("Unable to create extracted file", output, error))?;

        self.meter.pump(contents, &mut file, output, size)
    }
}
