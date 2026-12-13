// Running a command again with sudo when access was denied. The password is
// asked for in a dialog, handed to the one command, and never kept. sudo is
// offered for local paths, and for the few commands that change a remote's
// folder on this machine as root, and a rejected password gets one more try.

import type { JobState_Serialize } from './bindings';
import { PhyleError } from './call';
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
 * Runs `task` without a password and, when access to `paths` is denied and
 * sudo is `allowed` for them (by default, when they're local), asks for the
 * password and runs it once more with it.
 */
export async function withSudo<T>(
  paths: readonly string[],
  what: string,
  task: (password: string | null) => Promise<T>,
  allowed = sudoAllowed(paths),
): Promise<T> {
  try {
    return await task(null);
  } catch (failure) {
    if (!(failure instanceof PhyleError) || failure.code !== 'denied' || !allowed) {
      throw failure;
    }
    return withPassword(what, failure, task);
  }
}

const passwordCode = (code: string | undefined): boolean => code === 'sudo_rejected' || code === 'sudo_needs_password';

/**
 * When a job ended with items denied access that can run again as root,
 * asks for the administrator password and runs just those again with it,
 * through `again`. sudo refusing the password gets one more try. `what`
 * names the work, as in "Copying 3 items". Null when the user declines, or
 * sudo refuses twice.
 */
export async function offerRoot(
  ended: JobState_Serialize,
  what: string,
  again: (password: string) => Promise<JobState_Serialize>,
): Promise<JobState_Serialize | null> {
  const dialogs = useDialogs();
  const reason = ended.failed[0]?.reason ?? ended.error?.message ?? 'Access was denied.';
  let problem: string | undefined;
  for (let attempt = 0; attempt < ATTEMPTS; attempt += 1) {
    const password = await dialogs.password({
      title: 'Administrator password',
      description: `${what} needs administrator rights: ${reason}`,
      confirmLabel: 'Try with sudo',
      ...(problem === undefined ? {} : { problem }),
    });
    if (password === null) {
      return null;
    }
    let next: JobState_Serialize;
    try {
      next = await again(password);
    } catch {
      return null;
    }
    if (!passwordCode(next.error?.code)) {
      return next;
    }
    problem = 'sudo didn’t accept that password.';
  }
  return null;
}

/**
 * Runs a job that works as a whole, such as packing an archive, with
 * `start`. When access to the local `paths` was denied, asks for the
 * administrator password and runs it again as root, as a new job in place
 * of the failed one, which `dismiss` takes away. sudo refusing the password
 * gets one more try. `what` names the work, as in "Packing “a.zip”".
 */
export async function runAsRootWhenDenied(
  paths: readonly string[],
  what: string,
  start: (password: string | null) => Promise<JobState_Serialize>,
  dismiss: (id: string) => void,
): Promise<JobState_Serialize> {
  const first = await start(null);
  if (first.status !== 'failed' || first.error?.code !== 'denied' || !sudoAllowed(paths)) {
    return first;
  }
  const dialogs = useDialogs();
  let last = first;
  let problem: string | undefined;
  for (let attempt = 0; attempt < ATTEMPTS; attempt += 1) {
    const password = await dialogs.password({
      title: 'Administrator password',
      description: `${what} needs administrator rights: ${first.error.message}`,
      confirmLabel: 'Try with sudo',
      ...(problem === undefined ? {} : { problem }),
    });
    if (password === null) {
      return last;
    }
    dismiss(last.id);
    last = await start(password);
    if (!passwordCode(last.error?.code)) {
      return last;
    }
    problem = 'sudo didn’t accept that password.';
  }
  return last;
}
