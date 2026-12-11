//! The shell scripts run as root that a cancel can stop: copying or moving
//! one item, staged so a destination is only replaced by a complete copy;
//! running one command; and writing an archive beside its destination.

use std::path::Path;

use super::runner::{Call, Output};
use super::Sudo;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::paths;

/// The start of every script that can be cancelled. It sets `set -eu`, an
/// empty `stage` that is removed however the script ends, and `watched`,
/// which runs a command as a child the caller can stop.
///
/// Phyle can't signal a process running as root, so it cancels by closing
/// the script's stdin, as Phyle going does too. A watcher in the background
/// reads stdin to its end, passing over any lines (the password, when sudo
/// had a cached sign-in and didn't read it), and then sends the script `TERM`, which
/// stops the running child; the script then exits [`CANCELLED`] at the next
/// `watched` or right after the one running. A cancel that arrives after the
/// last `watched` lets the script finish.
macro_rules! cancelable {
    ($body:literal) => {
        concat!(
            r#"
set -eu

stage=
child=
stop=0

drop_stage() {
  if [ -n "$stage" ]; then
    rm -rf -- "$stage"
    stage=
  fi
}

cancelled() {
  echo "PHYLE_CANCELLED" >&2
  exit 75
}

trap 'stop=1; if [ -n "$child" ]; then kill "$child" 2>/dev/null || true; fi' TERM
trap 'exit 129' HUP
trap 'exit 130' INT
exec 3<&0
( while IFS= read -r _ <&3; do :; done; kill -TERM "$$" 2>/dev/null || true ) &
watcher=$!
exec 3<&-
trap 'kill "$watcher" 2>/dev/null || true; drop_stage' EXIT

watched() {
  if [ "$stop" = 1 ]; then cancelled; fi
  "$@" </dev/null &
  child=$!
  if [ "$stop" = 1 ]; then kill "$child" 2>/dev/null || true; fi
  status=0
  wait "$child" || status=$?
  while kill -0 "$child" 2>/dev/null; do
    wait "$child" || true
  done
  child=
  if [ "$stop" = 1 ]; then cancelled; fi
  return "$status"
}
"#,
            $body
        )
    };
}

