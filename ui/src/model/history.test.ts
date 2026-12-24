import { describe, expect, it } from 'vitest';
import {
  canGoBack,
  canGoForward,
  HISTORY_LIMIT,
  historyBack,
  historyCurrent,
  historyFollow,
  historyForward,
  historyStart,
  historyVisit,
  type History,
} from './history';

/** Visits each path in turn, starting from the first. */
function visited(...paths: [string, ...string[]]): History {
  const [first, ...rest] = paths;
  return rest.reduce(historyVisit, historyStart(first));
}

describe('historyFollow', () => {
  it('matches the nearest visit in that direction and preserves skipped entries', () => {
    const july = visited('/May', '/June', '/May', '/June', '/July');
    const may = historyFollow(july, '/May', 'back');
    expect(may).toEqual({ entries: july.entries, index: 2 });
    expect(historyFollow(may, '/July', 'forward')).toEqual(july);
    expect(historyFollow(may, '/May', 'back')).toBe(may);
    expect(historyFollow(may, '/August', 'back')).toEqual(visited('/May', '/June', '/May', '/August'));
  });
});

describe('historyStart', () => {
  it('holds only the starting location', () => {
    const history = historyStart('/home');
    expect(history).toEqual({ entries: ['/home'], index: 0 });
    expect(historyCurrent(history)).toBe('/home');
    expect(canGoBack(history)).toBe(false);
    expect(canGoForward(history)).toBe(false);
    expect(historyBack(history)).toBeNull();
    expect(historyForward(history)).toBeNull();
  });
});

describe('historyVisit', () => {
  it('adds the location and makes it current', () => {
    const history = visited('/a', '/b', '/c');
    expect(history).toEqual({ entries: ['/a', '/b', '/c'], index: 2 });
    expect(historyCurrent(history)).toBe('/c');
    expect(canGoBack(history)).toBe(true);
    expect(canGoForward(history)).toBe(false);
  });

  it('skips a visit to the current location', () => {
    const history = visited('/a', '/b');
    expect(historyVisit(history, '/b')).toBe(history);
  });

  it('adds a visit to an earlier location that is not the current one', () => {
    expect(visited('/a', '/b', '/a')).toEqual({ entries: ['/a', '/b', '/a'], index: 2 });
  });

  it('drops the forward entries', () => {
    const back = historyBack(historyBack(visited('/a', '/b', '/c')) as History) as History;
    expect(historyCurrent(back)).toBe('/a');
    const history = historyVisit(back, '/d');
    expect(history).toEqual({ entries: ['/a', '/d'], index: 1 });
    expect(canGoForward(history)).toBe(false);
  });

  it('skips a visit to the current location even with forward entries', () => {
    const back = historyBack(visited('/a', '/b')) as History;
    expect(historyVisit(back, '/a')).toBe(back);
  });

  it(`keeps at most ${HISTORY_LIMIT} entries, dropping the oldest`, () => {
    let history = historyStart('/0');
    for (let number = 1; number < 100; number += 1) {
      history = historyVisit(history, `/${number}`);
    }
    expect(history.entries).toHaveLength(HISTORY_LIMIT);
    expect(history.entries[0]).toBe('/20');
    expect(history.index).toBe(HISTORY_LIMIT - 1);
    expect(historyCurrent(history)).toBe('/99');
  });

  it('counts the cap after dropping the forward entries', () => {
    let history = historyStart('/0');
    for (let number = 1; number < HISTORY_LIMIT; number += 1) {
      history = historyVisit(history, `/${number}`);
    }
    expect(history.entries).toHaveLength(HISTORY_LIMIT);

    const back = historyBack(history) as History;
    const next = historyVisit(back, '/new');
    expect(next.entries).toHaveLength(HISTORY_LIMIT);
    expect(next.entries[0]).toBe('/0');
    expect(next.entries.at(-2)).toBe(`/${HISTORY_LIMIT - 2}`);
    expect(historyCurrent(next)).toBe('/new');
  });

  it('leaves the history it was given as it was', () => {
    const history = visited('/a', '/b');
    const entries = [...history.entries];
    historyVisit(history, '/c');
    historyVisit(historyBack(history) as History, '/d');
    expect(history.entries).toEqual(entries);
    expect(history.index).toBe(1);
  });
});

describe('historyBack and historyForward', () => {
  it('step through the entries and stop at either end', () => {
    const history = visited('/a', '/b', '/c');

    const back = historyBack(history);
    expect(back).toEqual({ entries: ['/a', '/b', '/c'], index: 1 });
    const oldest = historyBack(back as History);
    expect(oldest?.index).toBe(0);
    expect(historyBack(oldest as History)).toBeNull();
    expect(canGoBack(oldest as History)).toBe(false);
    expect(canGoForward(oldest as History)).toBe(true);

    const forward = historyForward(oldest as History);
    expect(forward?.index).toBe(1);
    const newest = historyForward(forward as History);
    expect(newest).toEqual(history);
    expect(historyForward(newest as History)).toBeNull();
  });

  it('leave the history they were given as it was', () => {
    const history = visited('/a', '/b');
    historyBack(history);
    expect(history.index).toBe(1);
  });
});
