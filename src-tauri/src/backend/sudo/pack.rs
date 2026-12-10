//! Creating and extracting archives as root with the system's `zip`, `tar`
//! and `unzip`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::runner::{tool_result, Call};
use super::script::{DESTINATION_TAKEN, PACK_SCRIPT};
use super::Sudo;
use crate::archive::{PackFormat, PackLevel, PackOptions};
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

/// How each format is named and written.
pub(super) trait Format {
    /// The suffix an archive's name must end in.
    fn suffix(self) -> &'static str;
    /// The name errors use.
    fn label(self) -> &'static str;
}

impl Format for PackFormat {
    fn suffix(self) -> &'static str {
        match self {
            PackFormat::Zip => ".zip",
            PackFormat::Tar => ".tar",
            PackFormat::TarGz => ".tar.gz",
            PackFormat::TarZst => ".tar.zst",
            PackFormat::SevenZ => ".7z",
        }
    }

    fn label(self) -> &'static str {
        match self {
            PackFormat::Zip => "Zip",
            PackFormat::Tar => "Tar",
            PackFormat::TarGz => "Tar.gz",
            PackFormat::TarZst => "Tar.zst",
            PackFormat::SevenZ => "7Z",
        }
    }
}

/// The `zip` flag for a compression level.
pub(super) fn zip_level(level: PackLevel) -> &'static str {
    match level {
        PackLevel::Fast => "-1",
        PackLevel::Balanced => "-6",
        PackLevel::Best => "-9",
    }
}

impl Sudo {
    /// Writes `paths`, which must share one folder, into a new archive at
    /// `destination`. The archive is written beside it under a hidden name
    /// and put in place once complete, so a cancel or failure leaves the
    /// destination as it was.
    pub fn pack(
        &self,
        paths: &[String],
        destination: &str,
        overwrite: bool,
        options: &PackOptions,
    ) -> Result<()> {
        self.pack_staged(paths, destination, overwrite, options, None)
    }

    /// [`Sudo::pack`], its stage's name starting with `stage`, from
    /// [`crate::copier::output_prefix`], so the job can find it.
    pub fn pack_staged(
        &self,
        paths: &[String],
        destination: &str,
        overwrite: bool,
        options: &PackOptions,
        stage: Option<&str>,
    ) -> Result<()> {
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
        let at = |error: Error| error.at(destination.to_string_lossy());
        let name = destination
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let suffix = options.format.suffix();

        if !name.ends_with(suffix) {
            return Err(at(Error::new(
                ErrorKind::InvalidPath,
                format!(
                    "{} archive names must end in {suffix}.",
                    options.format.label()
                ),
            )));
        }

        if options.format == PackFormat::SevenZ {
            return Err(at(seven_z_unsupported()));
        }

        if zip_password(options).is_some() && options.format != PackFormat::Zip {
            return Err(at(Error::new(
                ErrorKind::Unsupported,
                "Elevated password-protected archives are supported for ZIP archives only.",
            )));
        }

        let into = destination.parent().ok_or_else(|| {
            at(Error::new(
                ErrorKind::InvalidPath,
                "Unable to resolve the archive destination folder.",
            ))
        })?;
        let folder = shared_folder(&sources)?;

        if destination.exists() {
            if destination.is_dir() {
                return Err(at(Error::new(
                    ErrorKind::TypeConflict,
                    "A folder already exists with that archive name.",
                )));
            }

            if !overwrite {
                return Err(at(Error::new(
                    ErrorKind::Exists,
                    "A file already exists with that archive name.",
                )));
            }
        }

        self.exec(&Call::new("mkdir").args(["-p", "--"]).arg(into).about(into))?;

        let (program, flags, label) = match options.format {
            PackFormat::Zip => ("zip", zip_flags(options), "zip"),
            PackFormat::Tar => ("tar", vec![OsString::from("-cf")], PackFormat::Tar.label()),
            PackFormat::TarGz => (
                "tar",
                vec![OsString::from("-czf")],
                PackFormat::TarGz.label(),
            ),
            PackFormat::TarZst => (
                "tar",
                vec![OsString::from("--zstd"), OsString::from("-cf")],
                PackFormat::TarZst.label(),
            ),
            PackFormat::SevenZ => return Err(at(seven_z_unsupported())),
        };
        let (within, members) = self.members(&sources, &folder, options)?;
        let stage = into.join(stage_name(&destination, stage));
        let call = Call::new("sh")
            .args(["-c", PACK_SCRIPT, "phyle-pack"])
            .arg(&destination)
            .arg(if overwrite { "1" } else { "0" })
            .arg(&stage)
            .args(["--", program])
            .args(flags)
            .arg(&stage)
            .args(members)
            .shown(program)
            .about(&destination)
            .within(&within);

        let output = self.run_watched(&call)?;
        if output.status.code() == Some(DESTINATION_TAKEN) {
            return Err(paths::occupied(&destination));
        }
        tool_result(&call, output)?;

        if destination.exists() {
            Ok(())
        } else {
            Err(at(Error::new(
                ErrorKind::ArchiveFailed,
                format!("The {label} archive was not created."),
            )))
        }
    }

