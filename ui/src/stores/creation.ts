import { commands } from '@/api/bindings';
import { call } from '@/api/call';
import { trustingKeys } from '@/api/hostKey';
import { parseLocation } from '@/model/paths';
import { useDrives } from './drives';

export type CreateKind = 'folder' | 'file';
export interface CreateTarget {
  readonly folder: string;
  /** Only the saved server row opens at the login folder. A favourite of / means /. */
  readonly useRemoteHome?: boolean;
}

/** No permission or network probes while opening a menu. */
export function creationKinds(folder: string): CreateKind[] {
  const location = parseLocation(folder);
  if (!location || location.kind === 'archive') {
    return [];
  }
  const kinds: CreateKind[] = ['folder', 'file'];
  if (location.kind === 'local') {
    return kinds;
  }
  const caps = useDrives().remotes.find((remote) => remote.id === location.remoteId)?.drive.capabilities;
  if (!caps) {
    return kinds;
  }
  if (location.path === '' && caps.rootListsShares) {
    return [];
  }
  return kinds.filter((kind) => kind === 'folder' ? caps.canCreateFolders : caps.canWrite);
}

/** Resolve a remote before showing the prompt. A failed login must never redirect a write to /. */
export async function destination(target: CreateTarget): Promise<string | null> {
  const location = parseLocation(target.folder);
  if (location?.kind !== 'remote') {
    return target.folder;
  }
  const id = location.remoteId;
  const drives = useDrives();
  const status = drives.remotes.find((remote) => remote.id === id)?.status;
  if (status === 'authRequired' && !(await drives.signIn(id))) {
    return null;
  }
  const home = await trustingKeys(id, () => call(commands.remoteHome(id)));
  const resolved = parseLocation(home);
  if (resolved?.kind !== 'remote' || resolved.remoteId !== id) {
    throw new Error('Couldn’t determine the starting folder.');
  }
  return target.useRemoteHome ? home : target.folder;
}
