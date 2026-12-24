// Phyle's three kinds of location, read from and written to the strings the
// backend uses:
//
// - local paths: absolute POSIX paths such as `/home/justin/Downloads`;
// - archive entries: `archive://<percent-encoded archive file>!/<inner path>`
//   (see `src-tauri/src/archive/uri.rs`);
// - remote entries: `remote://<remote id>/<path>` (see `RemotePath::parse` in
//   `src-tauri/src/remote/mod.rs`).

/**
 * The name the remote with an id shows as. The drives store installs one
 * that follows the saved remotes, reactively, so whatever shows a remote's
 * name follows a rename; until then a remote shows as its id.
 */
let remoteName: (id: string) => string = (id) => id;

/** Has remotes show as `name` gives their names: see `remoteName`. */
export function nameRemotesWith(name: (id: string) => string): void {
  remoteName = name;
}

/** A location, read into its parts. Every field is already tidied. */
export type Location =
  | {
      readonly kind: 'local';
      /** An absolute path with no trailing slash, `.` or `..` parts; `/` for the root. */
      readonly path: string;
    }
  | {
      readonly kind: 'archive';
      /** The archive file's local path, tidied like a local path. */
      readonly file: string;
      /** The path inside the archive, `/`-separated with no leading slash; empty at its root. */
      readonly inner: string;
    }
  | {
      readonly kind: 'remote';
      readonly remoteId: string;
      /** The path on the remote with no leading or trailing slash; empty at its root. */
      readonly path: string;
    };

/** One step of a breadcrumb trail. */
export interface Crumb {
  readonly label: string;
  /** Where the crumb leads, as a location string. */
  readonly path: string;
}

const ARCHIVE_SCHEME = 'archive://';
const ARCHIVE_SEPARATOR = '!/';
const REMOTE_SCHEME = 'remote://';
const ROOT = '/';
/** The first crumb inside home is the home folder's own name; this is for a home with none. */
const HOME_LABEL = 'Home';

const encoder = new TextEncoder();
const HEX_DIGITS = '0123456789ABCDEF';

/**
 * Reads a location string. `~` and `~/…` mean `home` when it is given.
 * Returns null for anything that is no location: a relative path, `~` with
 * no home, an archive URI with a bad `%` escape, a blank or relative file
 * part or a `..` inside, or a remote URI with no id.
 */
export function parseLocation(path: string, home?: string): Location | null {
  if (path.startsWith(ARCHIVE_SCHEME)) {
    return parseArchive(path.slice(ARCHIVE_SCHEME.length));
  }

  if (path.startsWith(REMOTE_SCHEME)) {
    return parseRemote(path.slice(REMOTE_SCHEME.length));
  }

  const expanded = expandHome(path, home);
  if (expanded === null || !expanded.startsWith(ROOT)) {
    return null;
  }

  return { kind: 'local', path: tidyLocal(expanded) };
}

/**
 * A saved location as the panes show it, with `~` expanded and the path
 * tidied, so a favourite saved as `~/Downloads` matches the folder a pane is
 * in. The path itself when it can't be read, as `~` is before home is known.
 */
export function fullLocation(path: string, home: string): string {
  const location = parseLocation(path, home || undefined);
  return location === null ? path : formatLocation(location);
}

/** Writes a location as the string the backend reads. The inverse of `parseLocation`. */
export function formatLocation(location: Location): string {
  switch (location.kind) {
    case 'local':
      return tidyLocal(location.path);
    case 'archive':
      // Like the backend, an inner path that climbs out with `..` is written
      // as it is, which `parseLocation` refuses, never as the archive's root.
      return `${ARCHIVE_SCHEME}${percentEncode(tidyLocal(location.file))}${ARCHIVE_SEPARATOR}${tidyInner(location.inner) ?? location.inner}`;
    case 'remote':
      return `${REMOTE_SCHEME}${location.remoteId}/${trimRemotePath(location.path)}`;
  }
}

/**
 * The folder holding `path`. At an archive's root that is the local folder
 * holding the archive file. Null at `/`, at a remote's root, and for a string
 * that is no location.
 */
