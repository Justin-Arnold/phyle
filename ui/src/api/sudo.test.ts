import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import type { BatchReport_Serialize, ItemReport_Serialize, ItemStatus } from './bindings';
import { PhyleError } from './call';
import { runBatchWithSudo, sudoAllowed, withSudo } from './sudo';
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

function item(index: number, status: ItemStatus, codes: ItemReport_Serialize['errors'][number]['code'][] = []): ItemReport_Serialize {
  return {
    index,
    from: `/src/${index}`,
    to: `/dst/${index}`,
    status,
    affected: status === 'completed',
    errors: codes.map((code) => ({ code, message: code, path: `/src/${index}` })),
  };
}

function partial(items: ItemReport_Serialize[]): PhyleError {
  const batch: BatchReport_Serialize = { items, cancelled: false };
  return new PhyleError(items.length === 1 ? (items[0]?.errors[0]?.code ?? 'partial') : 'partial', 'Not all done', null, batch);
}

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

describe('runBatchWithSudo', () => {
  const items = ['/src/0', '/src/1', '/src/2'];
  const pathsOf = (path: string) => [path];

  it('returns a batch that fully completed without asking', async () => {
    const asked = answerPasswords('secret');
    const report = { items: items.map((_, index) => item(index, 'completed')), cancelled: false };
    const result = await runBatchWithSudo(items, 'Copying', pathsOf, () => Promise.resolve(report));
    expect(result).toEqual({ report, error: null });
    expect(asked).not.toHaveBeenCalled();
  });

  it('runs only the denied, untouched items again and merges them back in order', async () => {
    answerPasswords('secret');
    const run = vi.fn((batch: readonly string[], password: string | null) => {
      if (password === null) {
        return Promise.reject(partial([item(0, 'failed', ['denied']), item(1, 'completed'), item(2, 'failed', ['io'])]));
      }
      return Promise.resolve({ items: batch.map((_, index) => item(index, 'completed')), cancelled: false });
    });
    const result = await runBatchWithSudo(items, 'Copying', pathsOf, run);
    expect(run.mock.calls[1]).toEqual([['/src/0'], 'secret']);
    expect(result.report.items.map((each) => [each.index, each.status])).toEqual([
      [0, 'completed'],
      [1, 'completed'],
      [2, 'failed'],
    ]);
    expect(result.error?.code).toBe('partial');
  });

  it('has no error once the retry completes everything', async () => {
    answerPasswords('secret');
    const run = (batch: readonly string[], password: string | null) =>
      password === null
        ? Promise.reject(partial([item(0, 'failed', ['denied'])]))
        : Promise.resolve({ items: batch.map((_, index) => item(index, 'completed')), cancelled: false });
    const result = await runBatchWithSudo(['/src/0'], 'Copying', pathsOf, run);
    expect(result.error).toBeNull();
  });

  it('keeps the first results when the password is cancelled', async () => {
    answerPasswords(null);
    const failure = partial([item(0, 'failed', ['denied']), item(1, 'completed')]);
    const result = await runBatchWithSudo(items.slice(0, 2), 'Copying', pathsOf, () => Promise.reject(failure));
    expect(result).toEqual({ report: failure.batch, error: failure });
  });

  it('keeps the first results after two rejected passwords', async () => {
    answerPasswords('wrong', 'wrong');
    const failure = partial([item(0, 'failed', ['denied'])]);
    const run = vi.fn((_batch: readonly string[], password: string | null) =>
      Promise.reject(password === null ? failure : rejected()),
    );
    const result = await runBatchWithSudo(['/src/0'], 'Copying', pathsOf, run);
    expect(result.error).toBe(failure);
    expect(run).toHaveBeenCalledTimes(3);
  });

  it('never asks for remote items', async () => {
    const asked = answerPasswords('secret');
    const failure = partial([item(0, 'failed', ['denied'])]);
    const result = await runBatchWithSudo(['remote://nas/a'], 'Copying', pathsOf, () => Promise.reject(failure));
    expect(result.error).toBe(failure);
    expect(asked).not.toHaveBeenCalled();
  });

  it('passes on an error that carries no report', async () => {
    const failure = new PhyleError('invalid_input', 'Bad batch');
    await expect(runBatchWithSudo(items, 'Copying', pathsOf, () => Promise.reject(failure))).rejects.toBe(failure);
  });
});
