import { describe, expect, it } from 'vitest';
import { previewKind, textLanguage } from './previewKind';

const file = (name: string) => ({ name, kind: 'file' });

describe('previewKind', () => {
  it('sorts files by what a preview can show', () => {
    expect(previewKind({ name: 'photos', kind: 'directory' })).toBe('folder');
    expect(previewKind(file('IMG_0001.JPG'))).toBe('image');
    expect(previewKind(file('clip.mkv'))).toBe('video');
    expect(previewKind(file('song.flac'))).toBe('audio');
    expect(previewKind(file('manual.pdf'))).toBe('pdf');
    expect(previewKind(file('notes.md'))).toBe('text');
    expect(previewKind(file('Makefile'))).toBe('text');
    expect(previewKind(file('archive.tar.gz'))).toBe('other');
    expect(previewKind(file('.bashrc'))).toBe('other');
  });
});

describe('textLanguage', () => {
  it('names the highlighting language, or none', () => {
    expect(textLanguage('main.rs')).toBe('rust');
    expect(textLanguage('flake.nix')).toBe('nix');
    expect(textLanguage('Dockerfile')).toBe('dockerfile');
    expect(textLanguage('notes.txt')).toBeNull();
  });
});
