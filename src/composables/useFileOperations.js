import { invoke } from '@tauri-apps/api/core';
import { useDialog } from './useDialog';
import { isArchivePath } from '../utils/archivePaths';
import { fewAtATime } from '../utils/fewAtATime';
import {
  buildFileOperationBatchError,
  buildFileOperationSubset,
  extractFileOperationBatch,
  isSafeSudoRetryFileOperationItem,
  mergeFileOperationSubsetBatch,
} from '../utils/fileOperationResults';

function hasTauriBridge() {
  return (
    typeof window !== 'undefined' &&
    window.__TAURI_INTERNALS__ &&
    typeof window.__TAURI_INTERNALS__.invoke === 'function'
  );
}

function bridgeUnavailableError() {
  return {
    code: 'tauri_bridge_unavailable',
    message: 'Local file access is available only in the Tauri desktop app. Start the app with npm run tauri dev, not npm run dev.',
  };
}

const REMOTE_PREVIEW_CACHE_TTL_MS = 60_000;
const REMOTE_PREVIEW_CACHE_MAX_ENTRIES = 32;
const REMOTE_MEDIA_PREVIEW_CACHE_MAX_BYTES = 8 * 1024 * 1024;
const DELETE_MODES = new Set(['trash', 'permanent']);
const remotePreviewCache = new Map();

function remotePreviewCacheKey(kind, path, maxBytes) {
  return `${kind}\0${maxBytes}\0${path}`;
}

function cachedRemotePreview(kind, path, maxBytes) {
  const key = remotePreviewCacheKey(kind, path, maxBytes);
  const entry = remotePreviewCache.get(key);

  if (!entry) {
    return null;
  }

  if (entry.expiresAt <= Date.now()) {
    remotePreviewCache.delete(key);
    return null;
  }

  remotePreviewCache.delete(key);
  remotePreviewCache.set(key, entry);
  return entry.value;
}

function cacheRemotePreview(kind, path, maxBytes, value, byteLength = 0) {
  if (byteLength > REMOTE_MEDIA_PREVIEW_CACHE_MAX_BYTES) {
    return;
  }

  const key = remotePreviewCacheKey(kind, path, maxBytes);
  remotePreviewCache.set(key, {
    value,
    expiresAt: Date.now() + REMOTE_PREVIEW_CACHE_TTL_MS,
  });

  while (remotePreviewCache.size > REMOTE_PREVIEW_CACHE_MAX_ENTRIES) {
    const oldestKey = remotePreviewCache.keys().next().value;
    remotePreviewCache.delete(oldestKey);
  }
}

export function clearRemotePreviewCache(pathPrefix = '') {
  const prefix = String(pathPrefix || '');

  if (!prefix) {
    remotePreviewCache.clear();
    return;
  }

  for (const key of remotePreviewCache.keys()) {
    if (key.endsWith(`\0${prefix}`)) {
      remotePreviewCache.delete(key);
    }
  }
}

function previewPayloadByteLength(payload) {
  if (!payload) {
    return 0;
  }

  if (payload instanceof ArrayBuffer) {
    return payload.byteLength;
  }

  if (ArrayBuffer.isView(payload)) {
    return payload.byteLength;
  }

  if (Array.isArray(payload)) {
    return payload.length;
  }

  if (typeof payload.text === 'string') {
    return new TextEncoder().encode(payload.text).byteLength;
  }

  return 0;
}

export function canUseLocalFileAssets() {
  return hasTauriBridge();
}

export function isRemotePath(path) {
  return String(path || '').startsWith('remote://');
}

// Remote files get their URLs a few at a time: a remote that isn't mounted
// here, such as an SFTP host reached with a key, downloads each file first,
// over a connection of its own.
const REMOTE_URLS_AT_ONCE = 4;
const remoteUrlTurn = fewAtATime(REMOTE_URLS_AT_ONCE);

