// Trusting an SFTP server's key the first time Phyle connects to it. The
// backend holds the key it was shown; the user sees it in a dialog, and only
// that key, matched by its fingerprint, is written to ~/.ssh/known_hosts.

import { commands } from './bindings';
import { call, PhyleError } from './call';
import { useDialogs } from '@/stores/dialogs';

/** Whether a failure was an SFTP server key that isn't trusted yet. */
export function isUnknownHostKey(failure: unknown): boolean {
  return failure instanceof PhyleError && failure.code === 'remote_host_key_unknown';
}

/**
 * Shows the server key waiting for the remote `id` and records it if the
 * user trusts it. True when it was trusted, so the caller can connect again;
 * false when there was no key waiting or the user cancelled.
 */
export async function trustHostKey(id: string): Promise<boolean> {
  const key = await commands.remoteHostKey(id);
  if (!key) {
    return false;
  }
  if (!(await useDialogs().hostKey(key))) {
    return false;
  }
  await call(commands.remoteTrustHostKey(id, key.fingerprint));
  return true;
}

/** How many server keys one connection may ask to trust in turn: a jump host's, then the next, up to the server's. */
export const MOST_KEYS = 6;

/**
 * Runs `attempt`. While it fails on a server key that isn't trusted yet and
 * `current()` says it's still wanted, shows the key waiting for the remote
 * `id` and, once it's trusted, runs `attempt` again: a connection through
 * jump hosts can meet a new key at each.
 */
export async function trustingKeys<T>(id: string, attempt: () => Promise<T>, current: () => boolean = () => true): Promise<T> {
  for (let asked = 0; ; asked += 1) {
    try {
      return await attempt();
    } catch (error) {
      if (asked >= MOST_KEYS || !isUnknownHostKey(error) || !current() || !(await trustHostKey(id)) || !current()) {
        throw error;
      }
    }
  }
}

/**
 * Where the remote `id` opens: the login folder of an SFTP server with no
 * folder set, otherwise its root, `fallback`, which is also used when the
 * backend can't say.
 */
export async function remoteHome(id: string, fallback: string): Promise<string> {
  try {
    return (await call(commands.remoteHome(id))) || fallback;
  } catch {
    return fallback;
  }
}
