import { describe, expect, it } from 'vitest';
import {
  breadcrumbs,
  childPath,
  extensionOf,
  formatLocation,
  fullLocation,
  isSameOrInside,
  matchingFolder,
  nameOf,
  parentOf,
  parseLocation,
  shortcutName,
  type Location,
} from './paths';

const HOME = '/home/justin';

describe('matchingFolder', () => {
  it.each([
    ['/work', '/work', 'remote://nas/', 'remote://nas/'],
    ['/a/夏 24', '/', 'remote://nas/photos', 'remote://nas/photos/a/夏 24'],
    ['remote://nas/a/b', 'remote://nas', '/', '/a/b'],
    ['remote://one/a/b', 'remote://one/a', 'remote://two/x', 'remote://two/x/b'],
    ['/work/June', '/work', '/tmp/backup', '/tmp/backup/June'],
    ['/workshop', '/work', '/tmp', null],
    ['remote://other/a', 'remote://nas', '/tmp', null],
    ['remote://nas/../outside', 'remote://nas/', '/tmp', null],
    ['archive:///work/a.zip!/inside', '/work', '/tmp', null],
    ['/work', '/', 'archive:///a.zip!/', null],
  ])('maps %s from %s to %s', (path, from, to, expected) => {
    expect(matchingFolder(path, from, to)).toBe(expected);
  });
});

describe('fullLocation', () => {
  it('expands ~ and tidies the path, and leaves what it can’t read', () => {
    expect(fullLocation('~', HOME)).toBe(HOME);
    expect(fullLocation('~/Downloads/', HOME)).toBe(`${HOME}/Downloads`);
    expect(fullLocation('/srv//media', HOME)).toBe('/srv/media');
    expect(fullLocation('remote://nas/media', HOME)).toBe('remote://nas/media');
    expect(fullLocation('~/Music', '')).toBe('~/Music');
  });
});

describe('shortcutName', () => {
  it.each([
    ['~', 'Home'],
    [HOME + '/', 'Home'],
    ['~/Downloads', 'Downloads'],
    ['/', '/'],
    ['/mnt/unplugged/Photos/', 'Photos'],
    ['/missing/report.pdf', 'report.pdf'],
    ['archive:///tmp/A%20B.zip!/', 'A B.zip'],
    ['archive:///tmp/A%20B.zip!/docs', 'docs'],
    ['remote://nas/media/tracks.flac', 'tracks.flac'],
    ['remote://unknown/', 'unknown'],
  ])('labels %s as %s', (path, label) => {
    expect(shortcutName(path, HOME)).toBe(label);
  });
});