// A URL the webview can load a file from, local or remote. It goes through the
// backend's token-protected loopback media server, so the webview itself gets
// no access to the filesystem.
export async function localFileAssetUrl(path) {
  if (!hasTauriBridge() || !path || isArchivePath(path)) {
    return '';
  }

  if (isRemotePath(path)) {
    return remoteUrlTurn(() => createMediaStreamUrl(path));
  }

  return createMediaStreamUrl(path);
}

const sudoActions = {
  folder_list: 'list this folder',
  entry_details: 'read this item',
  folder_create: 'create this folder',
  file_create: 'create this file',
  entry_chmod: 'change permissions on this item',
  entry_rename: 'rename this item',
  items_delete: 'delete the selected items',
  items_copy: 'copy the selected items',
  items_move: 'move the selected items',
  archive_create: 'create this archive',
  archive_extract: 'extract this archive',
};

function isPermissionError(error) {
  const code = String(error?.code || '');
  const message = String(error?.message || error || '');

  return code === 'denied' || /permission denied/i.test(message);
}

function isSudoRetryError(error) {
  const code = String(error?.code || '');

  return code === 'sudo_rejected' || code === 'sudo_needs_password';
}

function includesRemotePath(value) {
  if (!value) {
    return false;
  }

  if (typeof value === 'string') {
    return isRemotePath(value);
  }

  if (Array.isArray(value)) {
    return value.some((item) => includesRemotePath(item));
  }

  if (typeof value === 'object') {
    return Object.values(value).some((item) => includesRemotePath(item));
  }

  return false;
}

function operationPath(args = {}, error = null) {
  return error?.path || args.path || args.from || args.to || args.paths?.[0] || args.items?.[0]?.from || '';
}

function normalizeDeleteMode(mode) {
  return DELETE_MODES.has(mode) ? mode : 'trash';
}

async function promptSudoPassword(command, args, error, retry = false) {
  const dialog = useDialog();
  const action = sudoActions[command] || 'complete this operation';
  const path = operationPath(args, error);

  return dialog.prompt({
    title: retry ? 'Sudo Authentication Failed' : 'Administrator Privileges Required',
    message: retry
      ? 'The sudo password was not accepted. Enter it again to retry.'
      : `Phyle needs administrator privileges to ${action}.`,
    detail: path ? `Path: ${path}` : '',
    inputLabel: 'Sudo password',
    inputType: 'password',
    inputRequired: true,
    confirmLabel: 'Authenticate',
    cancelLabel: 'Cancel',
    variant: retry ? 'warning' : 'default',
  });
}

async function retryCommandWithSudo(command, args, originalError) {
  let lastError = originalError;

  for (let attempt = 0; attempt < 2; attempt += 1) {
    const password = await promptSudoPassword(command, args, lastError, attempt > 0);

    if (password === null) {
      throw lastError;
    }

    try {
      return await invoke(command, {
        ...args,
        sudoPassword: password,
      });
    } catch (error) {
      lastError = error;

      if (!isSudoRetryError(error)) {
        throw error;
      }
    }
  }

  throw lastError;
}

async function invokeCommand(command, args = {}, options = {}) {
  if (!hasTauriBridge()) {
    throw bridgeUnavailableError();
  }

  try {
    return await invoke(command, args);
  } catch (error) {
    if (
      options.sudo !== true ||
      args.sudoPassword ||
      includesRemotePath(args) ||
      !isPermissionError(error)
    ) {
      throw error;
    }

    return retryCommandWithSudo(command, args, error);
  }
}

function batchItemHasError(item, code) {
  return Array.isArray(item?.errors) && item.errors.some((error) => error?.code === code);
}

function isLocalBatchInput(command, input) {
  if (command === 'items_delete') {
    return typeof input === 'string' && !isRemotePath(input) && !isArchivePath(input);
  }

  return Boolean(input)
    && !isRemotePath(input.from)
    && !isRemotePath(input.to)
    && !isArchivePath(input.from)
    && !isArchivePath(input.to);
}

function batchInputKey(command) {
  return command === 'items_delete' ? 'paths' : 'items';
}

