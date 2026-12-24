import { describe, expect, it } from 'vitest';
import { progressFor } from './changelog';

describe('changelog progress', () => {
  it('stays quiet on a new store and on a patch within its series', () => {
    const fresh = { highest: '0.2.0', since: null };
    expect(progressFor('0.2.0', fresh)).toEqual(fresh);
    expect(progressFor('0.2.1', fresh)).toEqual({ highest: '0.2.1', since: null });
  });

  it('keeps every skipped change through a patch, restart and major upgrade', () => {
    const unread = progressFor('0.3.2', null);
    expect(unread).toEqual({ highest: '0.3.2', since: '0.1.1' });
    expect(progressFor('0.3.2', unread)).toEqual(unread);
    expect(progressFor('0.3.3', unread).since).toBe('0.1.1');
    expect(progressFor('1.0.0', unread).since).toBe('0.1.1');
    expect(progressFor('1.0.0', { ...unread, since: null }).since).toBe('0.3.2');
  });

  it('never moves the baseline backwards during a rollback', () => {
    const saved = { highest: '0.10.0', since: null };
    expect(progressFor('0.9.0', saved)).toEqual(saved);
    expect(progressFor('0.10.0', saved)).toEqual(saved);
    expect(progressFor('0.10.0', { highest: '0.9.2', since: null }).since).toBe('0.9.2');
  });
});
