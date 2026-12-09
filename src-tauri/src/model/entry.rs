use serde::Serialize;

/// One row of a folder listing.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub modified_at: Option<u64>,
    pub is_hidden: bool,
    pub is_symlink: bool,
    pub is_readonly: bool,
    pub tag_color: Option<String>,
    /// Why this entry couldn't be read, when listing it partly failed (a dead
    /// mount, a permission error). The folder still lists; this row says why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

impl EntryKind {
    /// Where this kind sorts in a listing: folders first, then files,
    /// symlinks and anything else.
    pub fn order(self) -> u8 {
        match self {
            EntryKind::Directory => 0,
            EntryKind::File => 1,
            EntryKind::Symlink => 2,
            EntryKind::Other => 3,
        }
    }
}

/// Everything known about one item, for the properties view.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EntryDetails {
    pub path: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
    pub modified_at: Option<u64>,
    pub created_at: Option<u64>,
    pub accessed_at: Option<u64>,
    pub is_hidden: bool,
    pub is_symlink: bool,
    pub is_readonly: bool,
    pub permissions: Option<Perms>,
}

/// Unix permissions of an item, with its owner and group.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Perms {
    pub owner: Rwx,
    pub group: Rwx,
    pub others: Rwx,
    pub symbolic: String,
    pub octal: String,
    pub mode: u32,
    pub owner_name: Option<String>,
    pub group_name: Option<String>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
}

/// Read, write and execute bits for one class of user.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Rwx {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}
