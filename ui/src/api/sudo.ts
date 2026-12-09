// Running a command again with sudo when access was denied. The password is
// asked for in a dialog, handed to the one command, and never kept. sudo is
// offered for local paths only, and a rejected password gets one more try.

import type { BatchReport_Serialize } from './bindings';
import { PhyleError } from './call';
import { deniedUntouched, mergeRetry } from '@/model/batch';
import { parseLocation } from '@/model/paths';
import { useDialogs } from '@/stores/dialogs';

/** How many passwords are asked for before giving up. */
const ATTEMPTS = 2;

/** Whether sudo may be offered for these paths: local ones only. */
export function sudoAllowed(paths: readonly string[]): boolean {
  return paths.length > 0 && paths.every((path) => parseLocation(path)?.kind === 'local');
}

const passwordProblem = (failure: unknown): boolean =>
  failure instanceof PhyleError && (failure.code === 'sudo_rejected' || failure.code === 'sudo_needs_password');

/**
 * Asks for the administrator password and runs `task` with it. `what` names
 * the operation, as in "Renaming “notes”". Cancelling gives back `original`.
 */
export async function withPassword<T>(what: string, original: PhyleError, task: (password: string) => Promise<T>): Promise<T> {
  const dialogs = useDialogs();
  let problem: string | undefined;
  for (let attempt = 0; attempt < ATTEMPTS; attempt += 1) {
    const password = await dialogs.password({
      title: 'Administrator password',
      description: `${what} needs administrator rights: ${original.message}`,
      confirmLabel: 'Try with sudo',
      ...(problem === undefined ? {} : { problem }),
    });
    if (password === null) {
      throw original;
    }
    try {
      return await task(password);
    } catch (failure) {
      if (!passwordProblem(failure)) {
        throw failure;
      }
      problem = 'sudo didn’t accept that password.';
      if (attempt === ATTEMPTS - 1) {
        throw failure;
      }
    }
  }
  throw original;
}

/**
 * Runs `task` without a password and, when access to local `paths` is
 * denied, asks for the password and runs it once more with it.
 */
export async function withSudo<T>(
  paths: readonly string[],
  what: string,
  task: (password: string | null) => Promise<T>,
): Promise<T> {
  try {
    return await task(null);
  } catch (failure) {
    if (!(failure instanceof PhyleError) || failure.code !== 'denied' || !sudoAllowed(paths)) {
      throw failure;
    }
    return withPassword(what, failure, task);
  }
}

/** How a batch went: its report, and the error it ended with, if it didn't fully complete. */
export interface BatchRun {
  readonly report: BatchReport_Serialize;
  readonly error: PhyleError | null;
}

/** The report of a batch command, from its result or from the error it failed with. */
export async function reportOf(pending: Promise<BatchReport_Serialize>): Promise<BatchRun> {
  try {
    return { report: await pending, error: null };
  } catch (failure) {
    if (failure instanceof PhyleError && failure.batch && !passwordProblem(failure)) {
      return { report: failure.batch, error: failure };
    }
    throw failure;
  }
}

/**
 * Runs a copy, move or delete batch. When some items were denied access and
 * left untouched, and they're all local, asks for the password and runs just
 * those again with it, merging their results back in order. `pathsOf` gives
 * the paths an item touches, for the local-only check.
 */
export async function runBatchWithSudo<Item>(
  items: readonly Item[],
  what: string,
  pathsOf: (item: Item) => readonly string[],
  run: (items: readonly Item[], password: string | null) => Promise<BatchReport_Serialize>,
): Promise<BatchRun> {
  const first = await reportOf(run(items, null));
  const positions = deniedUntouched(first.report);
  const denied = positions.map((position) => items[position]).filter((item): item is Item => item !== undefined);
  if (first.error === null || denied.length === 0 || first.report.cancelled || !sudoAllowed(denied.flatMap(pathsOf))) {
    return first;
  }
  try {
    const again = await withPassword(what, first.error, (password) => reportOf(run(denied, password)));
    const report = mergeRetry(first.report, positions, again.report);
    const done = report.items.every((item) => item.status === 'completed');
    return { report, error: done ? null : (again.error ?? first.error) };
  } catch (failure) {
    // A cancelled password, or sudo refusing it twice, leaves the first batch's results.
    if (failure === first.error || passwordProblem(failure)) {
      return first;
    }
    throw failure;
  }
}