    /// Extracts each ZIP archive in `paths` into a new folder of its own in
    /// `destination_directory`, returning those folders.
    pub fn unpack(&self, paths: &[String], destination_directory: &str) -> Result<Vec<String>> {
        if paths.is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Select at least one archive to extract.",
            ));
        }

        let into = paths::expand(destination_directory)?;
        self.exec(
            &Call::new("mkdir")
                .args(["-p", "--"])
                .arg(&into)
                .about(&into),
        )?;

        let mut folders = Vec::new();

        for path in paths {
            let archive = paths::expand(path)?;
            let is_zip = archive
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"));

            if !is_zip {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "Elevated extraction currently supports only .zip archives.",
                )
                .at(archive.to_string_lossy()));
            }

            let folder = extraction_folder(&into, &archive)?;
            self.exec(&Call::new("mkdir").arg("--").arg(&folder).about(&folder))?;

            let unzip = Call::watched("unzip")
                .arg("-q")
                .arg(&archive)
                .arg("-d")
                .arg(&folder)
                .about(&archive);

            if let Err(error) = self.exec_tool(&unzip) {
                let _ = self.exec(
                    &Call::new("rm")
                        .args(["-rf", "--"])
                        .arg(&folder)
                        .about(&folder),
                );
                return Err(error);
            }

            folders.push(folder.to_string_lossy().into_owned());
        }

        Ok(folders)
    }

    /// Where the archive tool runs, and the members it is given there: `.`
    /// inside a lone folder whose own name is left out, else each item's
    /// name inside `folder`.
    fn members(
        &self,
        sources: &[PathBuf],
        folder: &Path,
        options: &PackOptions,
    ) -> Result<(PathBuf, Vec<OsString>)> {
        if let [only] = sources {
            if !options.include_top_level_directory && self.is_folder(only)? {
                return Ok((only.clone(), vec![OsString::from(".")]));
            }
        }

        let members = sources
            .iter()
            .map(|path| {
                let name = path.file_name().ok_or_else(|| {
                    Error::new(
                        ErrorKind::InvalidInput,
                        "Unable to archive a path without a file name.",
                    )
                    .at(path.to_string_lossy())
                })?;

                Ok(Path::new(".").join(name).into_os_string())
            })
            .collect::<Result<Vec<_>>>()?;

        Ok((folder.to_path_buf(), members))
    }
}

/// The hidden name an archive bound for `destination` is written under,
/// starting with `prefix` when a job gives one, and ending in the
/// destination's own name so the tools keep its suffix.
fn stage_name(destination: &Path, prefix: Option<&str>) -> OsString {
    let mut name = match prefix {
        Some(prefix) => OsString::from(prefix),
        None => {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos());
            OsString::from(format!(".phyle-pack-{}-{unique}-", std::process::id()))
        }
    };
    name.push(destination.file_name().unwrap_or_default());
    name
}

/// The trimmed ZIP password, when one was given.
fn zip_password(options: &PackOptions) -> Option<&str> {
    options
        .password
        .as_deref()
        .map(str::trim)
        .filter(|password| !password.is_empty())
}

fn zip_flags(options: &PackOptions) -> Vec<OsString> {
    let mut flags = vec![
        OsString::from("-r"),
        OsString::from("-q"),
        OsString::from(zip_level(options.compression_level)),
    ];

    if let Some(password) = zip_password(options) {
        flags.push(OsString::from("-P"));
        flags.push(OsString::from(password));
    }

    flags
}

fn seven_z_unsupported() -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "Creating 7Z archives with elevated permissions is not supported yet.",
    )
}

/// The folder every source is in: the first one's, which the rest must
/// share.
pub(super) fn shared_folder(sources: &[PathBuf]) -> Result<PathBuf> {
    let first = sources.first().ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidInput,
            "Select at least one item to archive.",
        )
    })?;
    let folder = first.parent().ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidInput,
            "Unable to resolve the selected item folder.",
        )
        .at(first.to_string_lossy())
    })?;

    if let Some(stray) = sources[1..]
        .iter()
        .find(|path| path.parent() != Some(folder))
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Selected items must be in the same folder.",
        )
        .at(stray.to_string_lossy()));
    }

    Ok(folder.to_path_buf())
}

/// A folder in `into` named for `archive` that doesn't exist yet: the
/// archive's cleaned stem, else `Archive`, then `… 2` up to `… 999`.
pub(super) fn extraction_folder(into: &Path, archive: &Path) -> Result<PathBuf> {
    let stem = archive
        .file_stem()
        .and_then(OsStr::to_str)
        .map(clean_name)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Archive".to_string());

    (1..1000)
        .map(|count| match count {
            1 => into.join(&stem),
            _ => into.join(format!("{stem} {count}")),
        })
        .find(|candidate| !candidate.exists())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::Io,
                "Unable to choose a unique extraction folder.",
            )
            .at(into.to_string_lossy())
        })
}

/// `name` with path separators and NULs replaced by `_`, then trimmed of
/// spaces and then of dots.
pub(super) fn clean_name(name: &str) -> String {
    name.replace(['/', '\\', '\0'], "_")
        .trim()
        .trim_matches('.')
        .to_string()
}
