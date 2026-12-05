//! Names of the events the backend emits to the UI. `src/constants.js`
//! (`EVENTS`) holds the same names.

/// A job's progress: [`crate::jobs::JobProgress`].
pub const JOB_PROGRESS: &str = "job:progress";
/// A watched folder changed: `{ path }`.
pub const WATCH_CHANGED: &str = "watch:changed";
/// A file opened from a remote was saved back to it: `{ path, localPath, message }`.
pub const EDIT_SYNC_DONE: &str = "edit-sync:done";
/// Saving a file opened from a remote back to it failed: `{ path, localPath, message }`.
pub const EDIT_SYNC_FAILED: &str = "edit-sync:failed";
/// A batch of search results while a search runs.
pub const SEARCH_RESULTS: &str = "search:results";