describe('parseLocation', () => {
  describe('local paths', () => {
    it('reads an absolute path as it is', () => {
      expect(parseLocation('/home/justin/Downloads')).toEqual({ kind: 'local', path: '/home/justin/Downloads' });
    });

    it('reads the root', () => {
      expect(parseLocation('/')).toEqual({ kind: 'local', path: '/' });
    });

    it('drops trailing and repeated slashes', () => {
      expect(parseLocation('/home/justin/')).toEqual({ kind: 'local', path: '/home/justin' });
      expect(parseLocation('//home///justin//')).toEqual({ kind: 'local', path: '/home/justin' });
      expect(parseLocation('///')).toEqual({ kind: 'local', path: '/' });
    });

    it('resolves . and .. by name, stopping at the root', () => {
      expect(parseLocation('/home/./justin/../alice')).toEqual({ kind: 'local', path: '/home/alice' });
      expect(parseLocation('/..')).toEqual({ kind: 'local', path: '/' });
      expect(parseLocation('/a/../../b')).toEqual({ kind: 'local', path: '/b' });
    });

    it('keeps spaces, unicode and percent signs in names', () => {
      expect(parseLocation('/home/justin/My Files/Café 日本/100% done')).toEqual({
        kind: 'local',
        path: '/home/justin/My Files/Café 日本/100% done',
      });
      expect(parseLocation('/tmp/a%20b')).toEqual({ kind: 'local', path: '/tmp/a%20b' });
    });

    it('expands ~ when given a home', () => {
      expect(parseLocation('~', HOME)).toEqual({ kind: 'local', path: HOME });
      expect(parseLocation('~/', HOME)).toEqual({ kind: 'local', path: HOME });
      expect(parseLocation('~/Music/Café', HOME)).toEqual({ kind: 'local', path: '/home/justin/Music/Café' });
      expect(parseLocation('~/Music', '/home/justin/')).toEqual({ kind: 'local', path: '/home/justin/Music' });
    });

    it('refuses ~ with no home, and another user’s ~', () => {
      expect(parseLocation('~')).toBeNull();
      expect(parseLocation('~/Music')).toBeNull();
      expect(parseLocation('~/Music', 'relative/home')).toBeNull();
      expect(parseLocation('~alice/Music', HOME)).toBeNull();
    });

    it('refuses relative and empty paths', () => {
      expect(parseLocation('')).toBeNull();
      expect(parseLocation('home/justin')).toBeNull();
      expect(parseLocation(' /home')).toBeNull();
      expect(parseLocation('./a')).toBeNull();
    });
  });

  describe('archive entries', () => {
    it('reads the archive root', () => {
      expect(parseLocation('archive:///tmp/a.zip!/')).toEqual({ kind: 'archive', file: '/tmp/a.zip', inner: '' });
    });

    it('decodes the file part but not the inner path', () => {
      expect(
        parseLocation('archive:///tmp/my%20files/100%25%20done%21%231/%C3%BC.zip!/dir one/ünï #2/file!.txt'),
      ).toEqual({
        kind: 'archive',
        file: '/tmp/my files/100% done!#1/ü.zip',
        inner: 'dir one/ünï #2/file!.txt',
      });
      expect(parseLocation('archive:///tmp/a.zip!/a%20b')).toEqual({ kind: 'archive', file: '/tmp/a.zip', inner: 'a%20b' });
      expect(parseLocation('archive:///tmp/per%25cent.7z!/100%/x%41')).toEqual({
        kind: 'archive',
        file: '/tmp/per%cent.7z',
        inner: '100%/x%41',
      });
    });

    it('accepts lowercase escapes and raw unicode in the file part', () => {
      expect(parseLocation('archive:///tmp/%c3%a9.zip!/')).toEqual({ kind: 'archive', file: '/tmp/é.zip', inner: '' });
      expect(parseLocation('archive:///tmp/日本.zip!/x')).toEqual({ kind: 'archive', file: '/tmp/日本.zip', inner: 'x' });
    });

    it('splits at the first !/, since a ! in the file part is escaped', () => {
      expect(parseLocation('archive:///tmp/odd%21/name.zip!/a!/b')).toEqual({
        kind: 'archive',
        file: '/tmp/odd!/name.zip',
        inner: 'a!/b',
      });
    });

    it('tidies the inner path as the backend does', () => {
      const entry = (inner: string): Location => ({ kind: 'archive', file: '/tmp/a.zip', inner });
      expect(parseLocation('archive:///tmp/a.zip!/./a//b/')).toEqual(entry('a/b'));
      expect(parseLocation('archive:///tmp/a.zip!/a\\b')).toEqual(entry('a/b'));
      expect(parseLocation('archive:///tmp/a.zip!/  spaced  / name ')).toEqual(entry('spaced/name'));
      expect(parseLocation('archive:///tmp/a.zip!//')).toEqual(entry(''));
    });

    it('tidies the archive file’s path', () => {
      expect(parseLocation('archive:///tmp//x/../a.zip/!/b')).toEqual({ kind: 'archive', file: '/tmp/a.zip', inner: 'b' });
    });

    it('refuses a .. in the inner path', () => {
      expect(parseLocation('archive:///tmp/a.zip!/../escape')).toBeNull();
      expect(parseLocation('archive:///tmp/a.zip!/a/../b')).toBeNull();
    });

    it('refuses malformed escapes and bytes that are not UTF-8', () => {
      for (const file of ['%', '%4', '/abc%', '/abc%4', '/%zz', '/%g0', '/%0g', '/%%41', '/% 1', '/%FF', '/%C3']) {
        expect(parseLocation(`archive://${file}!/`), file).toBeNull();
      }
    });

    it('refuses a blank, relative or root file part', () => {
      expect(parseLocation('archive://!/x')).toBeNull();
      expect(parseLocation('archive://%20%20!/')).toBeNull();
      expect(parseLocation('archive://relative/a.zip!/')).toBeNull();
      expect(parseLocation('archive:///!/')).toBeNull();
    });

    it('refuses a URI with no !/ separator', () => {
      expect(parseLocation('archive:///tmp/a.zip')).toBeNull();
      expect(parseLocation('archive:///tmp/a.zip!')).toBeNull();
      expect(parseLocation('archive://')).toBeNull();
    });
  });

  describe('remote entries', () => {
    it('reads the id and the path', () => {
      expect(parseLocation('remote://nas/photos/2026')).toEqual({ kind: 'remote', remoteId: 'nas', path: 'photos/2026' });
    });

    it('reads the root with or without a slash', () => {
      expect(parseLocation('remote://nas/')).toEqual({ kind: 'remote', remoteId: 'nas', path: '' });
      expect(parseLocation('remote://nas')).toEqual({ kind: 'remote', remoteId: 'nas', path: '' });
      expect(parseLocation('remote://nas///')).toEqual({ kind: 'remote', remoteId: 'nas', path: '' });
    });

    it('trims leading and trailing slashes, keeping spaces and inner slashes', () => {
      expect(parseLocation('remote://nas//photos/2026//')).toEqual({ kind: 'remote', remoteId: 'nas', path: 'photos/2026' });
      expect(parseLocation('remote://nas/  photos  ')).toEqual({ kind: 'remote', remoteId: 'nas', path: '  photos  ' });
      expect(parseLocation('remote://nas/a//b')).toEqual({ kind: 'remote', remoteId: 'nas', path: 'a//b' });
    });

    it('keeps spaces, unicode and percent signs as written', () => {
      expect(parseLocation('remote://nas/My Files/100%/日本 é')).toEqual({
        kind: 'remote',
        remoteId: 'nas',
        path: 'My Files/100%/日本 é',
      });
    });

    it('refuses an empty id', () => {
      expect(parseLocation('remote://')).toBeNull();
      expect(parseLocation('remote:///photos')).toBeNull();
    });
  });
});

