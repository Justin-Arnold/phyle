//! The archive formats, told apart by the ending of a file's name, and the
//! compression levels each one is written at.

use std::path::Path;

use flate2::Compression;
use serde::{Deserialize, Serialize};

/// An archive format. Each one can be browsed, unpacked and created.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PackFormat {
    #[default]
    Zip,
    Tar,
    TarGz,
    TarZst,
    SevenZ,
}

/// How hard a new archive is compressed.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PackLevel {
    Fast,
    #[default]
    Balanced,
    Best,
}

/// The file-name endings that mark an archive, matched without regard to
/// case. No name ends in two of them. A new archive may take any of its
/// format's, though Phyle offers the long ones.
const ENDINGS: [(&str, PackFormat); 7] = [
    (".tar.zst", PackFormat::TarZst),
    (".tar.gz", PackFormat::TarGz),
    (".tgz", PackFormat::TarGz),
    (".tzst", PackFormat::TarZst),
    (".zip", PackFormat::Zip),
    (".tar", PackFormat::Tar),
    (".7z", PackFormat::SevenZ),
];

impl PackFormat {
    /// The format the ending of `path`'s file name marks, if any.
    pub fn from_path(path: &Path) -> Option<Self> {
        Self::split(path).map(|(_, format)| format)
    }

    /// `path`'s file name without its archive ending: `My Photos` for
    /// `My Photos.TAR.GZ`.
    pub(super) fn stem(path: &Path) -> Option<String> {
        Self::split(path).map(|(stem, _)| stem)
    }

    fn split(path: &Path) -> Option<(String, Self)> {
        let name = path.file_name()?.to_string_lossy();
        let lower = name.to_ascii_lowercase();
        let (ending, format) = ENDINGS.iter().find(|(ending, _)| lower.ends_with(ending))?;

        Some((name[..name.len() - ending.len()].to_string(), *format))
    }

    /// Whether `path`'s name ends in one of this format's endings, so a new
    /// archive of it may take that name.
    pub(crate) fn names(self, path: &Path) -> bool {
        Self::from_path(path) == Some(self)
    }

    /// The ending Phyle gives a new archive's name.
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Zip => ".zip",
            Self::Tar => ".tar",
            Self::TarGz => ".tar.gz",
            Self::TarZst => ".tar.zst",
            Self::SevenZ => ".7z",
        }
    }

    /// The format's name in messages.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarZst => "TAR.ZST",
            Self::SevenZ => "7Z",
        }
    }

    /// Whether a new archive of this format can be password-protected.
    pub(super) fn takes_password(self) -> bool {
        matches!(self, Self::Zip | Self::SevenZ)
    }
}

impl PackLevel {
    /// The level as zip's deflate, gzip and 7z's LZMA2 number it.
    fn step(self) -> u8 {
        match self {
            Self::Fast => 1,
            Self::Balanced => 6,
            Self::Best => 9,
        }
    }

    pub(super) fn deflate(self) -> i32 {
        i32::from(self.step())
    }

    pub(super) fn gzip(self) -> Compression {
        Compression::new(u32::from(self.step()))
    }

    pub(super) fn lzma(self) -> u32 {
        u32::from(self.step())
    }

    /// The zstd level, which reaches past the others at its best.
    pub(super) fn zstd(self) -> i32 {
        match self {
            Self::Best => 19,
            level => i32::from(level.step()),
        }
    }
}
