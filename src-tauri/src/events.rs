//! The events the backend emits to the UI: each one's name, and the payload
//! type that goes with it.
//!
//! Each payload type implements [`Event`] with its name set here, so the
//! bindings and [`emit`] both use these names rather than ones derived from
//! the type.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};
use tauri_specta::{collect_events, Event, Events};

use crate::desktop::{ButtonLayoutChanged, FolderChanged, QuitAsked, ShowAsked};
use crate::jobs::queue::{JobChanged, JournalChanged, TagsMoved};
use crate::launch::{EditSyncDone, EditSyncFailed};
use crate::network::NetworkChanged;
use crate::remote::prompts::{RemotePrompt, RemotePromptClosed};
use crate::remote::{RemoteHealthChanged, RemotesChanged};
use crate::search::SearchBatch;

/// A job's state changed: [`JobChanged`].
pub const JOB_CHANGED: &str = "job:changed";
pub const JOURNAL_CHANGED: &str = "journal:changed";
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
/// Another app asked to show folders, waiting to be taken: [`ShowAsked`].
pub const SHOW_ASKED: &str = "show:asked";
/// Tags moved with the items a job moved: [`TagsMoved`].
pub const TAGS_MOVED: &str = "tags:moved";
/// A remote's connection health changed: [`RemoteHealthChanged`].
pub const REMOTE_HEALTH: &str = "remote:health";
/// A remote was added, edited or removed: [`RemotesChanged`].
pub const REMOTES_CHANGED: &str = "remotes:changed";
/// A server asks the person something at a login: [`RemotePrompt`].
pub const REMOTE_PROMPT: &str = "remote:prompt";
/// A server's questions were withdrawn: [`RemotePromptClosed`].
pub const REMOTE_PROMPT_CLOSED: &str = "remote:prompt-closed";

impl Event for JobChanged {
    const NAME: &'static str = JOB_CHANGED;
}

impl Event for JournalChanged {
    const NAME: &'static str = JOURNAL_CHANGED;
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

impl Event for ShowAsked {
    const NAME: &'static str = SHOW_ASKED;
}

impl Event for TagsMoved {
    const NAME: &'static str = TAGS_MOVED;
}

impl Event for RemoteHealthChanged {
    const NAME: &'static str = REMOTE_HEALTH;
}

impl Event for RemotesChanged {
    const NAME: &'static str = REMOTES_CHANGED;
}

impl Event for RemotePrompt {
    const NAME: &'static str = REMOTE_PROMPT;
}

impl Event for RemotePromptClosed {
    const NAME: &'static str = REMOTE_PROMPT_CLOSED;
}

/// Every event, for the bindings and for mounting at start.
pub fn all() -> Events {
    collect_events![
        JobChanged,
        JournalChanged,
        FolderChanged,
        EditSyncDone,
        EditSyncFailed,
        SearchBatch,
        ButtonLayoutChanged,
        NetworkChanged,
        QuitAsked,
        ShowAsked,
        TagsMoved,
        RemoteHealthChanged,
        RemotesChanged,
        RemotePrompt,
        RemotePromptClosed,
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
