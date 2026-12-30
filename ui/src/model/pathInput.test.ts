import { describe, expect, it } from 'vitest';
import { typedPath } from './pathInput';

const HOME = '/home/justin';

/** Reads `text` as typed in a pane showing `current`, and gives the path it opens. */
function opens(text: string, current = HOME, home = HOME): string {
  const result = typedPath(text, { home, current });
  if (!result.ok) {
    throw new Error(`${JSON.stringify(text)} was refused: ${result.reason}`);
  }
  return result.path;
}

/** Reads `text` as typed in a pane showing `current`, and gives why it was refused. */
function refused(text: string, current = HOME, home = HOME): string {
  const result = typedPath(text, { home, current });
  if (result.ok) {
    throw new Error(`${JSON.stringify(text)} was read as ${result.path}`);
  }
  expect(result.reason, JSON.stringify(text)).not.toBe('');
  return result.reason;
}

describe('typedPath', () => {
  describe('the text', () => {
    it('preserves trailing spaces on absolute and home-relative filenames', () => {
      expect(opens('/tmp/Inside ')).toBe('/tmp/Inside ');
      expect(opens('~/Inside ')).toBe('/home/justin/Inside ');
    });

    it('trims padded input', () => {
      expect(opens('  /etc  ')).toBe('/etc');
      expect(opens('\t~/Music\n')).toBe('/home/justin/Music');
      expect(opens(' docs ')).toBe('/home/justin/docs');
    });

    it('is refused when empty or blank', () => {
      expect(refused('')).toBe('Type a path.');
      expect(refused('   ')).toBe('Type a path.');
      expect(refused('\n\t')).toBe('Type a path.');
    });

    it('is refused when it holds a NUL', () => {
      expect(refused('/tmp/a\0b')).toMatch(/NUL/);
      expect(refused('a\0b')).toMatch(/NUL/);
    });

    it('gives a result of the expected shape', () => {
      expect(typedPath('/etc', { home: HOME, current: HOME })).toEqual({ ok: true, path: '/etc' });
      expect(typedPath('', { home: HOME, current: HOME })).toEqual({ ok: false, reason: 'Type a path.' });
    });
  });

  describe('~', () => {
    it('expands to home', () => {
      expect(opens('~')).toBe(HOME);
      expect(opens('~/')).toBe(HOME);
      expect(opens('~/Music/Café Del Mar')).toBe('/home/justin/Music/Café Del Mar');
    });

    it('is tidied after expanding', () => {
      expect(opens('~//Music/./Albums/')).toBe('/home/justin/Music/Albums');
      expect(opens('~/..')).toBe('/home');
      expect(opens('~/Music', HOME, `${HOME}/`)).toBe('/home/justin/Music');
    });

    it('expands the same wherever the pane is', () => {
      expect(opens('~/Music', 'remote://nas/photos')).toBe('/home/justin/Music');
      expect(opens('~', 'archive:///tmp/a.zip!/docs')).toBe(HOME);
    });

    it('is refused when home is not known', () => {
      expect(refused('~', HOME, '')).toBe('Your home folder isn’t known.');
      expect(refused('~/Music', HOME, 'relative/home')).toBe('Your home folder isn’t known.');
    });

    it('is refused for another user’s home', () => {
      expect(refused('~alice')).toMatch(/full path/);
      expect(refused('~alice/Music')).toMatch(/full path/);
    });

    it('is kept as a name when it is not the first character', () => {
      expect(opens('./~alice')).toBe('/home/justin/~alice');
      expect(opens('/tmp/~old')).toBe('/tmp/~old');
    });
  });

  describe('absolute paths', () => {
    it('are read as they are', () => {
      expect(opens('/')).toBe('/');
      expect(opens('/home/justin/Downloads')).toBe('/home/justin/Downloads');
    });

    it('lose repeated and trailing slashes', () => {
      expect(opens('//home///justin//')).toBe('/home/justin');
      expect(opens('///')).toBe('/');
    });

    it('have . and .. resolved, stopping at the root', () => {
      expect(opens('/home/./justin/../alice')).toBe('/home/alice');
      expect(opens('/..')).toBe('/');
      expect(opens('/a/../../b')).toBe('/b');
    });

    it('keep spaces, unicode and percent signs in names', () => {
      expect(opens('/home/justin/My Files/Café 日本/100% done')).toBe('/home/justin/My Files/Café 日本/100% done');
      expect(opens('/tmp/a%20b')).toBe('/tmp/a%20b');
    });

    it('ignore the current folder', () => {
      expect(opens('/etc', 'remote://nas/photos')).toBe('/etc');
      expect(opens('/etc', '')).toBe('/etc');
    });
  });

  describe('archive paths', () => {
    it('are read and written as the backend writes them', () => {
      expect(opens('archive:///tmp/a.zip!/')).toBe('archive:///tmp/a.zip!/');
      expect(opens('archive:///tmp/a.zip!/docs/2026/')).toBe('archive:///tmp/a.zip!/docs/2026');
      expect(opens('archive:///tmp/a.zip!/./docs//2026')).toBe('archive:///tmp/a.zip!/docs/2026');
      expect(opens('archive:///tmp/my%20files/%C3%BC.zip!/a b')).toBe('archive:///tmp/my%20files/%C3%BC.zip!/a b');
    });

    it('have an unescaped archive file escaped', () => {
      expect(opens('archive:///tmp/my files/ü.zip!/')).toBe('archive:///tmp/my%20files/%C3%BC.zip!/');
    });

    it('take the scheme in any case', () => {
      expect(opens('ARCHIVE:///tmp/a.zip!/x')).toBe('archive:///tmp/a.zip!/x');
    });

    it('are refused when parseLocation can’t read them', () => {
      for (const text of [
        'archive:///tmp/a.zip',
        'archive://',
        'archive://relative/a.zip!/',
        'archive:///tmp/a.zip!/../escape',
        'archive:///tmp/%zz.zip!/',
        'archive:///!/',
      ]) {
        expect(refused(text), text).toMatch(/archive:\/\/\//);
      }
    });
  });

  describe('remote paths', () => {
    it('are read and written as the backend writes them', () => {
      expect(opens('remote://nas')).toBe('remote://nas/');
      expect(opens('remote://nas/')).toBe('remote://nas/');
      expect(opens('remote://nas/photos/2026/')).toBe('remote://nas/photos/2026');
      expect(opens('remote://nas/My Files/100%')).toBe('remote://nas/My Files/100%');
    });

    it('take the scheme in any case, keeping the id’s', () => {
      expect(opens('Remote://NAS/photos')).toBe('remote://NAS/photos');
    });

    it('are refused without a remote id', () => {
      expect(refused('remote://')).toMatch(/remote:\/\/name/);
      expect(refused('remote:///photos')).toMatch(/remote:\/\/name/);
    });
  });

  describe('other schemes', () => {
    it('are refused, naming the scheme', () => {
      expect(refused('smb://nas/share')).toBe('Phyle can’t open smb:// addresses.');
      expect(refused('https://example.com/files')).toBe('Phyle can’t open https:// addresses.');
      expect(refused('SFTP://host/x')).toBe('Phyle can’t open sftp:// addresses.');
    });
  });

  describe('file:// URLs', () => {
    it('become plain paths, percent-decoded', () => {
      expect(opens('file:///home/justin/My%20Files')).toBe('/home/justin/My Files');
      expect(opens('file:///tmp/caf%C3%A9/%E6%97%A5%E6%9C%AC')).toBe('/tmp/café/日本');
      expect(opens('file:///tmp/100%25%20done')).toBe('/tmp/100% done');
      expect(opens('file:///tmp/caf%c3%a9')).toBe('/tmp/café');
      expect(opens('file:///tmp/raw space/日本')).toBe('/tmp/raw space/日本');
    });

    it('are tidied like local paths', () => {
      expect(opens('file:///')).toBe('/');
      expect(opens('file:///tmp//a/./b/../c/')).toBe('/tmp/a/c');
      expect(opens('file:///tmp/a%2Fb')).toBe('/tmp/a/b');
    });

    it('may name localhost, or leave out the host', () => {
      expect(opens('file://localhost/tmp/x')).toBe('/tmp/x');
      expect(opens('file://LocalHost/tmp/x')).toBe('/tmp/x');
      expect(opens('file:/tmp/x')).toBe('/tmp/x');
    });

    it('take the scheme in any case', () => {
      expect(opens('FILE:///tmp/x')).toBe('/tmp/x');
    });

    it('ignore the current folder', () => {
      expect(opens('file:///etc', 'remote://nas/')).toBe('/etc');
    });

    it('are refused for another computer', () => {
      expect(refused('file://server/share/x')).toBe('Phyle opens file:// URLs only on this computer.');
    });

    it('are refused without a path', () => {
      expect(refused('file://')).toBe('That file:// URL has no path.');
      expect(refused('file://localhost')).toBe('That file:// URL has no path.');
    });

    it('are refused with a broken escape or one that decodes to NUL', () => {
      for (const text of ['file:///tmp/%zz', 'file:///tmp/100%', 'file:///tmp/%4', 'file:///tmp/%FF', 'file:///tmp/%C3']) {
        expect(refused(text), text).toBe('That file:// URL has a broken % escape.');
      }
      expect(refused('file:///tmp/a%00b')).toMatch(/NUL/);
    });

    it('are only read as URLs with a slash after file:', () => {
      expect(opens('file:notes')).toBe('/home/justin/file:notes');
    });
  });

  describe('relative paths', () => {
    it('start from a local folder', () => {
      expect(opens('docs')).toBe('/home/justin/docs');
      expect(opens('docs/2026')).toBe('/home/justin/docs/2026');
      expect(opens('etc', '/')).toBe('/etc');
      expect(opens('a b/Café 日本/100%')).toBe('/home/justin/a b/Café 日本/100%');
    });

    it('skip empty and . parts', () => {
      expect(opens('./docs/./2026/')).toBe('/home/justin/docs/2026');
      expect(opens('docs//2026')).toBe('/home/justin/docs/2026');
      expect(opens('.')).toBe(HOME);
    });

    it('climb with ..', () => {
      expect(opens('..')).toBe('/home');
      expect(opens('../..')).toBe('/');
      expect(opens('../alice/docs')).toBe('/home/alice/docs');
      expect(opens('docs/../music')).toBe('/home/justin/music');
    });

    it('are refused when .. climbs above the root', () => {
      expect(refused('../../..')).toBe('There’s no folder above “/”.');
      expect(refused('..', '/')).toBe('There’s no folder above “/”.');
    });

    it('start from a tidied current folder', () => {
      expect(opens('docs', '/home//justin/')).toBe('/home/justin/docs');
      expect(opens('docs', '~')).toBe('/home/justin/docs');
    });

    it('start from inside an archive, and climb out of it', () => {
      expect(opens('docs/2026', 'archive:///tmp/a%20b.zip!/')).toBe('archive:///tmp/a%20b.zip!/docs/2026');
      expect(opens('2026', 'archive:///tmp/a.zip!/docs')).toBe('archive:///tmp/a.zip!/docs/2026');
      expect(opens('..', 'archive:///tmp/a.zip!/docs')).toBe('archive:///tmp/a.zip!/');
      expect(opens('..', 'archive:///tmp/a.zip!/')).toBe('/tmp');
      expect(opens('../../other', 'archive:///tmp/a.zip!/docs')).toBe('/tmp/other');
    });

    it('start from a remote folder, stopping at its root', () => {
      expect(opens('photos/2026', 'remote://nas/')).toBe('remote://nas/photos/2026');
      expect(opens('2026', 'remote://nas/photos')).toBe('remote://nas/photos/2026');
      expect(opens('..', 'remote://nas/photos/2026')).toBe('remote://nas/photos');
      expect(opens('..', 'remote://nas/photos')).toBe('remote://nas/');
      expect(refused('..', 'remote://nas/')).toBe('There’s no folder above “nas”.');
      expect(refused('photos/../..', 'remote://nas')).toBe('There’s no folder above “nas”.');
    });

    it('are refused when the current folder is no location', () => {
      expect(refused('docs', '')).toBe('The current folder isn’t known; type a full path.');
      expect(refused('..', 'relative/folder')).toBe('The current folder isn’t known; type a full path.');
    });
  });
});