export function parentOf(path: string): string | null {
  const location = parseLocation(path);
  if (location === null) {
    return null;
  }

  switch (location.kind) {
    case 'local':
      return location.path === ROOT ? null : localParent(location.path);
    case 'archive':
      if (location.inner === '') {
        return localParent(location.file);
      }
      return formatLocation({ ...location, inner: dropLastPart(location.inner) });
    case 'remote':
      if (location.path === '') {
        return null;
      }
      return formatLocation({ ...location, path: dropLastPart(location.path) });
  }
}

/**
 * The path of the item called `name` inside `folder`. Null when `folder` is
 * no location or `name` is not a single plain name (empty, `.`, `..`, or
 * holding a `/` or a NUL).
 */
export function childPath(folder: string, name: string): string | null {
  const location = parseLocation(folder);
  if (location === null || !isPlainName(name)) {
    return null;
  }

  switch (location.kind) {
    case 'local':
      return location.path === ROOT ? `${ROOT}${name}` : `${location.path}/${name}`;
    case 'archive':
      return formatLocation({ ...location, inner: joinParts(location.inner, name) });
    case 'remote':
      return formatLocation({ ...location, path: joinParts(location.path, name) });
  }
}

/**
 * The last part of a path: the item's own name. `/` for the local root, the
 * archive file's name at an archive's root, and the remote id at a remote's
 * root. A string that is no location gives its last non-empty part.
 */
export function nameOf(path: string): string {
  const location = parseLocation(path);
  if (location === null) {
    return lastPart(path) || path;
  }

  switch (location.kind) {
    case 'local':
      return location.path === ROOT ? ROOT : lastPart(location.path);
    case 'archive':
      return lastPart(location.inner === '' ? location.file : location.inner);
    case 'remote':
      return location.path === '' ? remoteName(location.remoteId) : lastPart(location.path);
  }
}

/** The initial and reset label of a shortcut, without opening its target. */
export function shortcutName(path: string, home: string): string {
  const location = fullLocation(path, home);
  if (path === '~' || (location !== ROOT && home && location === home)) {
    return HOME_LABEL;
  }
  return nameOf(location) || path;
}

/**
 * True when `path` is `folder` or lies somewhere inside it, comparing whole
 * names, so `/a/bc` is not inside `/a/b`. An archive entry lies inside every
 * local folder that holds the archive file, and inside the archive file's own
 * path.
 */
export function isSameOrInside(path: string, folder: string): boolean {
  const location = parseLocation(path);
  const container = parseLocation(folder);
  if (location === null || container === null) {
    return false;
  }

  switch (container.kind) {
    case 'local':
      if (location.kind === 'local') {
        return isInsideLocal(location.path, container.path);
      }
      return location.kind === 'archive' && isInsideLocal(location.file, container.path);
    case 'archive':
      return (
        location.kind === 'archive' &&
        location.file === container.file &&
        isInsideRelative(location.inner, container.inner)
      );
    case 'remote':
      return (
        location.kind === 'remote' &&
        location.remoteId === container.remoteId &&
        isInsideRelative(location.path, container.path)
      );
  }
}

/**
 * A name's extension, lowercase and without the dot. Leading dots mark hidden
 * files rather than an extension, so `.bashrc` has none; `archive.tar.gz`
 * gives `gz`; a name ending in a dot has none. Returns `''` when there is none.
 */
export function extensionOf(name: string): string {
  let firstKept = 0;
  while (name[firstKept] === '.') {
    firstKept += 1;
  }

  const dot = name.lastIndexOf('.');
  if (dot < firstKept || dot === name.length - 1) {
    return '';
  }

  return name.slice(dot + 1).toLowerCase();
}

/**
 * The crumbs from the root down to `path`. Local paths start at `/`, or at a
 * "Home" crumb when they lie in `home`. Archive entries show the archive
 * file's crumbs, whose last one opens the archive's root, then the inner
 * folders. Remote paths start with a crumb named for the remote id. A string
 * that is no location gives no crumbs.
 */
