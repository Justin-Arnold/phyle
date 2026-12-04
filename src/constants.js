// Names Phyle uses in browser storage and for drag and drop. App-wide events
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
