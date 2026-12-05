// Names Phyle uses in browser storage, for drag and drop, and for the events
// the backend emits (src-tauri/src/events.rs). App-wide events inside the UI
// are in utils/appEvents.js.

export const STORAGE_KEYS = Object.freeze({
  settings: 'phyle.settings',
  fileClipboard: 'phyle.fileClipboard',
});

export const DRAG_MIME = Object.freeze({
  files: 'application/x-phyle-files',
  tab: 'application/x-phyle-tab',
  favorite: 'application/x-phyle-favorite',
});

export const EVENTS = Object.freeze({
  jobProgress: 'job:progress',
  watchChanged: 'watch:changed',
  editSyncDone: 'edit-sync:done',
  editSyncFailed: 'edit-sync:failed',
  searchResults: 'search:results',
});
