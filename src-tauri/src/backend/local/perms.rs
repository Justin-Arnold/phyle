//! Unix modes read the way the properties view shows them: the three
//! classes' bits, `rwxr-xr-x`, the octal digits, and the owner and group.

use std::fs;
use std::os::unix::fs::MetadataExt;

use super::owner;
use crate::model::{Perms, Rwx};

/// A Unix mode. Special bits (setuid, setgid, sticky) are kept but never
/// shown in the symbolic or octal form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mode(pub(crate) u32);

impl Mode {
    const LETTERS: [char; 3] = ['r', 'w', 'x'];

    /// The read, write and execute bits of the class `shift` bits up: 6 for
    /// the owner, 3 for the group, 0 for others.
    pub(crate) fn class(self, shift: u32) -> Rwx {
        let bits = self.0 >> shift;

        Rwx {
            read: bits & 0o4 != 0,
            write: bits & 0o2 != 0,
            execute: bits & 0o1 != 0,
        }
    }

    /// The nine permission bits as `rwxr-xr-x`.
    pub(crate) fn symbolic(self) -> String {
        (0..9)
            .map(|place| {
                let bit = 0o400 >> place;
                if self.0 & bit != 0 {
                    Self::LETTERS[place % 3]
                } else {
                    '-'
                }
            })
            .collect()
    }

    /// The nine permission bits as three octal digits.
    pub(crate) fn octal(self) -> String {
        format!("{:03o}", self.0 & 0o777)
    }

    /// True when no one may write.
    pub(crate) fn read_only(self) -> bool {
        self.0 & 0o222 == 0
    }

    /// The mode with search added for every class that may read: what a
    /// folder takes in a recursive chmod.
    pub(crate) fn searchable(self) -> u32 {
        self.0 | ((self.0 & 0o444) >> 2)
    }

    /// What a file below the folder takes in a recursive chmod, as chmod's
    /// `X` gives it: the mode's read and write, its execute only when the
    /// file is already `executable` by someone, and never setuid, setgid or
    /// sticky.
    pub(crate) fn for_file(self, executable: bool) -> u32 {
        self.0 & if executable { 0o777 } else { 0o666 }
    }

    /// The mode as the properties view shows it, with whatever is known of
    /// the owner and group.
    pub(crate) fn perms(
        self,
        uid: Option<u32>,
        gid: Option<u32>,
        owner_name: Option<String>,
        group_name: Option<String>,
    ) -> Perms {
        Perms {
            owner: self.class(6),
            group: self.class(3),
            others: self.class(0),
            symbolic: self.symbolic(),
            octal: self.octal(),
            mode: self.0,
            owner_name,
            group_name,
            uid,
            gid,
        }
    }
}

/// The permissions of a local item, with its owner and group named.
pub(crate) fn perms_of(metadata: &fs::Metadata) -> Option<Perms> {
    Some(perms_from_mode(
        metadata.mode() & 0o7777,
        Some(metadata.uid()),
        Some(metadata.gid()),
        true,
    ))
}

/// The permissions for `mode`, naming the owner and group from the system's
/// user database when `resolve_names` is on.
pub(crate) fn perms_from_mode(
    mode: u32,
    uid: Option<u32>,
    gid: Option<u32>,
    resolve_names: bool,
) -> Perms {
    let owner_name = uid.filter(|_| resolve_names).and_then(owner::user);
    let group_name = gid.filter(|_| resolve_names).and_then(owner::group);

    Mode(mode).perms(uid, gid, owner_name, group_name)
}
