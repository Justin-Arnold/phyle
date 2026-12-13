import { PhyleError } from '@/api/call';
import type { Entry } from '@/model/entry';

/** A folder listing under way. */
export interface Listing {
  /** Settles once the whole folder has arrived, or with the listing's error. */
  readonly done: Promise<void>;
  /** Stops the listing: `done` rejects as `cancelled`. A finished listing is left as it is. */
  stop(): void;
}

/** Receives a listing's entries as they arrive, in no particular order. */
export type BatchListener = (entries: readonly Entry[]) => void;

export interface ListOptions {
  /** Stops the listing when aborted; the promise then rejects as `cancelled`. */
  readonly signal?: AbortSignal;
}

/**
 * Where panes get folder listings from: the backend, or the generated
 * folders under `SYNTHETIC_ROOT` that measurements and browser previews use.
 */
export interface FolderSource {
  home(): Promise<string>;
  /** Lists a folder, handing `onBatch` its entries as they arrive; with `sudoPassword`, through sudo. */
  stream(path: string, sudoPassword: string | null, onBatch: BatchListener): Listing;
  /** Lists a whole folder, in no particular order; with `sudoPassword`, through sudo. */
  list(path: string, sudoPassword?: string | null, options?: ListOptions): Promise<readonly Entry[]>;
  /** Replaces the set of folders being watched for changes. */
  watch(paths: readonly string[]): Promise<void>;
  /** Calls `listener` with a folder's path when its contents change. */
  onChanged(listener: (path: string) => void): () => void;
}

/** The root of the generated folders. No real folder lives here. */
export const SYNTHETIC_ROOT = '/phyle-synthetic';

/** The error a stopped listing settles with. */
export function stoppedListing(path: string): PhyleError {
  return new PhyleError('cancelled', 'The listing was stopped.', path);
}

/** Gathers the whole of the listing `start` begins, stopping it when `signal` aborts. */
export async function gather(start: (onBatch: BatchListener) => Listing, signal?: AbortSignal): Promise<Entry[]> {
  const entries: Entry[] = [];
  const listing = start((batch) => {
    for (const entry of batch) {
      entries.push(entry);
    }
  });
  if (signal?.aborted) {
    listing.stop();
  } else {
    signal?.addEventListener('abort', () => listing.stop(), { once: true });
  }
  await listing.done;
  return entries;
}

/** A listing that hands over `entries` in one batch, soon after it's asked for. */
export function oneBatch(path: string, entries: () => Promise<readonly Entry[]>, onBatch: BatchListener): Listing {
  let stopped = false;
  const done = (async () => {
    const listed = await entries();
    if (stopped) {
      throw stoppedListing(path);
    }
    onBatch(listed);
  })();
  return {
    done,
    stop() {
      stopped = true;
    },
  };
}