describe('formatLocation', () => {
  it('writes local paths tidied', () => {
    expect(formatLocation({ kind: 'local', path: '/' })).toBe('/');
    expect(formatLocation({ kind: 'local', path: '/home/justin/' })).toBe('/home/justin');
  });

  it('escapes the archive file part as the backend does', () => {
    expect(
      formatLocation({ kind: 'archive', file: '/tmp/my files/100% done!#1/ü.zip', inner: 'dir one/ünï #2/file!.txt' }),
    ).toBe('archive:///tmp/my%20files/100%25%20done%21%231/%C3%BC.zip!/dir one/ünï #2/file!.txt');
    expect(formatLocation({ kind: 'archive', file: '/tmp/a b~c_d-e.f.zip', inner: '' })).toBe(
      'archive:///tmp/a%20b~c_d-e.f.zip!/',
    );
    expect(formatLocation({ kind: 'archive', file: '/tmp/semi;colon?query=1&x.zip', inner: '' })).toBe(
      'archive:///tmp/semi%3Bcolon%3Fquery%3D1%26x.zip!/',
    );
    expect(formatLocation({ kind: 'archive', file: "/tmp/!*'()+,.zip", inner: '' })).toBe(
      'archive:///tmp/%21%2A%27%28%29%2B%2C.zip!/',
    );
    expect(formatLocation({ kind: 'archive', file: '/tmp/日本.zip', inner: '' })).toBe(
      'archive:///tmp/%E6%97%A5%E6%9C%AC.zip!/',
    );
  });

  it('tidies the inner path, and writes one that climbs out as given, which no reader takes', () => {
    expect(formatLocation({ kind: 'archive', file: '/tmp/a.zip', inner: '/a//b/./c/' })).toBe('archive:///tmp/a.zip!/a/b/c');
    const climbing = formatLocation({ kind: 'archive', file: '/tmp/a.zip', inner: 'a/../b' });
    expect(climbing).toBe('archive:///tmp/a.zip!/a/../b');
    expect(parseLocation(climbing)).toBeNull();
  });

  it('writes remote roots with a trailing slash and other paths without', () => {
    expect(formatLocation({ kind: 'remote', remoteId: 'nas', path: '' })).toBe('remote://nas/');
    expect(formatLocation({ kind: 'remote', remoteId: 'nas', path: 'a/b' })).toBe('remote://nas/a/b');
    expect(formatLocation({ kind: 'remote', remoteId: 'nas', path: '/a/b/' })).toBe('remote://nas/a/b');
  });

  it('is the inverse of parseLocation', () => {
    const locations: Location[] = [
      { kind: 'local', path: '/' },
      { kind: 'local', path: '/home/justin/My Files/Café 日本/100%' },
      { kind: 'archive', file: '/tmp/plain.zip', inner: '' },
      { kind: 'archive', file: '/tmp/plain.zip', inner: 'folder/sub folder/file.txt' },
      { kind: 'archive', file: '/tmp/odd!/name.zip', inner: 'a!/b' },
      { kind: 'archive', file: '/tmp/per%cent.7z', inner: '100%/x%41' },
      { kind: 'archive', file: '/tmp/hash#tag.tar', inner: '#/#' },
      { kind: 'archive', file: '/tmp/日本語 アーカイブ.tar.zst', inner: 'フォルダ/ファイル.txt' },
      { kind: 'archive', file: '/tmp/semi;colon?query=1&x.zip', inner: 'q?a=1&b#frag' },
      { kind: 'archive', file: '/tmp/a.zip!/b.zip', inner: 'c' },
      { kind: 'remote', remoteId: 'nas', path: '' },
      { kind: 'remote', remoteId: 'nas', path: 'My Files/100%/日本' },
    ];

    for (const location of locations) {
      const text = formatLocation(location);
      expect(parseLocation(text), text).toEqual(location);
      expect(formatLocation(parseLocation(text) as Location)).toBe(text);
    }
  });
});

