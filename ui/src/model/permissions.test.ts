import { describe, expect, it } from 'vitest';
import {
  bitOf,
  bitsFromMode,
  formatOctal,
  losesOwnerExecute,
  modeFromBits,
  readOctal,
  specialBitOf,
  symbolicOf,
  withBit,
} from './permissions';

describe('bitsFromMode and modeFromBits', () => {
  it('reads each class’s rights', () => {
    expect(bitsFromMode(0o754)).toEqual({
      owner: { read: true, write: true, execute: true },
      group: { read: true, write: false, execute: true },
      others: { read: true, write: false, execute: false },
      setuid: false,
      setgid: false,
      sticky: false,
    });
  });

  it('reads setuid, setgid and sticky from the mode', () => {
    expect(bitsFromMode(0o4755)).toMatchObject({ setuid: true, setgid: false, sticky: false });
    expect(bitsFromMode(0o2755)).toMatchObject({ setuid: false, setgid: true, sticky: false });
    expect(bitsFromMode(0o1777)).toMatchObject({ setuid: false, setgid: false, sticky: true });
  });

  it('ignores the file type bits', () => {
    expect(modeFromBits(bitsFromMode(0o40755))).toBe(0o755);
  });

  it('goes back and forth for every mode', () => {
    for (let mode = 0; mode <= 0o7777; mode += 1) {
      expect(modeFromBits(bitsFromMode(mode))).toBe(mode);
    }
  });
});

describe('bits', () => {
  it('names each class’s right and each special bit', () => {
    expect(bitOf('owner', 'read')).toBe(0o400);
    expect(bitOf('group', 'write')).toBe(0o020);
    expect(bitOf('others', 'execute')).toBe(0o001);
    expect(specialBitOf('setuid')).toBe(0o4000);
    expect(specialBitOf('sticky')).toBe(0o1000);
  });

  it('turns one on or off', () => {
    expect(withBit(0o755, 0o020, true)).toBe(0o775);
    expect(withBit(0o755, 0o100, false)).toBe(0o655);
    expect(withBit(0o755, 0o4000, true)).toBe(0o4755);
    expect(withBit(0o755, 0o400, true)).toBe(0o755);
  });
});

describe('octal', () => {
  it('writes three digits, or four with a special bit', () => {
    expect(formatOctal(0o755)).toBe('755');
    expect(formatOctal(0o644)).toBe('644');
    expect(formatOctal(0o7)).toBe('007');
    expect(formatOctal(0)).toBe('000');
    expect(formatOctal(0o4755)).toBe('4755');
    expect(formatOctal(0o1777)).toBe('1777');
    expect(formatOctal(0o100644)).toBe('644');
  });

  it('reads 3 or 4 digits', () => {
    expect(readOctal('755')).toEqual({ ok: true, mode: 0o755 });
    expect(readOctal(' 640 ')).toEqual({ ok: true, mode: 0o640 });
    expect(readOctal('0755')).toEqual({ ok: true, mode: 0o755 });
    expect(readOctal('2775')).toEqual({ ok: true, mode: 0o2775 });
    expect(readOctal('7777')).toEqual({ ok: true, mode: 0o7777 });
  });

  it('says why other text can’t be read', () => {
    expect(readOctal('')).toEqual({ ok: false, reason: 'Type 3 or 4 octal digits, such as 755.' });
    expect(readOctal('75')).toEqual({ ok: false, reason: 'Type 3 or 4 digits, such as 755 or 4755.' });
    expect(readOctal('07555')).toMatchObject({ ok: false });
    expect(readOctal('785')).toEqual({ ok: false, reason: 'Octal digits go from 0 to 7.' });
    expect(readOctal('rwx')).toEqual({ ok: false, reason: 'Use only the digits 0 to 7.' });
    expect(readOctal('-755')).toMatchObject({ ok: false });
  });
});

describe('symbolicOf', () => {
  it('writes the nine letters', () => {
    expect(symbolicOf(0o755)).toBe('rwxr-xr-x');
    expect(symbolicOf(0o640)).toBe('rw-r-----');
    expect(symbolicOf(0)).toBe('---------');
    expect(symbolicOf(0o777)).toBe('rwxrwxrwx');
  });

  it('shows setuid and setgid as s, or S without execute', () => {
    expect(symbolicOf(0o4755)).toBe('rwsr-xr-x');
    expect(symbolicOf(0o4655)).toBe('rwSr-xr-x');
    expect(symbolicOf(0o2775)).toBe('rwxrwsr-x');
    expect(symbolicOf(0o2765)).toBe('rwxrwSr-x');
  });

  it('shows sticky as t, or T without others’ execute', () => {
    expect(symbolicOf(0o1777)).toBe('rwxrwxrwt');
    expect(symbolicOf(0o1776)).toBe('rwxrwxrwT');
    expect(symbolicOf(0o7000)).toBe('--S--S--T');
  });
});

describe('losesOwnerExecute', () => {
  it('warns when a folder’s owner loses execute', () => {
    expect(losesOwnerExecute(true, 0o755, 0o655)).toBe(true);
    expect(losesOwnerExecute(true, 0o700, 0o600)).toBe(true);
  });

  it('stays quiet for files, kept execute, and execute that was already off', () => {
    expect(losesOwnerExecute(false, 0o755, 0o644)).toBe(false);
    expect(losesOwnerExecute(true, 0o755, 0o700)).toBe(false);
    expect(losesOwnerExecute(true, 0o644, 0o600)).toBe(false);
    expect(losesOwnerExecute(true, 0o755, 0o155)).toBe(false);
  });
});
