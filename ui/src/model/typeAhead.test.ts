import { describe, expect, it } from 'vitest';
import { TYPE_AHEAD_TIMEOUT, emptyTypeAhead, isTypeAheadKey, typeAhead, type TypeAheadState } from './typeAhead';

const names = ['Apple', 'apricot', 'Banana', 'bandana', 'cherry', 'avocado', 'Bat'];

/** Types each key 100 ms apart, moving the cursor to each match, and returns the final cursor and state. */
function typeKeys(keys: readonly string[], cursor = 0, start = 1000): { cursor: number; state: TypeAheadState } {
  let state = emptyTypeAhead;
  keys.forEach((key, step) => {
    const result = typeAhead(state, key, start + step * 100, names, cursor);
    state = result.state;
    cursor = result.index ?? cursor;
  });
  return { cursor, state };
}

describe('typeAhead', () => {
  it('finds the first name starting with the key, from the cursor', () => {
    expect(typeAhead(emptyTypeAhead, 'c', 1000, names, 0).index).toBe(4);
  });

  it('includes the focused row in the search', () => {
    expect(typeAhead(emptyTypeAhead, 'b', 1000, names, 3).index).toBe(3);
  });

  it('wraps around past the end', () => {
    expect(typeAhead(emptyTypeAhead, 'a', 1000, names, 6).index).toBe(0);
  });

  it('ignores case in the key and the names', () => {
    expect(typeAhead(emptyTypeAhead, 'B', 1000, names, 0).index).toBe(2);
    expect(typeAhead(emptyTypeAhead, 'A', 1000, names, 0).index).toBe(0);
  });

  it('builds up the buffer from keys typed quickly', () => {
    const result = typeKeys(['b', 'a', 'n', 'd']);
    expect(result.state.text).toBe('band');
    expect(result.cursor).toBe(3);
  });

  it('starts a new buffer after the timeout', () => {
    const first = typeAhead(emptyTypeAhead, 'b', 1000, names, 0);
    const second = typeAhead(first.state, 'c', 1000 + TYPE_AHEAD_TIMEOUT + 1, names, 2);
    expect(second.state.text).toBe('c');
    expect(second.index).toBe(4);
  });

  it('keeps the buffer at exactly the timeout', () => {
    const first = typeAhead(emptyTypeAhead, 'b', 1000, names, 0);
    expect(typeAhead(first.state, 'a', 1000 + TYPE_AHEAD_TIMEOUT, names, 2).state.text).toBe('ba');
  });

  it('takes the timeout as an option', () => {
    const first = typeAhead(emptyTypeAhead, 'b', 1000, names, 0);
    expect(typeAhead(first.state, 'a', 1300, names, 2, { timeout: 200 }).state.text).toBe('a');
    expect(typeAhead(first.state, 'a', 1300, names, 2, { timeout: 2000 }).state.text).toBe('ba');
  });

  it('cycles through names starting with a key pressed repeatedly', () => {
    let state = emptyTypeAhead;
    let cursor = 0;
    const visited: number[] = [];
    for (let press = 0; press < 4; press++) {
      const result = typeAhead(state, 'a', 1000 + press * 100, names, cursor);
      state = result.state;
      cursor = result.index ?? cursor;
      visited.push(cursor);
    }
    expect(visited).toEqual([0, 1, 5, 0]);
  });

  it('starts cycling after the cursor', () => {
    const first = typeAhead(emptyTypeAhead, 'b', 1000, names, 0);
    expect(first.index).toBe(2);
    expect(typeAhead(first.state, 'b', 1100, names, 4).index).toBe(6);
  });

  it('cycles on slow repeated presses too', () => {
    const first = typeAhead(emptyTypeAhead, 'a', 1000, names, 0);
    const second = typeAhead(first.state, 'a', 5000, names, 0);
    expect(second.index).toBe(1);
    expect(second.state.text).toBe('a');
  });

  it('cycles on repeated presses in either case', () => {
    const first = typeAhead(emptyTypeAhead, 'a', 1000, names, 0);
    expect(typeAhead(first.state, 'A', 1100, names, 0).index).toBe(1);
  });

  it('still matches a longer buffer after cycling', () => {
    const local = ['aa-first', 'ab', 'aardvark'];
    const first = typeAhead(emptyTypeAhead, 'a', 1000, local, 0);
    const second = typeAhead(first.state, 'a', 1100, local, 0);
    expect(second.index).toBe(1);
    const third = typeAhead(second.state, 'r', 1200, local, 1);
    expect(third.state.text).toBe('aar');
    expect(third.index).toBe(2);
  });

  it('cycles back to the same name when it is the only match', () => {
    const first = typeAhead(emptyTypeAhead, 'c', 1000, names, 0);
    expect(typeAhead(first.state, 'c', 1100, names, 4).index).toBe(4);
  });

  it('keeps the buffer and returns no index when nothing matches', () => {
    const first = typeAhead(emptyTypeAhead, 'b', 1000, names, 0);
    const second = typeAhead(first.state, 'z', 1100, names, 2);
    expect(second.index).toBeNull();
    expect(second.state).toEqual({ text: 'bz', at: 1100 });
    expect(typeAhead(second.state, 'q', 1200, names, 2).state.text).toBe('bzq');
  });

  it('returns no index for an empty list', () => {
    expect(typeAhead(emptyTypeAhead, 'a', 1000, [], -1).index).toBeNull();
  });

  it('searches from the first row when there is no cursor', () => {
    expect(typeAhead(emptyTypeAhead, 'a', 1000, names, -1).index).toBe(0);
  });

  it.each([' ', '+', '-', '*', '/'])('leaves the selection key %j alone', (key) => {
    const state: TypeAheadState = { text: 'ba', at: 1000 };
    const result = typeAhead(state, key, 1100, names, 0);
    expect(result.index).toBeNull();
    expect(result.state).toBe(state);
  });

  it.each(['ArrowDown', 'Enter', 'Shift', 'F5', 'Dead', '\t', ' '])('ignores the key %j', (key) => {
    const state: TypeAheadState = { text: 'ba', at: 1000 };
    const result = typeAhead(state, key, 1100, names, 0);
    expect(result.index).toBeNull();
    expect(result.state).toBe(state);
  });

  it('ignores keys while an input method is composing', () => {
    const state: TypeAheadState = { text: 'b', at: 1000 };
    const result = typeAhead(state, 'a', 1100, names, 0, { isComposing: true });
    expect(result.index).toBeNull();
    expect(result.state).toBe(state);
  });

  it('matches digits, punctuation and non-Latin letters', () => {
    const local = ['2026 photos', '_drafts', 'Ärger', 'émigré'];
    expect(typeAhead(emptyTypeAhead, '2', 1000, local, 0).index).toBe(0);
    expect(typeAhead(emptyTypeAhead, '_', 1000, local, 0).index).toBe(1);
    expect(typeAhead(emptyTypeAhead, 'ä', 1000, local, 0).index).toBe(2);
    expect(typeAhead(emptyTypeAhead, 'É', 1000, local, 0).index).toBe(3);
  });
});

describe('isTypeAheadKey', () => {
  it('accepts one printable character', () => {
    expect(isTypeAheadKey('a')).toBe(true);
    expect(isTypeAheadKey('Z')).toBe(true);
    expect(isTypeAheadKey('.')).toBe(true);
    expect(isTypeAheadKey('ß')).toBe(true);
    expect(isTypeAheadKey('😀')).toBe(true);
  });

  it('refuses selection keys, named keys and control characters', () => {
    for (const key of [' ', '+', '-', '*', '/', 'Enter', 'Escape', '', '\n', 'ab']) {
      expect(isTypeAheadKey(key)).toBe(false);
    }
  });
});
