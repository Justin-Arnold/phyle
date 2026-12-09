// Archive files: which names the backend reads as archives, the name a new
// archive takes, and the location that browses one as a folder. The endings
// mirror the backend's (src-tauri/src/archive/format.rs), case ignored.

import type { PackFormat } from '@/api/bindings';
import { formatLocation, parseLocation } from './paths';

const ENDINGS: readonly (readonly [string, PackFormat])[] = [
  ['.tar.zst', 'tarZst'],
  ['.tar.gz', 'tarGz'],
  ['.tgz', 'tarGz'],
  ['.tzst', 'tarZst'],
  ['.zip', 'zip'],
  ['.tar', 'tar'],
  ['.7z', 'sevenZ'],
];

/** Each format's name, the ending a new archive takes, and whether it can have a password. */
export const PACK_FORMATS: readonly { readonly id: PackFormat; readonly label: string; readonly ending: string; readonly password: boolean }[] = [
  { id: 'zip', label: 'ZIP', ending: '.zip', password: true },
  { id: 'tar', label: 'TAR', ending: '.tar', password: false },
  { id: 'tarGz', label: 'TAR.GZ', ending: '.tar.gz', password: false },
  { id: 'tarZst', label: 'TAR.ZST', ending: '.tar.zst', password: false },
  { id: 'sevenZ', label: '7Z', ending: '.7z', password: true },
];

function split(name: string): { stem: string; format: PackFormat } | null {
  const lower = name.toLowerCase();
  const found = ENDINGS.find(([ending]) => lower.endsWith(ending) && lower.length > ending.length);
  return found ? { stem: name.slice(0, name.length - found[0].length), format: found[1] } : null;
}

/** The archive format a file's name marks, or null when it isn't an archive. */
export function archiveFormatOf(name: string): PackFormat | null {
  return split(name)?.format ?? null;
}

/** A name without its archive ending: "My Photos" for "My Photos.TAR.GZ"; the name itself when it has none. */
export function archiveStem(name: string): string {
  return split(name)?.stem ?? name;
}

/** The name a new archive of `stem` takes in `format`. */
export function archiveName(stem: string, format: PackFormat): string {
  const ending = PACK_FORMATS.find((each) => each.id === format)?.ending ?? '';
  return `${stem}${ending}`;
}

/** The location that shows a local archive file's root as a folder; null for anything else. */
export function archiveRoot(path: string): string | null {
  const location = parseLocation(path);
  if (location?.kind !== 'local' || archiveFormatOf(path.slice(path.lastIndexOf('/') + 1)) === null) {
    return null;
  }
  return formatLocation({ kind: 'archive', file: location.path, inner: '' });
}

/** Whether a format can be protected with a password. */
export function formatTakesPassword(format: PackFormat): boolean {
  return PACK_FORMATS.find((each) => each.id === format)?.password ?? false;
}
