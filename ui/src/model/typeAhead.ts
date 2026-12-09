/**
 * Type-to-select: typing the start of a name moves the cursor to it.
 *
 * The caller keeps a TypeAheadState per list, feeds it each key press with
 * the names in list order, and moves the cursor to the index that comes
 * back.
 */

/** What has been typed so far, and when the last key came. */
export interface TypeAheadState {
  readonly text: string;
  /** Time of the last key, in milliseconds. */
  readonly at: number;
}

export interface TypeAheadOptions {
  /** Milliseconds after which the next key starts a new buffer. */
  readonly timeout?: number;
  /** True while an input method is composing; the key is then ignored. */
  readonly isComposing?: boolean;
}

export interface TypeAheadResult {
  readonly state: TypeAheadState;
  /** The row to move the cursor to, or null when nothing matches or the key isn't for type-ahead. */
  readonly index: number | null;
}

/** How long the buffer lasts between keys, in milliseconds. */
export const TYPE_AHEAD_TIMEOUT = 700;

/** The state before any key. */
export const emptyTypeAhead: TypeAheadState = { text: '', at: 0 };

/** Keys that select rows rather than type: Space and + - * / */
const selectionKeys: ReadonlySet<string> = new Set([' ', '+', '-', '*', '/']);

/** True for a key that type-ahead uses: one printable character that isn't a selection key. */
export function isTypeAheadKey(key: string): boolean {
  if (selectionKeys.has(key) || [...key].length !== 1) {
    return false;
  }
  return !/[\p{C}\p{Z}]/u.test(key);
}

/**
 * Handles one key press. Characters build up a buffer, which starts again
 * when more than `timeout` ms pass between keys. The match is the first name
 * that starts with the buffer, ignoring case, searching from the cursor
 * onwards and wrapping around.
 *
 * Pressing the same character again, quickly or not, moves to the next name
 * starting with it after the cursor, so repeated presses cycle through them.
 *
 * Other keys, and keys typed while an input method is composing, return the
 * state unchanged and no index. With no match, the buffer is kept and the
 * index is null.
 */
export function typeAhead(
  state: TypeAheadState,
  key: string,
  now: number,
  names: readonly string[],
  cursor: number,
  options: TypeAheadOptions = {},
): TypeAheadResult {
  if (options.isComposing || !isTypeAheadKey(key)) {
    return { state, index: null };
  }
  const timeout = options.timeout ?? TYPE_AHEAD_TIMEOUT;
  const expired = now - state.at > timeout;
  const text = expired ? key : state.text + key;
  const repeated = state.text !== '' && [...state.text].every((char) => sameLetter(char, key));
  const index = repeated
    ? findByPrefix(names, key, Math.max(cursor + 1, 0))
    : findByPrefix(names, text, Math.max(cursor, 0));
  return { state: { text, at: now }, index };
}

/** True when two characters are the same, ignoring case. */
function sameLetter(a: string, b: string): boolean {
  return a.toLowerCase() === b.toLowerCase();
}

/** The first index from `start`, wrapping around, whose name starts with `prefix`, ignoring case. */
function findByPrefix(names: readonly string[], prefix: string, start: number): number | null {
  const count = names.length;
  const needle = prefix.toLowerCase();
  for (let step = 0; step < count; step++) {
    const index = (start + step) % count;
    if (names[index]?.toLowerCase().startsWith(needle)) {
      return index;
    }
  }
  return null;
}