function permissionSubset(batch, inputs, command) {
  return buildFileOperationSubset(batch, inputs, (result, input) => (
    isSafeSudoRetryFileOperationItem(command, result)
    && isLocalBatchInput(command, input)
  ));
}

function sudoAuthSubset(batch, inputs, command) {
  return buildFileOperationSubset(batch, inputs, (result, input) => (
    result?.affected === false
    && result.status === 'failed'
    && (batchItemHasError(result, 'sudo_rejected') || batchItemHasError(result, 'sudo_needs_password'))
    && isLocalBatchInput(command, input)
  ));
}

function firstBatchItemError(results = []) {
  return results.flatMap((result) => result?.errors || [])[0] || null;
}

async function invokeBatchAttempt(command, args) {
  try {
    return await invoke(command, args);
  } catch (error) {
    const batch = extractFileOperationBatch(error);

    if (!batch) {
      throw error;
    }

    return batch;
  }
}

async function retryBatchWithSudo(command, args, initialBatch, initialSubset) {
  const inputKey = batchInputKey(command);
  const originalInputs = Array.isArray(args[inputKey]) ? args[inputKey] : [];
  let mergedBatch = initialBatch;
  let subset = initialSubset;
  let lastError = firstBatchItemError(subset.results);

  for (let attempt = 0; attempt < 2 && subset.items.length > 0; attempt += 1) {
    const password = await promptSudoPassword(command, args, lastError, attempt > 0);

    if (password === null) {
      throw buildFileOperationBatchError(mergedBatch);
    }

    const subsetBatch = await invokeBatchAttempt(command, {
      ...args,
      [inputKey]: subset.items,
      sudoPassword: password,
    });
    mergedBatch = mergeFileOperationSubsetBatch(
      mergedBatch,
      subsetBatch,
      subset.originalIndices,
    );

    if (mergedBatch.cancelled) {
      throw buildFileOperationBatchError(mergedBatch);
    }

    subset = sudoAuthSubset(mergedBatch, originalInputs, command);
    lastError = firstBatchItemError(subset.results);
  }

  return mergedBatch;
}

async function invokeFileBatchCommand(command, args = {}, options = {}) {
  if (!hasTauriBridge()) {
    throw bridgeUnavailableError();
  }

  let batch = await invokeBatchAttempt(command, args);

  if (batch.cancelled) {
    throw buildFileOperationBatchError(batch);
  }

  if (options.sudo === true && !args.sudoPassword) {
    const inputKey = batchInputKey(command);
    const inputs = Array.isArray(args[inputKey]) ? args[inputKey] : [];
    const subset = permissionSubset(batch, inputs, command);

    if (subset.items.length > 0) {
      batch = await retryBatchWithSudo(command, args, batch, subset);
    }
  }

  if (batch.items.some((item) => item.status !== 'completed')) {
    throw buildFileOperationBatchError(batch);
  }

  return batch;
}

export async function listDirectory(path) {
  return invokeCommand('folder_list', { path }, { sudo: true });
}

export async function unifiedSearch(root, query, options = {}, jobId = null) {
  return invokeCommand('search_run', { root, query, options, jobId });
}

export async function getFileMetadata(path) {
  return invokeCommand('entry_details', { path }, { sudo: true });
}

export async function getGitFileInfo(path) {
  return invokeCommand('git_info', { path });
}

export async function compareFileChecksums(leftPath, rightPath) {
  return invokeCommand('checksum_compare', { leftPath, rightPath });
}

export async function computeFileChecksum(path) {
  return invokeCommand('checksum_file', { path });
}

export async function compareDirectories(left, right, options = {}) {
  return invokeCommand('folders_compare', { left, right, options });
}

export async function readTextPreview(path, maxBytes = 96 * 1024) {
  if (isRemotePath(path)) {
    const cached = cachedRemotePreview('text', path, maxBytes);

    if (cached) {
      return cached;
    }

    const preview = await invokeCommand('preview_text', { path, maxBytes });
    cacheRemotePreview('text', path, maxBytes, preview, previewPayloadByteLength(preview));
    return preview;
  }

  return invokeCommand('preview_text', { path, maxBytes });
}