export function breadcrumbs(path: string, home: string): Crumb[] {
  const location = parseLocation(path, home);
  if (location === null) {
    return [];
  }

  const homeLocation = parseLocation(home);
  const homePath = homeLocation?.kind === 'local' ? homeLocation.path : null;

  switch (location.kind) {
    case 'local':
      return localCrumbs(location.path, homePath);
    case 'archive': {
      const fileCrumbs = localCrumbs(location.file, homePath);
      const archiveRoot = formatLocation({ ...location, inner: '' });
      fileCrumbs[fileCrumbs.length - 1] = { label: lastPart(location.file), path: archiveRoot };
      const innerCrumbs = relativeCrumbs(location.inner, (inner) => formatLocation({ ...location, inner }));
      return [...fileCrumbs, ...innerCrumbs];
    }
    case 'remote': {
      const rootCrumb = { label: remoteName(location.remoteId), path: formatLocation({ ...location, path: '' }) };
      const pathCrumbs = relativeCrumbs(location.path, (inner) => formatLocation({ ...location, path: inner }));
      return [rootCrumb, ...pathCrumbs];
    }
  }
}

/** Replaces a leading `~` with `home`. Null when the path needs a home and has none. */
function expandHome(path: string, home: string | undefined): string | null {
  if (path !== '~' && !path.startsWith('~/')) {
    return path;
  }
  if (home === undefined || !home.startsWith(ROOT)) {
    return null;
  }
  return `${home}/${path.slice(1)}`;
}

/** Collapses repeated slashes, drops a trailing slash and `.` parts, and resolves `..` by name. */
function tidyLocal(path: string): string {
  const parts: string[] = [];
  for (const part of path.split('/')) {
    if (part === '' || part === '.') {
      continue;
    }
    if (part === '..') {
      parts.pop();
    } else {
      parts.push(part);
    }
  }
  return ROOT + parts.join('/');
}

/** The folder holding a tidied local path. */
function localParent(path: string): string {
  const slash = path.lastIndexOf('/');
  return slash <= 0 ? ROOT : path.slice(0, slash);
}

function isInsideLocal(path: string, folder: string): boolean {
  if (folder === ROOT) {
    return true;
  }
  return path === folder || path.startsWith(`${folder}/`);
}

/** Like `isInsideLocal`, for paths with no leading slash where `''` is the root. */
function isInsideRelative(path: string, folder: string): boolean {
  if (folder === '') {
    return true;
  }
  return path === folder || path.startsWith(`${folder}/`);
}

function parseArchive(rest: string): Location | null {
  const separator = rest.indexOf(ARCHIVE_SEPARATOR);
  if (separator === -1) {
    return null;
  }

  const file = percentDecode(rest.slice(0, separator));
  const inner = tidyInner(rest.slice(separator + ARCHIVE_SEPARATOR.length));
  if (file === null || inner === null || file.trim() === '' || !file.startsWith(ROOT)) {
    return null;
  }

  // An archive file is a file, so it can't be the root folder.
  const tidyFile = tidyLocal(file);
  if (tidyFile === ROOT) {
    return null;
  }

  return { kind: 'archive', file: tidyFile, inner };
}

/**
 * Tidies a path inside an archive as the backend does: backslashes become
 * slashes, each part is trimmed, empty and `.` parts are dropped. A `..` part
 * gives null.
 */
function tidyInner(inner: string): string | null {
  const parts: string[] = [];
  for (const rawPart of inner.replaceAll('\\', '/').split('/')) {
    const part = rawPart.trim();
    if (part === '..') {
      return null;
    }
    if (part !== '' && part !== '.') {
      parts.push(part);
    }
  }
  return parts.join('/');
}

function parseRemote(rest: string): Location | null {
  const slash = rest.indexOf('/');
  const remoteId = slash === -1 ? rest : rest.slice(0, slash);
  const path = slash === -1 ? '' : rest.slice(slash + 1);
  if (remoteId === '') {
    return null;
  }
  return { kind: 'remote', remoteId, path: trimRemotePath(path) };
}

/** Trim only slashes, as RemoteRef does. Spaces can be part of the filename. */
function trimRemotePath(path: string): string {
  let start = 0;
  let end = path.length;
  while (start < end && path[start] === '/') {
    start += 1;
  }
  while (end > start && path[end - 1] === '/') {
    end -= 1;
  }
  return path.slice(start, end);
}

/** Escapes every UTF-8 byte except `A–Z a–z 0–9 - _ . ~ /` as `%XX`. */
function percentEncode(text: string): string {
  let encoded = '';
  for (const byte of encoder.encode(text)) {
    encoded += isPlainByte(byte)
      ? String.fromCharCode(byte)
      : `%${HEX_DIGITS[byte >> 4]}${HEX_DIGITS[byte & 0x0f]}`;
  }
  return encoded;
}

