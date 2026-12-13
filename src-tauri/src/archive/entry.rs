//! Entries inside archives: what a listing knows of one, the safe
//! `/`-separated paths they are named by, the names new entries are stored
//! under, and their timestamps.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sevenz_rust2::ArchiveEntry;

use crate::error::{Error, ErrorKind, Result};
use crate::model::EntryKind;

/// One entry as browsing and copying out see it.
#[derive(Debug, Clone)]
pub(super) struct Info {
    /// The safe inner path.
    pub path: String,
    pub kind: EntryKind,
    /// The size, for a file.
    pub size: Option<u64>,
    pub modified_at: Option<u64>,
    pub is_symlink: bool,
}

/// `path` as a safe inner path: `\` read as `/`, each part trimmed, blank
/// and `.` parts dropped. A `..` part makes it unsafe, `None`.
pub(super) fn tidy(path: &str) -> Option<String> {
    path.replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != ".")
        .map(|part| (part != "..").then_some(part))
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

/// The last part of an inner path: the entry's own name.
pub(super) fn leaf(path: &str) -> &str {
    path.rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// True when `path` lies somewhere inside the folder `parent`.
pub(super) fn lies_under(path: &str, parent: &str) -> bool {
    !parent.is_empty()
        && path
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The name a new entry is stored under: the parts of `path`, which must all
/// be plain names. `kind` names the archive in the messages: `zip`, `tar` or
/// `7z`.
pub(super) fn stored_name(path: &Path, kind: &str) -> Result<PathBuf> {
    let refuse = |message: String| {
        Error::new(ErrorKind::UnsafeArchiveEntry, message).at(path.to_string_lossy().into_owned())
    };
    let mut name = PathBuf::new();

    for component in path.components() {
        match component {
            Component::Normal(part) => name.push(part),
            _ => {
                return Err(refuse(format!(
                    "Unable to create a safe {kind} entry path."
                )))
            }
        }
    }

    if name.as_os_str().is_empty() {
        return Err(refuse(format!(
            "Unable to create a {kind} entry without a file name."
        )));
    }

    Ok(name)
}

/// When a zip entry was last changed, from its DOS date and time, which zip
/// tools write in local time. `None` for a date that can't be.
pub(super) fn dos_seconds(stamp: zip::DateTime) -> Option<u64> {
    let (year, month, day) = (
        i32::from(stamp.year()),
        u32::from(stamp.month()),
        u32::from(stamp.day()),
    );
    let (hour, minute, second) = (
        u32::from(stamp.hour()),
        u32::from(stamp.minute()),
        u32::from(stamp.second()),
    );
    // Checked as a date first: `mktime` would take 31 February for March.
    calendar_seconds(year, month, day, hour, minute, second)?;

    // SAFETY: `tm` is a plain C struct, zeroed and then filled in; `mktime`
    // reads and normalises it and touches nothing else.
    let seconds = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = year - 1900;
        tm.tm_mon = month as libc::c_int - 1;
        tm.tm_mday = day as libc::c_int;
        tm.tm_hour = hour as libc::c_int;
        tm.tm_min = minute as libc::c_int;
        tm.tm_sec = second as libc::c_int;
        tm.tm_isdst = -1;
        libc::mktime(&mut tm)
    };
    u64::try_from(seconds).ok()
}

/// The DOS date and time a zip entry changed at `seconds` gets, in local
/// time as zip tools write it. `None` outside the years DOS dates hold,
/// 1980 to 2107, which leaves the zip library's 1980-01-01.
pub(super) fn dos_stamp(seconds: u64) -> Option<zip::DateTime> {
    let time = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: `localtime_r` writes into `tm`, which outlives the call, and
    // reads only `time`.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() {
            return None;
        }
        tm
    };
    zip::DateTime::from_date_and_time(
        u16::try_from(tm.tm_year + 1900).ok()?,
        u8::try_from(tm.tm_mon + 1).ok()?,
        u8::try_from(tm.tm_mday).ok()?,
        u8::try_from(tm.tm_hour).ok()?,
        u8::try_from(tm.tm_min).ok()?,
        u8::try_from(tm.tm_sec.min(59)).ok()?,
    )
    .ok()
}

/// Seconds since the Unix epoch for a UTC date and time, `None` before the
/// epoch or for a date that can't be, such as 31 February. A leap second
/// counts as one more.
pub(super) fn calendar_seconds(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<u64> {
    if !(1..=12).contains(&month)
        || !(1..=days_in(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let seconds = epoch_days(year, month, day)
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600)?
        .checked_add(i64::from(minute) * 60)?
        .checked_add(i64::from(second))?;

    u64::try_from(seconds).ok()
}

/// The days in `month` of `year`, in the proleptic Gregorian calendar.
fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar. Years
/// are counted from March, so the leap day ends one, and in 400-year eras
/// of 146,097 days.
fn epoch_days(year: i32, month: u32, day: u32) -> i64 {
    let year = i64::from(year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_from_march = i64::from(month) + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era - 719_468
}

/// When a 7z entry was last changed, when it says.
pub(super) fn sevenz_seconds(entry: &ArchiveEntry) -> Option<u64> {
    if !entry.has_last_modified_date {
        return None;
    }

    unix_seconds(entry.last_modified_date().into())
}

/// When the file at `path` was last changed.
pub(super) fn file_mtime(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(unix_seconds)
}

fn unix_seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}
