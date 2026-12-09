import { describe, expect, it } from 'vitest';
import { parseLocation } from './paths';
import { archiveFormatOf, archiveName, archiveRoot, archiveStem, formatTakesPassword } from './archives';

describe('archiveFormatOf', () => {
  it('reads the endings the backend reads, case ignored', () => {
    expect(archiveFormatOf('photos.ZIP')).toBe('zip');
    expect(archiveFormatOf('src.tar.gz')).toBe('tarGz');
    expect(archiveFormatOf('src.tgz')).toBe('tarGz');
    expect(archiveFormatOf('src.tar.zst')).toBe('tarZst');
    expect(archiveFormatOf('src.tzst')).toBe('tarZst');
    expect(archiveFormatOf('plain.tar')).toBe('tar');
    expect(archiveFormatOf('backup.7z')).toBe('sevenZ');
  });

  it('is null for other files, and for a bare ending', () => {
    expect(archiveFormatOf('notes.txt')).toBeNull();
    expect(archiveFormatOf('.zip')).toBeNull();
    expect(archiveFormatOf('archive.gz')).toBeNull();
  });
});

describe('archive names', () => {
  it('drops and adds the ending', () => {
    expect(archiveStem('My Photos.TAR.GZ')).toBe('My Photos');
    expect(archiveStem('notes.txt')).toBe('notes.txt');
    expect(archiveName('My Photos', 'tarZst')).toBe('My Photos.tar.zst');
    expect(archiveName('x', 'sevenZ')).toBe('x.7z');
  });

  it('knows which formats take a password', () => {
    expect(formatTakesPassword('zip')).toBe(true);
    expect(formatTakesPassword('sevenZ')).toBe(true);
    expect(formatTakesPassword('tarGz')).toBe(false);
  });
});

describe('archiveRoot', () => {
  it('opens a local archive at its root', () => {
    const root = archiveRoot('/home/test/photos.zip');
    expect(root).not.toBeNull();
    expect(parseLocation(root ?? '')).toEqual({ kind: 'archive', file: '/home/test/photos.zip', inner: '' });
  });

  it('is null for other files and for remote archives', () => {
    expect(archiveRoot('/home/test/notes.txt')).toBeNull();
    expect(archiveRoot('remote://nas/photos.zip')).toBeNull();
  });
});