describe('parentOf', () => {
  it('climbs local paths, stopping at the root', () => {
    expect(parentOf('/')).toBeNull();
    expect(parentOf('/home')).toBe('/');
    expect(parentOf('/home/justin')).toBe('/home');
    expect(parentOf('/home/justin/')).toBe('/home');
    expect(parentOf('/home/justin/My Files/Café')).toBe('/home/justin/My Files');
  });

  it('climbs inside an archive, then out to the folder holding it', () => {
    expect(parentOf('archive:///tmp/a.zip!/a/b')).toBe('archive:///tmp/a.zip!/a');
    expect(parentOf('archive:///tmp/a.zip!/a')).toBe('archive:///tmp/a.zip!/');
    expect(parentOf('archive:///tmp/a.zip!/a/b/')).toBe('archive:///tmp/a.zip!/a');
    expect(parentOf('archive:///tmp/a.zip!/')).toBe('/tmp');
    expect(parentOf('archive:///a.zip!/')).toBe('/');
    expect(parentOf('archive:///tmp/my%20files/%C3%BC.zip!/')).toBe('/tmp/my files');
  });

  it('climbs a remote, stopping at its root', () => {
    expect(parentOf('remote://nas/a/b')).toBe('remote://nas/a');
    expect(parentOf('remote://nas/a/b/')).toBe('remote://nas/a');
    expect(parentOf('remote://nas/a')).toBe('remote://nas/');
    expect(parentOf('remote://nas/')).toBeNull();
    expect(parentOf('remote://nas')).toBeNull();
  });

  it('gives null for a string that is no location', () => {
    expect(parentOf('relative/path')).toBeNull();
    expect(parentOf('~/Music')).toBeNull();
    expect(parentOf('archive:///tmp/a.zip!/../x')).toBeNull();
  });
});

