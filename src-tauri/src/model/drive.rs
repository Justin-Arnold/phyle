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
    pub needs_mount: bool,
}

/// The last known connection state of a remote.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHealth {
    pub status: String,
    pub message: Option<String>,
    pub checked_at: Option<u64>,
}
