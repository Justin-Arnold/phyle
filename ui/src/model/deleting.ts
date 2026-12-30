// What to ask before deleting. Local items go to the Trash or are deleted
// for good, as the setting says; remote items have no Trash and are always
// deleted for good, so a selection with any always asks first.

import type { Disposal } from '@/api/bindings';
import { itemCount } from './batch';
import { nameOf, parseLocation } from './paths';

export interface DeleteQuestion {
  readonly title: string;
  readonly description: string;
  readonly confirmLabel: string;
  /** Asked even when delete confirmations are turned off. */
  readonly always: boolean;
}

/** How a selection splits: what can go to the Trash, what's deleted for good, and what can't be deleted. */
export interface DeleteSplit {
  readonly local: readonly string[];
  readonly remote: readonly string[];
  /** Items inside archives, which are read-only. */
  readonly readOnly: readonly string[];
}

export function splitForDelete(paths: readonly string[]): DeleteSplit {
  const local: string[] = [];
  const remote: string[] = [];
  const readOnly: string[] = [];
  for (const path of paths) {
    const kind = parseLocation(path)?.kind;
    if (kind === 'local') {
      local.push(path);
    } else if (kind === 'remote') {
      remote.push(path);
    } else {
      readOnly.push(path);
    }
  }
  return { local, remote, readOnly };
}

/** Make ambiguous spaces and directional controls visible only in the question.
 * Escape literal markers too, so they cannot imitate the displayed name. */
function quoted(path: string): string {
  const name = nameOf(path) || path;
  const visible = JSON.stringify(name)
    .slice(1, -1)
    .replace(/[\p{Cf}\p{Cc}␠“”]|[^\S ]/gu, (char) => {
      const code = char.codePointAt(0)!.toString(16);
      return '\\u' + (code.length > 4 ? '{' + code + '}' : code.padStart(4, '0'));
    })
    .replace(/^ +| {2,}| +$/gu, (spaces) => '␠'.repeat(spaces.length));
  // Keep right-to-left text inside the quotation marks.
  return /[^\x20-\x7e]/u.test(name) ? '“\u2068' + visible + '\u2069”' : '“' + visible + '”';
}

/** "“notes.txt”" for one item, "3 items" for more. */
const subject = (paths: readonly string[]) => (paths.length === 1 && paths[0] ? quoted(paths[0]) : itemCount(paths.length));
const NO_UNDO = 'This can’t be undone.';

/** The question to ask before deleting `local` and `remote` items with local items going by `disposal`. */
export function deleteQuestion(split: Pick<DeleteSplit, 'local' | 'remote'>, disposal: Disposal): DeleteQuestion {
  const { local, remote } = split;
  const all = [...local, ...remote];
  if (remote.length === 0) {
    if (disposal === 'trash') {
      const verb = local.length === 1 ? 'goes' : 'go';
      return {
        title: 'Move to Trash?',
        description: `${subject(local)} ${verb} to the Trash.`,
        confirmLabel: 'Move to Trash',
        always: false,
      };
    }
    return {
      title: 'Delete permanently?',
      description: `${subject(local)} will be deleted. ${NO_UNDO}`,
      confirmLabel: 'Delete',
      always: false,
    };
  }
  if (local.length === 0) {
    return {
      title: 'Delete permanently?',
      description: `${subject(remote)} will be deleted from the remote. Remote items don’t go to a Trash, so ${NO_UNDO.toLowerCase()}`,
      confirmLabel: 'Delete',
      always: true,
    };
  }
  if (disposal === 'trash') {
    const localVerb = local.length === 1 ? 'goes' : 'go';
    const remoteVerb = remote.length === 1 ? 'is' : 'are';
    return {
      title: `Delete ${itemCount(all.length)}?`,
      description: `${localOnes(local)} ${localVerb} to the Trash. ${remoteOnes(remote)} ${remoteVerb} deleted from the remote, which can’t be undone.`,
      confirmLabel: 'Delete',
      always: true,
    };
  }
  return {
    title: 'Delete permanently?',
    description: `${itemCount(all.length)}, local and remote, will be deleted. ${NO_UNDO}`,
    confirmLabel: 'Delete',
    always: true,
  };
}

function localOnes(paths: readonly string[]): string {
  return paths.length === 1 && paths[0] ? `The local item ${quoted(paths[0])}` : `The ${paths.length.toLocaleString()} local items`;
}

function remoteOnes(paths: readonly string[]): string {
  return paths.length === 1 && paths[0] ? `The remote item ${quoted(paths[0])}` : `The ${paths.length.toLocaleString()} remote items`;
}