export async function readMediaPreview(path, maxBytes = 128 * 1024 * 1024) {
  if (isRemotePath(path)) {
    const cached = cachedRemotePreview('media', path, maxBytes);

    if (cached) {
      return cached;
    }

    const preview = await invokeCommand('preview_bytes', { path, maxBytes });
    cacheRemotePreview('media', path, maxBytes, preview, previewPayloadByteLength(preview));
    return preview;
  }

  return invokeCommand('preview_bytes', { path, maxBytes });
}

export async function createMediaStreamUrl(path) {
  if (!hasTauriBridge() || !path || isArchivePath(path)) {
    return '';
  }

  return invokeCommand('preview_stream_url', { path });
}

export async function getHomeDirectory() {
  return invokeCommand('folder_home');
}

export async function listVolumes() {
  return invokeCommand('drives_list');
}

export async function watchActiveDirectories(paths) {
  return invokeCommand('watch_folders', { paths });
}

export async function mountVolume(devicePath) {
  return invokeCommand('drive_mount', { devicePath });
}

export async function unlockVolume(devicePath, password) {
  return invokeCommand('drive_unlock', { devicePath, password });
}

export async function ejectVolume(devicePath) {
  return invokeCommand('drive_eject', { devicePath });
}

export async function areSameVolume(paths, targetDirectory) {
  return invokeCommand('paths_same_device', { paths, targetDirectory });
}

export async function writeSystemFileClipboard(mode, paths) {
  return invokeCommand('clipboard_put_files', { payload: { mode, paths } });
}

export async function readSystemFileClipboard() {
  return invokeCommand('clipboard_get_files');
}

export async function addRemoteVolume(config) {
  return invokeCommand('remote_save', { config });
}

export async function removeRemoteVolume(id) {
  return invokeCommand('remote_delete', { id });
}

export async function checkRemoteVolume(id) {
  return invokeCommand('remote_test', { id });
}

export async function setActiveRemoteVolumes(ids) {
  return invokeCommand('remote_set_open', { ids });
}

export async function listFavorites() {
  return invokeCommand('favorites_list');
}

export async function listFavoriteGroups() {
  return invokeCommand('groups_list');
}

export async function addFavoriteGroup(name) {
  return invokeCommand('group_add', { name });
}

export async function removeFavoriteGroup(id) {
  return invokeCommand('group_remove', { id });
}

export async function addFavorite(favorite) {
  return invokeCommand('favorite_add', { favorite });
}

export async function removeFavorite(id) {
  return invokeCommand('favorite_remove', { id });
}

export async function moveFavorite(id, targetIndex, targetGroupId = null) {
  return invokeCommand('favorite_move', { id, targetIndex, targetGroupId });
}

export async function getAppSettings() {
  return invokeCommand('settings_load');
}

export async function saveAppSettings(settings) {
  return invokeCommand('settings_save', { settings });
}

export async function listOperationJournalEntries() {
  return invokeCommand('journal_list');
}

export async function upsertOperationJournalEntry(entry) {
  return invokeCommand('journal_put', { entry });
}

export async function clearFinishedOperationJournalEntries() {
  return invokeCommand('journal_prune');
}

export async function createFolder(path) {
  return invokeCommand('folder_create', { path }, { sudo: true });
}

export async function createFile(path) {
  return invokeCommand('file_create', { path }, { sudo: true });
}

export async function setPermissions(path, mode, recursive = false) {
  return invokeCommand('entry_chmod', { path, mode, recursive }, { sudo: true });
}

export async function renameItem(from, to) {
  return invokeCommand('entry_rename', { from, to }, { sudo: true });
}

export async function deleteItems(paths, deleteMode = 'trash') {
  const mode = normalizeDeleteMode(deleteMode);

  return invokeFileBatchCommand(
    'items_delete',
    { paths, deleteMode: mode },
    { sudo: mode === 'permanent' },
  );
}

export async function restoreFromTrash(paths) {
  return invokeCommand('items_restore', { paths });
}

