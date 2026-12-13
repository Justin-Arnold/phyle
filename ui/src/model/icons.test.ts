import { describe, expect, it } from 'vitest';
import { deviceIcon, entryIcon, ICONS, placeIcon, trailIcon } from './icons';

const file = (name: string) => ({ name, kind: 'file' });

describe('entryIcon', () => {
  it('gives folders and links their own icons', () => {
    expect(entryIcon({ name: 'photos', kind: 'directory' })).toBe('folder');
    expect(entryIcon({ name: 'photos', kind: 'directory', isSymlink: true })).toBe('folder-symlink');
    expect(entryIcon({ name: 'broken', kind: 'symlink' })).toBe('link');
  });

  it('gives files the icon of their kind', () => {
    expect(entryIcon(file('a.PNG'))).toBe('file-image');
    expect(entryIcon(file('clip.mkv'))).toBe('file-video');
    expect(entryIcon(file('song.flac'))).toBe('file-music');
    expect(entryIcon(file('manual.pdf'))).toBe('file-text');
    expect(entryIcon(file('backup.tar.zst'))).toBe('file-archive');
    expect(entryIcon(file('photos.zip'))).toBe('file-archive');
    expect(entryIcon(file('blob'))).toBe('file');
  });

  it('tells code from prose and plain text', () => {
    expect(entryIcon(file('main.rs'))).toBe('file-code');
    expect(entryIcon(file('flake.nix'))).toBe('file-code');
    expect(entryIcon(file('Makefile'))).toBe('file-code');
    expect(entryIcon(file('notes.md'))).toBe('file-text');
    expect(entryIcon(file('todo.txt'))).toBe('file-text');
  });
});

describe('placeIcon', () => {
  const home = '/home/justin';

  it('knows home and its usual folders, given as ~ or in full', () => {
    expect(placeIcon('~', home)).toBe('house');
    expect(placeIcon(home, home)).toBe('house');
    expect(placeIcon('~/Downloads', home)).toBe('download');
    expect(placeIcon(`${home}/Desktop`, home)).toBe('monitor');
    expect(placeIcon(`${home}/Documents/`, home)).toBe('file-text');
    expect(placeIcon('~/Music', '')).toBe('music');
  });

  it('gives the root, remotes and other folders theirs', () => {
    expect(placeIcon('/', home)).toBe('hard-drive');
    expect(placeIcon('remote://nas/media', home)).toBe('server');
    expect(placeIcon(`${home}/code`, home)).toBe('folder');
    expect(placeIcon(`${home}/Downloads/old`, home)).toBe('folder');
    expect(placeIcon('/home/justinx/Music', home)).toBe('folder');
  });
});

describe('deviceIcon', () => {
  it('marks locked and removable drives', () => {
    expect(deviceIcon({ needsUnlock: true, isRemovable: true })).toBe('lock');
    expect(deviceIcon({ needsUnlock: false, isRemovable: true })).toBe('usb');
    expect(deviceIcon({ needsUnlock: false, isRemovable: false })).toBe('hard-drive');
  });
});

describe('trailIcon', () => {
  it('marks where a path’s crumbs begin', () => {
    const home = '/home/justin';
    expect(trailIcon(home, home)).toBe('house');
    expect(trailIcon('~/code', home)).toBe('house');
    expect(trailIcon('/etc/nixos', home)).toBe('hard-drive');
    expect(trailIcon('/home/justinx', home)).toBe('hard-drive');
    expect(trailIcon('remote://nas/media', home)).toBe('server');
    expect(trailIcon('archive:///home/justin/a.zip!/docs', home)).toBe('file-archive');
  });
});

describe('ICONS', () => {
  it('has an icon for every name', () => {
    for (const node of Object.values(ICONS)) {
      expect(node.length).toBeGreaterThan(0);
    }
  });
});