function isPlainByte(byte: number): boolean {
  return (
    (byte >= 0x30 && byte <= 0x39) || // 0-9
    (byte >= 0x41 && byte <= 0x5a) || // A-Z
    (byte >= 0x61 && byte <= 0x7a) || // a-z
    byte === 0x2d || // -
    byte === 0x5f || // _
    byte === 0x2e || // .
    byte === 0x7e || // ~
    byte === 0x2f // /
  );
}

/** Decodes `%XX` escapes. A `%` without two hex digits after it, or bytes that aren't UTF-8, give null. */
function percentDecode(text: string): string | null {
  for (let percent = text.indexOf('%'); percent !== -1; percent = text.indexOf('%', percent + 1)) {
    if (!isHexDigit(text.charCodeAt(percent + 1)) || !isHexDigit(text.charCodeAt(percent + 2))) {
      return null;
    }
  }

  try {
    return decodeURIComponent(text);
  } catch {
    return null;
  }
}

function isHexDigit(code: number): boolean {
  return (
    (code >= 0x30 && code <= 0x39) || // 0-9
    (code >= 0x41 && code <= 0x46) || // A-F
    (code >= 0x61 && code <= 0x66) // a-f
  );
}

/** True for a single name that can sit inside a folder. */
function isPlainName(name: string): boolean {
  return name !== '' && name !== '.' && name !== '..' && !name.includes('/') && !name.includes('\0');
}

/** The same relative folder under a second root. Archive contents never follow. */
export function matchingFolder(path: string, from: string, to: string): string | null {
  const source = parseLocation(path);
  const root = parseLocation(from);
  const target = parseLocation(to);
  if (!source || !root || !target || source.kind === 'archive' || root.kind === 'archive' || target.kind === 'archive'
    || !isSameOrInside(path, from)) {
    return null;
  }
  const relative = source.path.slice(root.path.length).replace(/^\//, '');
  if (!relative) {
    return formatLocation(target);
  }
  // Remote paths are less restrictive than local ones. Never let a remote
  // component such as ".." climb out of the other pane's root.
  if (!relative.split('/').every(isPlainName)) {
    return null;
  }
  return formatLocation({ ...target, path: `${target.path}/${relative}` });
}

/** The last non-empty `/`-separated part of a path. */
function lastPart(path: string): string {
  const parts = path.split('/');
  for (let index = parts.length - 1; index >= 0; index -= 1) {
    const part = parts[index];
    if (part !== undefined && part !== '') {
      return part;
    }
  }
  return '';
}

/** A slash-separated relative path without its last part; `''` when it has one part. */
function dropLastPart(path: string): string {
  const slash = path.lastIndexOf('/');
  return slash === -1 ? '' : path.slice(0, slash);
}

function joinParts(path: string, name: string): string {
  return path === '' ? name : `${path}/${name}`;
}

function localCrumbs(path: string, home: string | null): Crumb[] {
  const underHome = home !== null && isInsideLocal(path, home);
  const base = underHome ? home : ROOT;
  const crumbs: Crumb[] = [{ label: underHome ? lastPart(home) || HOME_LABEL : ROOT, path: base }];

  const rest = path.slice(base.length);
  let current = base;
  for (const part of rest.split('/')) {
    if (part === '') {
      continue;
    }
    current = current === ROOT ? `${ROOT}${part}` : `${current}/${part}`;
    crumbs.push({ label: part, path: current });
  }
  return crumbs;
}

/**
 * Crumbs for each non-empty part of a relative path. `pathFor` turns the path
 * up to and including that part into the crumb's location string.
 */
function relativeCrumbs(path: string, pathFor: (prefix: string) => string): Crumb[] {
  if (path === '') {
    return [];
  }

  const crumbs: Crumb[] = [];
  let prefix = '';
  path.split('/').forEach((part, index) => {
    prefix = index === 0 ? part : `${prefix}/${part}`;
    if (part !== '') {
      crumbs.push({ label: part, path: pathFor(prefix) });
    }
  });
  return crumbs;
}