/// Copies or moves `$3` to `$4` in folder `$5`. `$1` is `copy` or `move`,
/// `$2` is `1` to replace what is at `$4`, `$6` is `1` to stage even a
/// move within one device, and `$7` starts the stage folder's name, which
/// ends in random letters: a job's item's own, so the job can find it.
///
/// A move within one device is a single rename. Anything else is copied in
/// full into a hidden stage folder beside the destination, then put in place
/// by a rename, and a move removes its source only after that. The stage is
/// removed however the script ends. A cancel stops the copy; once the item
/// is in place a move finishes removing its source.
///
/// Exits 74 when a folder would go inside itself, 73 when, without
/// replacing, something appeared at the destination first, and
/// [`CANCELLED`] when cancelled.
pub(super) const CARRY_SCRIPT: &str = cancelable!(
    r#"
action=$1
replace=$2
from=$3
to=$4
into=$5
always_stage=${6:-0}
prefix=${7:-.phyle-stage.}

present() {
  [ -e "$1" ] || [ -L "$1" ]
}

place() {
  item=$1

  if [ "$replace" = "1" ]; then
    mv -f -T -- "$item" "$to"
    return
  fi

  # coreutils 9.2 to 9.4 make `mv -n` fail when it skips an existing
  # destination; other releases skip quietly. Either way the item is left
  # where it was, so that is what decides.
  status=0
  mv -n -T -- "$item" "$to" || status=$?
  if present "$item" && { [ "$status" -eq 0 ] || present "$to"; }; then
    echo "PHYLE_DESTINATION_EXISTS" >&2
    return 73
  fi
  return "$status"
}

if [ -d "$from" ] && [ ! -L "$from" ]; then
  real_from=$(readlink -f -- "$from")
  real_to=$(readlink -m -- "$to")

  case "$real_to" in
    "$real_from"|"$real_from"/*)
      echo "PHYLE_INVALID_TRANSFER_TARGET" >&2
      exit 74
      ;;
  esac
fi

if [ "$action" = "move" ] && [ "$always_stage" != "1" ]; then
  from_device=$(stat -c %d -- "$from")
  into_device=$(stat -L -c %d -- "$into")

  if [ "$from_device" = "$into_device" ]; then
    place "$from"
    sync -f "$into" 2>/dev/null || true
    exit 0
  fi
fi

stage=$(mktemp -d "$into/${prefix}XXXXXX")
staged="$stage/item"

watched cp -a -T -- "$from" "$staged"
sync -f "$staged" 2>/dev/null || true
place "$staged"
sync -f "$into" 2>/dev/null || true

if [ "$action" = "move" ]; then
  rm -rf -- "$from"
fi
"#
);

/// Runs `"$@"` so a cancel can stop it.
pub(super) const WATCHED_RUN: &str = cancelable!(
    r#"
watched "$@"
"#
);

/// Writes an archive with the command from `$5` on (after a `--` in `$4`)
/// into the hidden file `$3`
/// beside the destination `$1`, then puts it in place, replacing what is
/// there when `$2` is `1`. The command names `$3` as its output. A cancel or
/// failure leaves the destination as it was.
///
/// Exits 73 when, without replacing, something appeared at the destination
/// first, and [`CANCELLED`] when cancelled.
pub(super) const PACK_SCRIPT: &str = cancelable!(
    r#"
to=$1
replace=$2
stage=$3
shift 4

watched "$@"

if [ ! -e "$stage" ]; then
  echo "PHYLE_ARCHIVE_MISSING" >&2
  exit 1
fi

if [ "$replace" = "1" ]; then
  mv -f -T -- "$stage" "$to"
else
  status=0
  mv -n -T -- "$stage" "$to" || status=$?
  if [ -e "$stage" ]; then
    echo "PHYLE_DESTINATION_EXISTS" >&2
    exit 73
  fi
  if [ "$status" -ne 0 ]; then
    exit "$status"
  fi
fi
stage=
"#
);

/// The exit status of a [`cancelable!`] script that was cancelled.
pub(super) const CANCELLED: i32 = 75;
/// The exit status of [`CARRY_SCRIPT`] when the destination appeared first.
pub(super) const DESTINATION_TAKEN: i32 = 73;
/// The exit status of [`CARRY_SCRIPT`] when a folder would go inside itself.
const INTO_ITSELF: i32 = 74;

/// Whether [`CARRY_SCRIPT`] keeps or removes the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Carry {
    Copy,
    Move,
}

impl Carry {
    fn word(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }
}

impl Sudo {
    /// Copies or moves one item. Without `overwrite` an existing destination
    /// is refused; with it, a folder on either side is.
    /// Its stage's name starts with `stage`, or a name of its own without.
    pub(super) fn carry(
        &self,
        carry: Carry,
        from: &str,
        to: &str,
        overwrite: bool,
        stage: Option<&str>,
    ) -> Result<()> {
        let from = paths::expand(from)?;
        let to = paths::expand(to)?;
        let taken = self.exists(&to)?;

        if taken && !overwrite {
            return Err(paths::occupied(&to));
        }

        if taken && (self.is_folder(&from)? || self.is_folder(&to)?) {
            return Err(paths::wrong_type(&to));
        }

        let into = parent_of(&to);
        let call = Call::new("sh")
            .args(["-c", CARRY_SCRIPT, "phyle-carry", carry.word()])
            .arg(if overwrite { "1" } else { "0" })
            .args([from.as_os_str(), to.as_os_str(), into.as_os_str()])
            .arg("0")
            .arg(stage.unwrap_or(".phyle-stage."))
            .about(&from);

        carried(&call, self.run_watched(&call)?, &to)
    }
}

/// What a finished [`CARRY_SCRIPT`] run means for the item bound for `to`.
pub(super) fn carried(call: &Call, output: Output, to: &Path) -> Result<()> {
    match output.status.code() {
        Some(0) => Ok(()),
        Some(CANCELLED) => Err(jobs::control::cancelled(call.about_path())),
        Some(INTO_ITSELF) => Err(Error::new(
            ErrorKind::InvalidPath,
            "A folder cannot be copied or moved into itself or one of its descendants.",
        )
        .at(to.to_string_lossy())),
        Some(DESTINATION_TAKEN) => Err(paths::occupied(to)),
        _ => Err(call.failure(&output)),
    }
}

/// The folder `path` is in; `.` for a bare name.
fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}