export async function listFileTags() {
  return invokeCommand('tags_list');
}

export async function setFileTags(paths, color) {
  return invokeCommand('tags_set', { paths, color: color || null });
}

export async function moveFileTags(moves) {
  return invokeCommand('tags_move', { moves });
}

export async function listRecentLocations() {
  return invokeCommand('recents_list');
}

export async function recordRecentLocation(path, name) {
  return invokeCommand('recents_push', { path, name });
}

export async function removeRecentLocation(path) {
  return invokeCommand('recents_remove', { path });
}

export async function clearRecentLocations() {
  return invokeCommand('recents_clear');
}

export async function copyItems(items, jobId = null, maxConcurrency = null) {
  return invokeFileBatchCommand('items_copy', { items, jobId, maxConcurrency }, { sudo: true });
}

export async function moveItems(items, jobId = null, maxConcurrency = null) {
  return invokeFileBatchCommand('items_move', { items, jobId, maxConcurrency }, { sudo: true });
}

export async function archiveItems(paths, destination, options = {}, overwrite = false, jobId = null) {
  return invokeCommand(
    'archive_create',
    { paths, destination, options, overwrite, jobId },
    { sudo: true },
  );
}

export async function unarchiveItems(paths, destinationDirectory, jobId = null) {
  return invokeCommand('archive_extract', { paths, destinationDirectory, jobId }, { sudo: true });
}

export async function measureItemsSize(paths, jobId = null) {
  return invokeCommand('items_measure', { paths, jobId });
}

export async function cancelFileOperation(jobId) {
  return invokeCommand('job_cancel', { jobId });
}

export async function pauseFileOperation(jobId) {
  return invokeCommand('job_pause', { jobId });
}

export async function resumeFileOperation(jobId) {
  return invokeCommand('job_resume', { jobId });
}

export async function openWithDefaultApp(path) {
  return invokeCommand('launch_default', { path });
}

export async function listOpenWithApps(path) {
  return invokeCommand('launch_choices', { path });
}

export async function editFile(path, editorCommand = '') {
  return invokeCommand('launch_editor', { path, editorCommand: editorCommand || null });
}

export async function openWithApp(path, appId, remember = false) {
  return invokeCommand('launch_with', { path, appId, remember });
}

export async function runCustomTool(command, paths, cwd = '') {
  return invokeCommand('launch_tool', { command, paths, cwd: cwd || null });
}

export async function revealInFileManager(path) {
  return invokeCommand('launch_reveal', { path });
}

// Opens the user's terminal in a local folder. `command` is the terminal
// command from settings, with {dir} for the folder; blank tries the defaults.
export async function openTerminal(dir, command = '') {
  return invokeCommand('launch_terminal', { dir, command: command || null });
}

export function useFileOperations() {
  return {
    canUseLocalFileAssets,
    archiveItems,
    areSameVolume,
    cancelFileOperation,
    createMediaStreamUrl,
    compareFileChecksums,
    computeFileChecksum,
    compareDirectories,
    copyItems,
    createFolder,
    createFile,
    deleteItems,
    editFile,
    getFileMetadata,
    getGitFileInfo,
    getHomeDirectory,
    addFavorite,
    addFavoriteGroup,
    addRemoteVolume,
    checkRemoteVolume,
    isRemotePath,
    listFavoriteGroups,
    listFavorites,
    listDirectory,
    unifiedSearch,
    listOpenWithApps,
    openTerminal,
    listVolumes,
    localFileAssetUrl,
    measureItemsSize,
    mountVolume,
    unlockVolume,
    ejectVolume,
    watchActiveDirectories,
    moveFavorite,
    moveItems,
    openWithApp,
    openWithDefaultApp,
    pauseFileOperation,
    runCustomTool,
    removeFavorite,
    removeFavoriteGroup,
    removeRemoteVolume,
    renameItem,
    readTextPreview,
    readSystemFileClipboard,
    resumeFileOperation,
    revealInFileManager,
    unarchiveItems,
    writeSystemFileClipboard,
  };
}