describe('childPath', () => {
  it('joins local paths', () => {
    expect(childPath('/', 'etc')).toBe('/etc');
    expect(childPath('/home/justin', 'a b')).toBe('/home/justin/a b');
    expect(childPath('/home/justin/', 'Café 日本')).toBe('/home/justin/Café 日本');
    expect(childPath('/tmp', '100%')).toBe('/tmp/100%');
  });

  it('joins inside archives', () => {
    expect(childPath('archive:///tmp/a.zip!/', 'dir')).toBe('archive:///tmp/a.zip!/dir');
    expect(childPath('archive:///tmp/a.zip!/dir', 'file 1.txt')).toBe('archive:///tmp/a.zip!/dir/file 1.txt');
    expect(childPath('archive:///tmp/a%20b.zip!/dir/', '100%')).toBe('archive:///tmp/a%20b.zip!/dir/100%');
  });

  it('joins on remotes', () => {
    expect(childPath('remote://nas/', 'photos')).toBe('remote://nas/photos');
    expect(childPath('remote://nas', 'photos')).toBe('remote://nas/photos');
    expect(childPath('remote://nas/photos/', '2026')).toBe('remote://nas/photos/2026');
  });

  it('refuses names that are not a single plain name', () => {
    for (const name of ['', '.', '..', 'a/b', '/', 'a\0b']) {
      expect(childPath('/home', name), JSON.stringify(name)).toBeNull();
    }
  });

  it('refuses a folder that is no location', () => {
    expect(childPath('relative', 'a')).toBeNull();
    expect(childPath('remote://', 'a')).toBeNull();
  });
});

describe('nameOf', () => {
  it('names local paths', () => {
    expect(nameOf('/')).toBe('/');
    expect(nameOf('/home')).toBe('home');
    expect(nameOf('/home/justin/')).toBe('justin');
    expect(nameOf('/home/justin/Café 日本.txt')).toBe('Café 日本.txt');
  });

  it('names archive entries, and the archive file at its root', () => {
    expect(nameOf('archive:///tmp/a%20b.zip!/')).toBe('a b.zip');
    expect(nameOf('archive:///tmp/a.zip!/dir/file!.txt')).toBe('file!.txt');
    expect(nameOf('archive:///tmp/a.zip!/dir/')).toBe('dir');
  });

  it('names remote entries, and the remote id at its root', () => {
    expect(nameOf('remote://nas/')).toBe('nas');
    expect(nameOf('remote://nas')).toBe('nas');
    expect(nameOf('remote://nas/photos/2026/')).toBe('2026');
  });

  it('falls back to the last part of a string that is no location', () => {
    expect(nameOf('relative/thing/')).toBe('thing');
    expect(nameOf('thing')).toBe('thing');
    expect(nameOf('~')).toBe('~');
    expect(nameOf('')).toBe('');
  });
});

