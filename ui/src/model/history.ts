// A pane's back and forward history of locations. Each function returns a
// new history and leaves the one it was given as it was.

export interface History {
  /** The locations visited, oldest first. Never empty. */
  readonly entries: readonly string[];
  /** Which of `entries` is the current location. */
  readonly index: number;
}

/** How many locations a history keeps; the oldest are dropped past this. */
export const HISTORY_LIMIT = 80;

export type Navigation = 'visit' | 'back' | 'forward';

/** The follower can have skipped folders that were missing on its side. */
export function historyFollow(history: History, path: string, direction: Navigation): History {
  if (direction === 'visit' || historyCurrent(history) === path) {
    return historyVisit(history, path);
  }
  const step = direction === 'back' ? -1 : 1;
  for (let index = history.index + step; index >= 0 && index < history.entries.length; index += step) {
    if (history.entries[index] === path) {
      return { entries: history.entries, index };
    }
  }
  return historyVisit(history, path);
}

/** A history holding only `path`. */
export function historyStart(path: string): History {
  return { entries: [path], index: 0 };
}

/** The location the history is at. */
export function historyCurrent(history: History): string {
  return history.entries[history.index] ?? '';
}

/**
 * The history after going to `path`: the forward entries are dropped and
 * `path` becomes the current one. Going to the current location changes
 * nothing and returns `history` itself.
 */
export function historyVisit(history: History, path: string): History {
  if (history.entries[history.index] === path) {
    return history;
  }

  const kept = history.entries.slice(0, history.index + 1);
  kept.push(path);
  const entries = kept.length > HISTORY_LIMIT ? kept.slice(kept.length - HISTORY_LIMIT) : kept;
  return { entries, index: entries.length - 1 };
}

/** The history one step back, or null at the oldest entry. */
export function historyBack(history: History): History | null {
  return canGoBack(history) ? { entries: history.entries, index: history.index - 1 } : null;
}

/** The history one step forward, or null at the newest entry. */
export function historyForward(history: History): History | null {
  return canGoForward(history) ? { entries: history.entries, index: history.index + 1 } : null;
}

export function canGoBack(history: History): boolean {
  return history.index > 0;
}

export function canGoForward(history: History): boolean {
  return history.index < history.entries.length - 1;
}
