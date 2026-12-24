use serde::Serialize;

/// A mounted or attachable drive, or a remote, as the sidebar lists it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub name: String,
    pub path: String,
    pub device_path: Option<String>,
    pub detail: Option<String>,
    pub is_removable: bool,
    pub is_mounted: bool,
    pub is_encrypted: bool,
    pub needs_unlock: bool,
    pub capabilities: Option<RemoteCaps>,
    pub health: Option<RemoteHealth>,
}

/// What a remote's backend can do.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCaps {
    pub can_read: bool,
    pub can_write: bool,
    pub can_create_folders: bool,
    /// A whole SMB server lists shares at its root. Only the shares hold files.
    pub root_lists_shares: bool,
    pub can_rename: bool,
    pub can_delete: bool,
    pub can_recursive_delete: bool,
    pub can_server_side_copy: bool,
    pub can_stream_media: bool,
    pub can_search_filenames: bool,
    pub can_search_content: bool,
    pub has_posix_permissions: bool,
    pub has_owner_group: bool,
    pub has_symlinks: bool,
    pub is_mount_backed: bool,
}

/// The last known connection state of a remote.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHealth {
    pub status: RemoteStatus,
    pub message: Option<String>,
    /// When it was last checked or used, in seconds since the Unix epoch.
    pub checked_at: Option<u64>,
}

/// How a remote's connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteStatus {
    /// Not checked yet.
    #[default]
    Unknown,
    /// A check the user asked for is running.
    Checking,
    /// Connected and answering.
    Connected,
    /// Answering, with no connection kept open.
    Idle,
    /// The server can't be reached, or the folder behind it isn't there.
    Offline,
    /// The server refused the sign-in.
    AuthRequired,
    /// The SFTP server's key isn't trusted yet.
    Untrusted,
    /// Anything else that went wrong, such as a server key that changed.
    Error,
}