describe('isSameOrInside', () => {
  it('compares local paths by whole names', () => {
    expect(isSameOrInside('/a/b', '/a/b')).toBe(true);
    expect(isSameOrInside('/a/b/c', '/a/b')).toBe(true);
    expect(isSameOrInside('/a/bc', '/a/b')).toBe(false);
    expect(isSameOrInside('/a/b', '/a/bc')).toBe(false);
    expect(isSameOrInside('/a', '/a/b')).toBe(false);
    expect(isSameOrInside('/a/b/', '/a/b')).toBe(true);
    expect(isSameOrInside('/a/b', '/a/b/')).toBe(true);
    expect(isSameOrInside('/My Files/é', '/My Files')).toBe(true);
  });

  it('finds everything inside the root', () => {
    expect(isSameOrInside('/', '/')).toBe(true);
    expect(isSameOrInside('/a/b', '/')).toBe(true);
    expect(isSameOrInside('archive:///tmp/a.zip!/x', '/')).toBe(true);
  });

  it('compares entries of the same archive by inner path', () => {
    expect(isSameOrInside('archive:///tmp/a.zip!/dir/sub', 'archive:///tmp/a.zip!/dir')).toBe(true);
    expect(isSameOrInside('archive:///tmp/a.zip!/dir', 'archive:///tmp/a.zip!/dir/')).toBe(true);
    expect(isSameOrInside('archive:///tmp/a.zip!/dirx', 'archive:///tmp/a.zip!/dir')).toBe(false);
    expect(isSameOrInside('archive:///tmp/a.zip!/dir', 'archive:///tmp/a.zip!/')).toBe(true);
    expect(isSameOrInside('archive:///tmp/a.zip!/', 'archive:///tmp/a.zip!/dir')).toBe(false);
    expect(isSameOrInside('archive:///tmp/a.zip!/dir', 'archive:///tmp/b.zip!/')).toBe(false);
  });

  it('finds archive entries inside the folders holding the archive file', () => {
    expect(isSameOrInside('archive:///tmp/a.zip!/x', '/tmp')).toBe(true);
    expect(isSameOrInside('archive:///tmp/a.zip!/', '/tmp/a.zip')).toBe(true);
    expect(isSameOrInside('archive:///tmp/a.zip!/x', '/tm')).toBe(false);
    expect(isSameOrInside('archive:///tmp/a.zip!/x', '/tmp/a.zi')).toBe(false);
    expect(isSameOrInside('/tmp/a.zip', 'archive:///tmp/a.zip!/')).toBe(false);
  });

  it('compares remote paths by id and whole names', () => {
    expect(isSameOrInside('remote://nas/a/b', 'remote://nas/a')).toBe(true);
    expect(isSameOrInside('remote://nas/a', 'remote://nas/a/')).toBe(true);
    expect(isSameOrInside('remote://nas/ab', 'remote://nas/a')).toBe(false);
    expect(isSameOrInside('remote://nas/a', 'remote://nas/')).toBe(true);
    expect(isSameOrInside('remote://nas/', 'remote://nas')).toBe(true);
    expect(isSameOrInside('remote://nas2/a', 'remote://nas/')).toBe(false);
    expect(isSameOrInside('remote://nas/a', '/')).toBe(false);
    expect(isSameOrInside('/a', 'remote://nas/')).toBe(false);
  });

  it('is false when either string is no location', () => {
    expect(isSameOrInside('a/b', 'a')).toBe(false);
    expect(isSameOrInside('/a/b', 'remote://')).toBe(false);
  });
});

describe('extensionOf', () => {
  it('gives the lowercase part after the last dot', () => {
    expect(extensionOf('photo.JPG')).toBe('jpg');
    expect(extensionOf('archive.tar.gz')).toBe('gz');
    expect(extensionOf('My File.Tar.GZ')).toBe('gz');
    expect(extensionOf('.config.json')).toBe('json');
    expect(extensionOf('café.ÉTÉ')).toBe('été');
    expect(extensionOf('100%.txt')).toBe('txt');
  });

  it('gives none for dotfiles, trailing dots and names without a dot', () => {
    expect(extensionOf('.bashrc')).toBe('');
    expect(extensionOf('..hidden')).toBe('');
    expect(extensionOf('a.')).toBe('');
    expect(extensionOf('README')).toBe('');
    expect(extensionOf('.')).toBe('');
    expect(extensionOf('..')).toBe('');
    expect(extensionOf('')).toBe('');
  });
});

