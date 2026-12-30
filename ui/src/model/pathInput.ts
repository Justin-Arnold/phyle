// Reading a path typed into the path bar. The bar takes:
//
// - an absolute path, tidied as `paths.ts` tidies local paths;
// - `~` or `~/…`, for the home folder;
// - an `archive://` or `remote://` location;
// - a `file://` URL, decoded to a plain path;
// - a relative path, which starts from the folder the pane shows.

import { childPath, formatLocation, nameOf, parentOf, parseLocation } from './paths';

/** A typed path read: the location to open, or why there is none. */
export type TypedPath =
  | { readonly ok: true; readonly path: string }
  | { readonly ok: false; readonly reason: string };

export interface TypedPathContext {
  /** The home folder, an absolute local path, which `~` stands for. */
  readonly home: string;
  /** The folder a relative path starts from, as a location string. */
  readonly current: string;
}

/** A URL scheme and its `://`, such as `smb://`. */
const SCHEME = /^([A-Za-z][A-Za-z0-9+.-]*):\/\//;
/** `file:/path`, `file:///path` and `file://host/path`, in any case. */
const FILE_URL = /^file:\//i;
const FILE_PREFIX = 'file:';

const NUL_REASON = 'A path can’t contain a NUL character.';

/**
 * Reads what was typed into the path bar as a location string, tidied the
 * way `paths.ts` writes locations. Keep trailing spaces on absolute and home-relative names.
 */
export function typedPath(text: string, { home, current }: TypedPathContext): TypedPath {
  const typed = text.startsWith('/') || text.startsWith('~/') ? text : text.trim();
  if (typed === '') {
    return refuse('Type a path.');
  }
  if (typed.includes('\0')) {
    return refuse(NUL_REASON);
  }

  if (FILE_URL.test(typed)) {
    return fileUrl(typed.slice(FILE_PREFIX.length));
  }

  const scheme = SCHEME.exec(typed)?.[1]?.toLowerCase();
  if (scheme !== undefined) {
    return schemed(scheme, typed.slice(scheme.length + '://'.length));
  }

  if (typed === '~' || typed.startsWith('~/')) {
    const location = parseLocation(typed, home);
    return location ? accept(formatLocation(location)) : refuse('Your home folder isn’t known.');
  }

  // `~alice` would mean another user's home in a shell.
  if (typed.startsWith('~')) {
    return refuse('Only ~ alone stands for a home; type the full path.');
  }

  if (typed.startsWith('/')) {
    return local(typed);
  }

  return relative(typed, current, home);
}

/** An `archive://` or `remote://` location, or a scheme Phyle doesn't open. */
function schemed(scheme: string, rest: string): TypedPath {
  if (scheme !== 'archive' && scheme !== 'remote') {
    return refuse(`Phyle can’t open ${scheme}:// addresses.`);
  }

  const location = parseLocation(`${scheme}://${rest}`);
  if (location !== null) {
    return accept(formatLocation(location));
  }
  return refuse(
    scheme === 'archive'
      ? 'An archive path looks like archive:///folder/file.zip!/inside.'
      : 'A remote path looks like remote://name/folder.',
  );
}

/** A `file:` URL after its scheme: `/path`, `///path` or `//host/path`. */
function fileUrl(rest: string): TypedPath {
  let path = rest;
  if (rest.startsWith('//')) {
    const slash = rest.indexOf('/', 2);
    const host = slash === -1 ? rest.slice(2) : rest.slice(2, slash);
    if (host !== '' && host.toLowerCase() !== 'localhost') {
      return refuse('Phyle opens file:// URLs only on this computer.');
    }
    if (slash === -1) {
      return refuse('That file:// URL has no path.');
    }
    path = rest.slice(slash);
  }

  let decoded: string;
  try {
    decoded = decodeURIComponent(path);
  } catch {
    return refuse('That file:// URL has a broken % escape.');
  }
  return decoded.includes('\0') ? refuse(NUL_REASON) : local(decoded);
}

/** An absolute local path, tidied. */
function local(path: string): TypedPath {
  const location = parseLocation(path);
  return location?.kind === 'local' ? accept(location.path) : refuse('That isn’t a path Phyle can read.');
}

/** A path that starts from `current`, one part at a time. */
function relative(typed: string, current: string, home: string): TypedPath {
  const start = parseLocation(current, home);
  if (start === null) {
    return refuse('The current folder isn’t known; type a full path.');
  }

  let folder = formatLocation(start);
  for (const part of typed.split('/')) {
    if (part === '' || part === '.') {
      continue;
    }
    const next = part === '..' ? parentOf(folder) : childPath(folder, part);
    if (next === null) {
      return refuse(part === '..' ? `There’s no folder above “${nameOf(folder)}”.` : `“${part}” can’t be a name.`);
    }
    folder = next;
  }
  return accept(folder);
}

function accept(path: string): TypedPath {
  return { ok: true, path };
}

function refuse(reason: string): TypedPath {
  return { ok: false, reason };
}
