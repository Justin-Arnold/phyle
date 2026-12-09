// Unix permission bits, as the Permissions dialog edits them: a mode read
// into read, write and execute for the owner, the group and others, plus
// setuid, setgid and sticky; its octal and symbolic forms; and the warning
// a folder needs when its owner would lose execute.

import type { Rwx } from '@/api/bindings';

export const SETUID = 0o4000;
export const SETGID = 0o2000;
export const STICKY = 0o1000;
/** The bits a mode can hold: the nine permission bits and the three special ones. */
export const MODE_BITS = 0o7777;
export const OWNER_EXECUTE = 0o100;

/** Who a permission is for. */
export type PermissionClass = 'owner' | 'group' | 'others';
/** What a permission allows. */
export type PermissionRight = 'read' | 'write' | 'execute';
/** A special bit. */
export type SpecialBit = 'setuid' | 'setgid' | 'sticky';

export const CLASSES: readonly PermissionClass[] = ['owner', 'group', 'others'];
export const RIGHTS: readonly PermissionRight[] = ['read', 'write', 'execute'];
export const SPECIALS: readonly SpecialBit[] = ['setuid', 'setgid', 'sticky'];

/** A mode read into its parts. */
export interface PermissionBits {
  readonly owner: Rwx;
  readonly group: Rwx;
  readonly others: Rwx;
  readonly setuid: boolean;
  readonly setgid: boolean;
  readonly sticky: boolean;
}

/** An octal field's text read as a mode, or why it can't be. */
export type OctalReading = { readonly ok: true; readonly mode: number } | { readonly ok: false; readonly reason: string };

const SHIFT: Record<PermissionClass, number> = { owner: 6, group: 3, others: 0 };
const RIGHT_BIT: Record<PermissionRight, number> = { read: 0o4, write: 0o2, execute: 0o1 };
const SPECIAL_BIT: Record<SpecialBit, number> = { setuid: SETUID, setgid: SETGID, sticky: STICKY };

/** The bit for one class's right, such as 0o400 for the owner reading. */
export function bitOf(who: PermissionClass, right: PermissionRight): number {
  return RIGHT_BIT[right] << SHIFT[who];
}

/** The bit for a special permission. */
export function specialBitOf(special: SpecialBit): number {
  return SPECIAL_BIT[special];
}

/** `mode` with `bit` turned on or off. */
export function withBit(mode: number, bit: number, on: boolean): number {
  return (on ? mode | bit : mode & ~bit) & MODE_BITS;
}

function rwxOf(mode: number, who: PermissionClass): Rwx {
  return {
    read: (mode & bitOf(who, 'read')) !== 0,
    write: (mode & bitOf(who, 'write')) !== 0,
    execute: (mode & bitOf(who, 'execute')) !== 0,
  };
}

/** A mode read into its parts. Bits above the special ones, such as the file type, are ignored. */
export function bitsFromMode(mode: number): PermissionBits {
  return {
    owner: rwxOf(mode, 'owner'),
    group: rwxOf(mode, 'group'),
    others: rwxOf(mode, 'others'),
    setuid: (mode & SETUID) !== 0,
    setgid: (mode & SETGID) !== 0,
    sticky: (mode & STICKY) !== 0,
  };
}

/** The mode for a set of parts. The inverse of `bitsFromMode`. */
export function modeFromBits(bits: PermissionBits): number {
  let mode = 0;
  for (const who of CLASSES) {
    for (const right of RIGHTS) {
      if (bits[who][right]) {
        mode |= bitOf(who, right);
      }
    }
  }
  for (const special of SPECIALS) {
    if (bits[special]) {
      mode |= SPECIAL_BIT[special];
    }
  }
  return mode;
}

/** A mode in octal: three digits, or four when a special bit is set, as in 755 and 4755. */
export function formatOctal(mode: number): string {
  const bits = mode & MODE_BITS;
  return bits > 0o777 ? bits.toString(8) : bits.toString(8).padStart(3, '0');
}

/** Reads the octal field: 3 digits, or 4 with the special bits first, each 0 to 7. */
export function readOctal(text: string): OctalReading {
  const typed = text.trim();
  if (typed === '') {
    return { ok: false, reason: 'Type 3 or 4 octal digits, such as 755.' };
  }
  if (!/^\d+$/.test(typed)) {
    return { ok: false, reason: 'Use only the digits 0 to 7.' };
  }
  if (/[89]/.test(typed)) {
    return { ok: false, reason: 'Octal digits go from 0 to 7.' };
  }
  if (typed.length !== 3 && typed.length !== 4) {
    return { ok: false, reason: 'Type 3 or 4 digits, such as 755 or 4755.' };
  }
  return { ok: true, mode: Number.parseInt(typed, 8) };
}

/**
 * The nine permission letters, as `ls -l` shows them: `rwxr-xr-x`. setuid
 * and setgid show as `s` in the owner's and group's execute place, or `S`
 * without execute; sticky as `t` in others' execute place, or `T`.
 */
export function symbolicOf(mode: number): string {
  const letters = CLASSES.map((who) => {
    const read = (mode & bitOf(who, 'read')) !== 0 ? 'r' : '-';
    const write = (mode & bitOf(who, 'write')) !== 0 ? 'w' : '-';
    const runs = (mode & bitOf(who, 'execute')) !== 0;
    const special = who === 'owner' ? SETUID : who === 'group' ? SETGID : STICKY;
    let execute = runs ? 'x' : '-';
    if ((mode & special) !== 0) {
      const letter = who === 'others' ? 't' : 's';
      execute = runs ? letter : letter.toUpperCase();
    }
    return `${read}${write}${execute}`;
  });
  return letters.join('');
}

/**
 * Whether a folder would lose its owner's execute, which is what lets a
 * folder be opened, going from `before` to `after`.
 */
export function losesOwnerExecute(isFolder: boolean, before: number, after: number): boolean {
  return isFolder && (before & OWNER_EXECUTE) !== 0 && (after & OWNER_EXECUTE) === 0;
}
