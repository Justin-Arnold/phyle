//! Creating archives: the request is checked and its sources measured, then
//! one walk over them feeds a zip, tar (plain, gzip or zstd) or 7z writer.

mod sevenz;
mod tar;
mod target;
mod walk;
mod zip;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::measure;
use super::progress::Meter;
use super::{PackFormat, PackLevel};
use crate::copier::{unstaged, StagedReplace};
use crate::error::{Error, ErrorKind, Result};
use crate::model::Progress;
use crate::paths;

pub(super) use walk::{Sink, Walker};

/// How to create an archive. A field the request leaves out takes its value
/// from [`PackOptions::default`].
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct PackOptions {
    pub format: PackFormat,
    pub compression_level: PackLevel,
    /// Whether a lone folder goes in as itself rather than as its children.
    pub include_top_level_directory: bool,
    pub password: Option<String>,
}

impl Default for PackOptions {
    fn default() -> Self {
        Self {
            format: PackFormat::default(),
            compression_level: PackLevel::default(),
            include_top_level_directory: true,
            password: None,
        }
    }
}

impl PackOptions {
    /// These options with the password trimmed, and dropped when blank.
    fn trimmed(&self) -> Self {
        Self {
            password: self
                .password
                .as_deref()
                .map(str::trim)
                .filter(|password| !password.is_empty())
                .map(str::to_string),
            ..self.clone()
        }
    }
}

/// Writes entries in one format, then completes the archive.
trait Writer: Sink {
    fn finish(self: Box<Self>, destination: &Path) -> Result<()>;
}

/// Writes `paths` into a new archive at `destination`, reporting progress
/// and stopping when `should_cancel` says so. See [`pack_staged`].
pub fn pack<F, C>(
    paths: &[String],
    destination: &str,
    overwrite: bool,
    options: &PackOptions,
    on_progress: F,
    should_cancel: C,
) -> Result<()>
where
    F: FnMut(Progress),
    C: FnMut() -> bool,
{
    pack_staged(
        paths,
        destination,
        overwrite,
        options,
        None,
        |_| {},
        on_progress,
        should_cancel,
    )
}

/// [`pack`], writing the archive whole into a stage beside `destination`
/// named `stage`, or a random name, and putting it in place only once
/// complete: an archive replaced stays as it was until then. A failed or
/// cancelled archive's stage is removed. `on_counting` hears true while the
/// sources are measured for the totals, and false once they are.
pub fn pack_staged<F, C, M>(
    paths: &[String],
    destination: &str,
    overwrite: bool,
    options: &PackOptions,
    stage: Option<&str>,
    mut on_counting: M,
    mut on_progress: F,
    mut should_cancel: C,
) -> Result<()>
where
    F: FnMut(Progress),
    C: FnMut() -> bool,
    M: FnMut(bool),
{
    if paths.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Select at least one item to archive.",
        ));
    }

    let sources = paths
        .iter()
        .map(|path| paths::expand(path))
        .collect::<Result<Vec<_>>>()?;
    let destination = paths::expand(destination)?;
    let options = options.trimmed();

    if options.password.is_some() && !options.format.takes_password() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Password protection is currently supported for ZIP and 7Z archives only.",
        )
        .at(destination.to_string_lossy().into_owned()));
    }

    target::prepare(&sources, &destination, overwrite, options.format)?;

    let mut meter = Meter::new(&mut on_progress, &mut should_cancel);
    meter.check(Some(&destination))?;
    meter.report(Some(&destination), true);
    let keep_top = options.include_top_level_directory;
    on_counting(true);
    let tally = measure::sources(&sources, keep_top, &mut meter);
    on_counting(false);
    let tally = tally?;

    if tally.entries == 0 {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "No archiveable files or folders were found.",
        ));
    }

    meter.set_totals(tally);
    meter.report(None, true);

    let staged = StagedReplace::named(&destination, stage, "pack")?;
    write(&sources, staged.path(), &options, &mut meter)
        .map_err(|error| unstaged(error, staged.path(), &destination))?;
    meter.check(Some(&destination))?;
    staged.flush(&destination)?;
    if overwrite {
        staged.finish(&destination)
    } else {
        staged.place_new(&destination)
    }
}

fn write(
    sources: &[PathBuf],
    destination: &Path,
    options: &PackOptions,
    meter: &mut Meter<'_>,
) -> Result<()> {
    let mut writer: Box<dyn Writer> = match options.format {
        PackFormat::Zip => Box::new(zip::ZipSink::create(destination, options)?),
        PackFormat::SevenZ => Box::new(sevenz::SevenZSink::create(destination, options)?),
        format @ (PackFormat::Tar | PackFormat::TarGz | PackFormat::TarZst) => Box::new(
            tar::TarSink::create(destination, format, options.compression_level)?,
        ),
    };

    Walker::new(&mut *writer, meter).write(sources, options.include_top_level_directory)?;
    writer.finish(destination)?;
    meter.complete();
    Ok(())
}