describe('breadcrumbs', () => {
  it('starts outside home at the root', () => {
    expect(breadcrumbs('/', HOME)).toEqual([{ label: '/', path: '/' }]);
    expect(breadcrumbs('/etc/nginx/', HOME)).toEqual([
      { label: '/', path: '/' },
      { label: 'etc', path: '/etc' },
      { label: 'nginx', path: '/etc/nginx' },
    ]);
  });

  it('starts inside home at the home folder’s name', () => {
    expect(breadcrumbs(HOME, HOME)).toEqual([{ label: 'justin', path: HOME }]);
    expect(breadcrumbs('/home/justin/Music/Café Del Mar/', HOME)).toEqual([
      { label: 'justin', path: HOME },
      { label: 'Music', path: '/home/justin/Music' },
      { label: 'Café Del Mar', path: '/home/justin/Music/Café Del Mar' },
    ]);
  });

  it('treats a sibling with a longer name as outside home', () => {
    expect(breadcrumbs('/home/justinx/a', HOME)).toEqual([
      { label: '/', path: '/' },
      { label: 'home', path: '/home' },
      { label: 'justinx', path: '/home/justinx' },
      { label: 'a', path: '/home/justinx/a' },
    ]);
    expect(breadcrumbs('/home', HOME)).toEqual([
      { label: '/', path: '/' },
      { label: 'home', path: '/home' },
    ]);
  });

  it('reads ~ and a home with a trailing slash', () => {
    expect(breadcrumbs('~/Music', `${HOME}/`)).toEqual([
      { label: 'justin', path: HOME },
      { label: 'Music', path: '/home/justin/Music' },
    ]);
  });

  it('shows no Home crumb when home is no folder', () => {
    expect(breadcrumbs('/home/justin', '')).toEqual([
      { label: '/', path: '/' },
      { label: 'home', path: '/home' },
      { label: 'justin', path: '/home/justin' },
    ]);
  });

  it('shows an archive file’s crumbs, opening its root, then the inner folders', () => {
    expect(breadcrumbs('archive:///home/justin/Downloads/a%20b.zip!/docs/2026/', HOME)).toEqual([
      { label: 'justin', path: HOME },
      { label: 'Downloads', path: '/home/justin/Downloads' },
      { label: 'a b.zip', path: 'archive:///home/justin/Downloads/a%20b.zip!/' },
      { label: 'docs', path: 'archive:///home/justin/Downloads/a%20b.zip!/docs' },
      { label: '2026', path: 'archive:///home/justin/Downloads/a%20b.zip!/docs/2026' },
    ]);
    expect(breadcrumbs('archive:///tmp/x.zip!/', HOME)).toEqual([
      { label: '/', path: '/' },
      { label: 'tmp', path: '/tmp' },
      { label: 'x.zip', path: 'archive:///tmp/x.zip!/' },
    ]);
  });

  it('starts remote paths at the remote id', () => {
    expect(breadcrumbs('remote://nas', HOME)).toEqual([{ label: 'nas', path: 'remote://nas/' }]);
    expect(breadcrumbs('remote://nas/photos/2026 trip/', HOME)).toEqual([
      { label: 'nas', path: 'remote://nas/' },
      { label: 'photos', path: 'remote://nas/photos' },
      { label: '2026 trip', path: 'remote://nas/photos/2026 trip' },
    ]);
    expect(breadcrumbs('remote://nas/a//b', HOME)).toEqual([
      { label: 'nas', path: 'remote://nas/' },
      { label: 'a', path: 'remote://nas/a' },
      { label: 'b', path: 'remote://nas/a//b' },
    ]);
  });

  it('gives no crumbs for a string that is no location', () => {
    expect(breadcrumbs('relative', HOME)).toEqual([]);
    expect(breadcrumbs('archive:///tmp/a.zip!/../x', HOME)).toEqual([]);
  });
});
