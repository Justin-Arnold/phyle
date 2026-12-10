//! The events the backend emits to the UI: each one's name, and the payload
//! type that goes with it.
//!
//! Each payload type implements [`Event`] with its name set here, so the
//! bindings and [`emit`] both use these names rather than ones derived from
//! the type.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
use tauri_specta::{collect_events, Event, Events};

use crate::desktop::{ButtonLayoutChanged, FolderChanged, QuitAsked};
use crate::jobs::queue::{JobChanged, TagsMoved};
use crate::launch::{EditSyncDone, EditSyncFailed};
use crate::network::NetworkChanged;
use crate::search::SearchBatch;

/// A job's state changed: [`JobChanged`].
pub const JOB_CHANGED: &str = "job:changed";
/// A watched folder changed: [`FolderChanged`].
pub const WATCH_CHANGED: &str = "watch:changed";
/// A file opened from a remote was saved back to it: [`EditSyncDone`].
pub const EDIT_SYNC_DONE: &str = "edit-sync:done";
/// Saving a file opened from a remote back to it failed: [`EditSyncFailed`].
pub const EDIT_SYNC_FAILED: &str = "edit-sync:failed";
/// A batch of search results while a search runs: [`SearchBatch`].
pub const SEARCH_RESULTS: &str = "search:results";
/// The desktop's window-button layout changed: [`ButtonLayoutChanged`].
pub const BUTTON_LAYOUT_CHANGED: &str = "button-layout:changed";
/// The servers found on the network changed: [`NetworkChanged`].
pub const NETWORK_CHANGED: &str = "network:changed";
/// The window was closed with jobs running, and asks first: [`QuitAsked`].
pub const QUIT_ASKED: &str = "quit:asked";
/// Tags moved with the items a job moved: [`TagsMoved`].
pub const TAGS_MOVED: &str = "tags:moved";

impl Event for JobChanged {
    const NAME: &'static str = JOB_CHANGED;
}

impl Event for FolderChanged {
    const NAME: &'static str = WATCH_CHANGED;
}

impl Event for EditSyncDone {
    const NAME: &'static str = EDIT_SYNC_DONE;
}

impl Event for EditSyncFailed {
    const NAME: &'static str = EDIT_SYNC_FAILED;
}

impl Event for SearchBatch {
    const NAME: &'static str = SEARCH_RESULTS;
}

impl Event for ButtonLayoutChanged {
    const NAME: &'static str = BUTTON_LAYOUT_CHANGED;
}

impl Event for NetworkChanged {
    const NAME: &'static str = NETWORK_CHANGED;
}

impl Event for QuitAsked {
    const NAME: &'static str = QUIT_ASKED;
}

impl Event for TagsMoved {
    const NAME: &'static str = TAGS_MOVED;
}

/// Every event, for the bindings and for mounting at start.
pub fn all() -> Events {
    collect_events![
        JobChanged,
        FolderChanged,
        EditSyncDone,
        EditSyncFailed,
        SearchBatch,
        ButtonLayoutChanged,
        NetworkChanged,
        QuitAsked,
        TagsMoved,
    ]
}

/// Sends `event` to the UI under its name. Delivery is best-effort: an
/// event no window is listening for is simply dropped.
pub fn emit<E, R>(app: &AppHandle<R>, event: E)
where
    E: Event + Serialize + Clone,
    R: Runtime,
{
    let _ = app.emit(E::NAME, event);
}
