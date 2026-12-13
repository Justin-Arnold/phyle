// Reading files for previews. A remote file's text or bytes are kept for a
// minute, so moving back and forth over remote files doesn't download each
// one again; local files are always read fresh.

import { commands, type PreviewText } from './bindings';
import { call } from './call';
import { parseLocation } from '@/model/paths';

const REMOTE_KEEP_MS = 60_000;
/** How many remote previews are kept at once; the oldest go first. */
const KEPT = 40;

const kept = new Map<string, { readonly value: Promise<unknown>; readonly at: number }>();

function remembered<T>(key: string, path: string, load: () => Promise<T>): Promise<T> {
  if (parseLocation(path)?.kind === 'local') {
    return load();
  }
  const now = Date.now();
  const found = kept.get(key);
  if (found && now - found.at < REMOTE_KEEP_MS) {
    return found.value as Promise<T>;
  }
  const value = load();
  kept.set(key, { value, at: now });
  value.catch(() => kept.delete(key));
  if (kept.size > KEPT) {
    const oldest = kept.keys().next().value;
    if (oldest !== undefined) {
      kept.delete(oldest);
    }
  }
  return value;
}

/**
 * Up to `maxBytes` of a file as text, and whether it goes on past that.
 * `version` changes with the file, like its size and time, so an edited file is read again.
 */
export function readPreviewText(path: string, maxBytes: number, version: string): Promise<PreviewText> {
  return remembered(`text:${maxBytes}:${version}:${path}`, path, () => call(commands.previewText(path, maxBytes)));
}

/** A whole file's bytes, up to `maxBytes`, such as a PDF to render. `version` is as for the text. */
export function readPreviewBytes(path: string, maxBytes: number, version: string): Promise<ArrayBuffer> {
  return remembered(`bytes:${maxBytes}:${version}:${path}`, path, () => call(commands.previewBytes(path, maxBytes)));
}
