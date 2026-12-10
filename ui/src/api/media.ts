// URLs the webview loads images, video and audio from: the backend serves
// each file through its media server on 127.0.0.1, reading a remote file
// from its server as it's played. Asking for a remote file's URL costs a
// round trip to the server: at most four are asked for at once, and each URL
// is kept for a while instead of asked for again.

import { commands } from './bindings';
import { call } from './call';
import { parseLocation } from '@/model/paths';

/** How many URLs are asked for at once. */
const AT_ONCE = 4;
/** How long a remote file's URL is kept before it's asked for again. */
const REMOTE_KEEP_MS = 60_000;
/** How many URLs are kept in all; the oldest go first. */
const KEPT = 500;

interface Kept {
  readonly url: Promise<string>;
  readonly at: number;
}

const kept = new Map<string, Kept>();
let running = 0;
const waiting: (() => void)[] = [];

async function inTurn<T>(task: () => Promise<T>): Promise<T> {
  if (running >= AT_ONCE) {
    await new Promise<void>((resolve) => waiting.push(resolve));
  }
  running += 1;
  try {
    return await task();
  } finally {
    running -= 1;
    waiting.shift()?.();
  }
}

/** The URL to load `path` from. A failure isn't kept, so the next ask tries again. */
export function mediaUrl(path: string): Promise<string> {
  const now = Date.now();
  const found = kept.get(path);
  const remote = parseLocation(path)?.kind !== 'local';
  if (found && (!remote || now - found.at < REMOTE_KEEP_MS)) {
    return found.url;
  }
  const url = inTurn(() => call(commands.previewStreamUrl(path)));
  kept.set(path, { url, at: now });
  url.catch(() => kept.delete(path));
  if (kept.size > KEPT) {
    const oldest = kept.keys().next().value;
    if (oldest !== undefined) {
      kept.delete(oldest);
    }
  }
  return url;
}

/** Forgets the kept URLs for `paths`, as after the files changed. */
export function forgetMedia(paths: readonly string[]): void {
  for (const path of paths) {
    kept.delete(path);
  }
}
