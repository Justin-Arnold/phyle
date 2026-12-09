import { describe, expect, it } from 'vitest';
import { formatDuration, imageShape, lineCount, typeLabel } from './details';

describe('typeLabel', () => {
  it('names the type from the kind and extension', () => {
    expect(typeLabel({ name: 'photos', kind: 'directory' })).toBe('Folder');
    expect(typeLabel({ name: 'photos', kind: 'directory', isSymlink: true })).toBe('Link to a folder');
    expect(typeLabel({ name: 'a.png', kind: 'file' })).toBe('PNG image');
    expect(typeLabel({ name: 'notes.md', kind: 'file' })).toBe('MD text');
    expect(typeLabel({ name: 'Makefile', kind: 'file' })).toBe('Text');
    expect(typeLabel({ name: 'manual.pdf', kind: 'file' })).toBe('PDF document');
    expect(typeLabel({ name: 'backup.tar.zst', kind: 'file' })).toBe('ZST file');
    expect(typeLabel({ name: 'blob', kind: 'file' })).toBe('File');
  });
});

describe('imageShape', () => {
  it('gives the size, the ratio and the megapixels', () => {
    expect(imageShape(1920, 1080)).toBe('1920 × 1080 (16:9, 2.1 MP)');
    expect(imageShape(100, 100)).toBe('100 × 100 (1:1)');
    expect(imageShape(1001, 997)).toBe('1001 × 997 (1.00:1, 1.0 MP)');
    expect(imageShape(0, 10)).toBe('');
  });
});

describe('formatDuration', () => {
  it('writes minutes and seconds, with hours when there are any', () => {
    expect(formatDuration(42.4)).toBe('0:42');
    expect(formatDuration(725)).toBe('12:05');
    expect(formatDuration(3729)).toBe('1:02:09');
    expect(formatDuration(Number.POSITIVE_INFINITY)).toBe('');
    expect(formatDuration(null)).toBe('');
  });
});

describe('lineCount', () => {
  it('counts lines, with or without a final newline', () => {
    expect(lineCount('')).toBe(0);
    expect(lineCount('one')).toBe(1);
    expect(lineCount('one\ntwo\n')).toBe(2);
    expect(lineCount('one\ntwo\nthree')).toBe(3);
  });
});
