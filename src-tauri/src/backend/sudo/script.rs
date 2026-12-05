//! Copying or moving one item as root, staged so a destination is only
//! replaced by a complete copy, all in one shell script.

use std::path::Path;

use super::runner::{Call, Output};
use super::Sudo;
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

/// Copies or moves `$3` to `$4` in folder `$5`. `$1` is `copy` or `move`,
/// `$2` is `1` to replace what is at `$4`, and `$6` is `1` to stage even a
/// move within one device.
///
/// A move within one device is a single rename. Anything else is copied in
/// full into a hidden stage folder beside the destination, then put in place
/// by a rename, and a move removes its source only after that. The stage is
/// removed however the script ends.
///
/// Exits 74 when a folder would go inside itself, and 73 when, without
/// replacing, something appeared at the destination first.
pub(super) const CARRY_SCRIPT: &str = r#"
set -eu

action=$1
replace=$2
from=$3
to=$4
into=$5
always_stage=${6:-0}
stage=

present() {
  [ -e "$1" ] || [ -L "$1" ]
}

drop_stage() {
  if [ -n "$stage" ]; then
    rm -rf -- "$stage"
  fi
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
  into_device=$(stat -c %d -- "$into")

  if [ "$from_device" = "$into_device" ]; then
    place "$from"
    sync -f "$into" 2>/dev/null || true
    exit 0
  fi
fi

stage=$(mktemp -d "$into/.phyle-stage.XXXXXX")
trap drop_stage EXIT HUP INT TERM
staged="$stage/item"

cp -a -T -- "$from" "$staged"
sync -f "$staged" 2>/dev/null || true
place "$staged"
sync -f "$into" 2>/dev/null || true

if [ "$action" = "move" ]; then
  rm -rf -- "$from"
fi
"#;

/// The exit status of [`CARRY_SCRIPT`] when the destination appeared first.
const DESTINATION_TAKEN: i32 = 73;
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
    pub(super) fn carry(&self, carry: Carry, from: &str, to: &str, overwrite: bool) -> Result<()> {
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
            .about(&from);

        carried(&call, self.run(&call)?, &to)
    }
}

/// What a finished [`CARRY_SCRIPT`] run means for the item bound for `to`.
pub(super) fn carried(call: &Call, output: Output, to: &Path) -> Result<()> {
    match output.status.code() {
        Some(0) => Ok(()),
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
