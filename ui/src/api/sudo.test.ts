import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import type { JobState_Serialize } from './bindings';
import { PhyleError } from './call';
import { offerRoot, runAsRootWhenDenied, sudoAllowed, withSudo } from './sudo';
import { useDialogs } from '@/stores/dialogs';

/** Answers the password dialog with each of `answers` in turn, and counts the questions. */
function answerPasswords(...answers: (string | null)[]) {
  const asked = vi.fn<(request: { problem?: string }) => Promise<string | null>>(() =>
    Promise.resolve(answers.shift() ?? null),
  );
  useDialogs().password = asked;
  return asked;
}

const denied = () => new PhyleError('denied', 'Permission denied', '/root/x');
const rejected = () => new PhyleError('sudo_rejected', 'sudo did not accept the password.');

beforeEach(() => {
  setActivePinia(createPinia());
});

describe('sudoAllowed', () => {
  it('allows local paths only', () => {
    expect(sudoAllowed(['/etc/hosts', '/root'])).toBe(true);
    expect(sudoAllowed(['/etc/hosts', 'remote://nas/share/x'])).toBe(false);
    expect(sudoAllowed(['archive:///tmp/a.zip#x'])).toBe(false);
    expect(sudoAllowed([])).toBe(false);
  });
});

describe('withSudo', () => {
  it('runs once without a password when that works', async () => {
    const asked = answerPasswords();
    const task = vi.fn(() => Promise.resolve('done'));
    await expect(withSudo(['/tmp/x'], 'Renaming', task)).resolves.toBe('done');
    expect(task).toHaveBeenCalledTimes(1);
    expect(asked).not.toHaveBeenCalled();
  });

  it('asks for the password after a denial and runs again with it', async () => {
    const asked = answerPasswords('secret');
    const task = vi.fn((password: string | null) => (password ? Promise.resolve('done') : Promise.reject(denied())));
    await expect(withSudo(['/root/x'], 'Renaming', task)).resolves.toBe('done');
    expect(task.mock.calls.map(([password]) => password)).toEqual([null, 'secret']);
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it('asks once more after a rejected password, saying why', async () => {
    const asked = answerPasswords('wrong', 'right');
    const task = vi.fn((password: string | null) => {
      if (password === null) {
        return Promise.reject(denied());
      }
      return password === 'right' ? Promise.resolve('done') : Promise.reject(rejected());
    });
    await expect(withSudo(['/root/x'], 'Renaming', task)).resolves.toBe('done');
    expect(asked).toHaveBeenCalledTimes(2);
    expect(asked.mock.calls[1]?.[0]).toMatchObject({ problem: expect.stringContaining('didn’t accept') });
  });

  it('gives up after two rejected passwords', async () => {
    answerPasswords('wrong', 'wrong again', 'never asked');
    const task = vi.fn((password: string | null) => Promise.reject(password === null ? denied() : rejected()));
    await expect(withSudo(['/root/x'], 'Renaming', task)).rejects.toMatchObject({ code: 'sudo_rejected' });
    expect(task).toHaveBeenCalledTimes(3);
  });

  it('gives back the denial when the password is cancelled', async () => {
    answerPasswords(null);
    const failure = denied();
    await expect(withSudo(['/root/x'], 'Renaming', () => Promise.reject(failure))).rejects.toBe(failure);
  });

  it('never offers sudo for a remote path or another error', async () => {
    const asked = answerPasswords('secret');
    await expect(withSudo(['remote://nas/x'], 'Renaming', () => Promise.reject(denied()))).rejects.toMatchObject({
      code: 'denied',
    });
    await expect(
      withSudo(['/tmp/x'], 'Renaming', () => Promise.reject(new PhyleError('exists', 'Already there'))),
    ).rejects.toMatchObject({ code: 'exists' });
    expect(asked).not.toHaveBeenCalled();
  });
});

/** A finished job as the backend sends it. */
function ended(fields: Partial<JobState_Serialize> = {}): JobState_Serialize {
  return {
    id: 'copy-1',
    kind: 'copy',
    label: 'Copying 2 items',
    detail: '',
    status: 'completed',
    phase: 'working',
    progress: {
      processedBytes: 0,
      totalBytes: 0,
      processedEntries: 0,
      totalEntries: 0,
      currentPath: null,
      currentBytes: 0,
      currentTotalBytes: 0,
    },
    failures: 0,
    error: null,
    outcome: null,
    createdAt: 0,
    finishedAt: 1,
    failed: [],
    canRetry: false,
    canRetryAsRoot: false,
    canResume: false,
    asRoot: false,
    ...fields,
  };
}

const deniedEnding = () =>
  ended({ status: 'failed', failures: 1, failed: [{ path: '/root/x', reason: 'Permission denied' }], canRetryAsRoot: true });
const refusedEnding = () =>
  ended({ ...deniedEnding(), error: { code: 'sudo_rejected', message: 'sudo did not accept the password.', path: null } });

describe('offerRoot', () => {
  it('asks for the password, naming the work and why, and runs the denied items again with it', async () => {
    const asked = answerPasswords('secret');
    const again = vi.fn(() => Promise.resolve(ended()));
    await expect(offerRoot(deniedEnding(), 'Copying 2 items', again)).resolves.toMatchObject({ status: 'completed' });
    expect(again.mock.calls).toEqual([['secret']]);
    expect(asked.mock.calls[0]?.[0]).toMatchObject({
      description: 'Copying 2 items needs administrator rights: Permission denied',
    });
  });

  it('asks once more after a refused password, saying why', async () => {
    const asked = answerPasswords('wrong', 'right');
    const again = vi.fn((password: string) => Promise.resolve(password === 'right' ? ended() : refusedEnding()));
    await expect(offerRoot(deniedEnding(), 'Copying', again)).resolves.toMatchObject({ status: 'completed' });
    expect(asked).toHaveBeenCalledTimes(2);
    expect(asked.mock.calls[1]?.[0]).toMatchObject({ problem: expect.stringContaining('didn’t accept') });
  });

  it('gives up after two refused passwords', async () => {
    answerPasswords('wrong', 'wrong again', 'never asked');
    const again = vi.fn(() => Promise.resolve(refusedEnding()));
    await expect(offerRoot(deniedEnding(), 'Copying', again)).resolves.toBeNull();
    expect(again).toHaveBeenCalledTimes(2);
  });

  it('runs nothing when the password is cancelled, or the retry can’t start', async () => {
    answerPasswords(null);
    const again = vi.fn(() => Promise.resolve(ended()));
    await expect(offerRoot(deniedEnding(), 'Copying', again)).resolves.toBeNull();
    expect(again).not.toHaveBeenCalled();

    answerPasswords('secret');
    await expect(offerRoot(deniedEnding(), 'Copying', () => Promise.reject(denied()))).resolves.toBeNull();
  });
});

describe('runAsRootWhenDenied', () => {
  const deniedWhole = (id: string) =>
    ended({ id, status: 'failed', error: { code: 'denied', message: 'Permission denied', path: '/root' } });

  it('returns a job that wasn’t denied without asking', async () => {
    const asked = answerPasswords('secret');
    const start = vi.fn(() => Promise.resolve(ended()));
    await expect(runAsRootWhenDenied(['/root/a.zip'], 'Packing', start, vi.fn())).resolves.toMatchObject({ status: 'completed' });
    expect(start.mock.calls).toEqual([[null]]);
    expect(asked).not.toHaveBeenCalled();
  });

  it('starts it again as root in place of the denied one', async () => {
    answerPasswords('wrong', 'secret');
    const dismiss = vi.fn();
    let made = 0;
    const start = vi.fn((password: string | null) => {
      made += 1;
      const id = `archive-${made}`;
      if (password === null) {
        return Promise.resolve(deniedWhole(id));
      }
      return Promise.resolve(password === 'secret' ? ended({ id }) : { ...refusedEnding(), id });
    });
    await expect(runAsRootWhenDenied(['/root/a.zip'], 'Packing', start, dismiss)).resolves.toMatchObject({
      id: 'archive-3',
      status: 'completed',
    });
    expect(start.mock.calls).toEqual([[null], ['wrong'], ['secret']]);
    expect(dismiss.mock.calls).toEqual([['archive-1'], ['archive-2']]);
  });

  it('keeps the denied job when the password is cancelled, and never asks for a remote path', async () => {
    const asked = answerPasswords(null);
    await expect(runAsRootWhenDenied(['/root/a.zip'], 'Packing', () => Promise.resolve(deniedWhole('a')), vi.fn())).resolves.toMatchObject({
      id: 'a',
      status: 'failed',
    });
    await expect(
      runAsRootWhenDenied(['remote://nas/a.zip'], 'Packing', () => Promise.resolve(deniedWhole('b')), vi.fn()),
    ).resolves.toMatchObject({ id: 'b' });
    expect(asked).toHaveBeenCalledTimes(1);
  });
});
