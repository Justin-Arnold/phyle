import { describe, expect, it } from 'vitest';
import {
  buildRemote,
  defaultName,
  emptyValues,
  formProblems,
  PROVIDERS,
  readAddress,
  remoteId,
  serviceProblems,
  type FormValues,
  type ProviderId,
} from './remoteForm';

const form = (values: Partial<FormValues>): FormValues => ({ ...emptyValues(), ...values });

/** The config the form builds, failing the test when it has problems. */
function built(provider: ProviderId, values: Partial<FormValues>, name = '', taken: string[] = []) {
  const result = buildRemote(provider, form(values), name, new Set(taken));
  if (!result.ok) {
    throw new Error(`The form was refused: ${JSON.stringify(result.problems)}`);
  }
  return result.config;
}

describe('the providers', () => {
  it('offers the address and seven services, each with its fields', () => {
    expect(PROVIDERS.map((provider) => provider.label)).toEqual(['Server Address', 'SMB', 'SFTP', 'FTP/FTPS', 'WebDAV', 'S3', 'B2', 'Swift']);
    for (const provider of PROVIDERS) {
      expect(provider.fields.length, provider.id).toBeGreaterThan(0);
    }
  });

  it('shows passwords and keys as secrets', () => {
    const secrets = PROVIDERS.flatMap((provider) => provider.fields.filter((field) => field.kind === 'secret').map((field) => field.key));
    expect(new Set(secrets)).toEqual(new Set(['password', 'secretAccessKey', 'applicationKey', 'token']));
  });
});

describe('readAddress', () => {
  it('reads an SMB share, the folder inside it, and the login', () => {
    expect(readAddress('smb://justin:pw@nas:4450/media/photos/2024')).toEqual({
      ok: true,
      provider: 'smb',
      values: { host: 'nas', share: 'media', folder: 'photos/2024', username: 'justin', password: 'pw', port: '4450' },
    });
  });

  it('reads a domain written into the user, and Windows’ \\\\server\\share', () => {
    expect(readAddress('smb://HOME;justin@nas/media')).toMatchObject({ values: { domain: 'HOME', username: 'justin' } });
    expect(readAddress('\\\\nas\\media\\photos')).toMatchObject({ provider: 'smb', values: { host: 'nas', share: 'media', folder: 'photos' } });
    expect(readAddress('//nas/media')).toMatchObject({ provider: 'smb', values: { host: 'nas', share: 'media' } });
  });

  it('decodes escaped spaces', () => {
    expect(readAddress('smb://nas/My%20Share/Old%20Photos')).toMatchObject({ values: { share: 'My Share', folder: 'Old Photos' } });
  });

  it('reads SFTP with its user, port and a folder from the root', () => {
    expect(readAddress('sftp://user@host:2222/srv/files/')).toEqual({
      ok: true,
      provider: 'sftp',
      values: { host: 'host', folder: '/srv/files', username: 'user', port: '2222' },
    });
    expect(readAddress('ssh://host')).toMatchObject({ provider: 'sftp', values: { host: 'host', folder: '' } });
  });

  it('reads FTP and FTPS, marking which is encrypted', () => {
    expect(readAddress('ftp://ftp.example.com/pub')).toMatchObject({ provider: 'ftp', values: { host: 'ftp.example.com', secure: '', folder: '/pub' } });
    expect(readAddress('ftps://ftp.example.com:990')).toMatchObject({ provider: 'ftp', values: { secure: 'true', port: '990' } });
  });

  it('reads WebDAV from dav://, davs:// and web addresses, keeping the login apart', () => {
    expect(readAddress('davs://me@cloud.example.com/remote.php/dav')).toEqual({
      ok: true,
      provider: 'webdav',
      values: { url: 'https://cloud.example.com/remote.php/dav', username: 'me' },
    });
    expect(readAddress('dav://nas:8080/files')).toMatchObject({ values: { url: 'http://nas:8080/files' } });
    expect(readAddress('https://dav.example.com/files')).toMatchObject({ provider: 'webdav', values: { url: 'https://dav.example.com/files' } });
  });

  it('reads S3 and B2 buckets', () => {
    expect(readAddress('s3://my-bucket/backups/2024')).toEqual({ ok: true, provider: 's3', values: { bucket: 'my-bucket', folder: 'backups/2024' } });
    expect(readAddress('b2://bucket')).toEqual({ ok: true, provider: 'b2', values: { bucket: 'bucket', folder: '' } });
  });

  it('refuses what it can’t read', () => {
    expect(readAddress('  ')).toMatchObject({ ok: false, reason: expect.stringContaining('Type the server’s address') });
    expect(readAddress('nas/share')).toMatchObject({ ok: false, reason: expect.stringContaining('protocol') });
    expect(readAddress('nfs://nas/export')).toEqual({ ok: false, reason: 'Phyle can’t connect to nfs:// addresses.' });
    expect(readAddress('smb:///share')).toMatchObject({ ok: false, reason: 'The address has no server in it.' });
    expect(readAddress('smb://na s/share')).toMatchObject({ ok: false });
  });
});

describe('checking the fields', () => {
  it('asks for the required fields', () => {
    expect(serviceProblems('smb', form({}))).toEqual({ host: 'Server is needed.', share: 'Share is needed.' });
    expect(Object.keys(serviceProblems('b2', form({})))).toEqual(['bucket', 'bucketId', 'keyId', 'applicationKey']);
    expect(Object.keys(serviceProblems('s3', form({})))).toEqual(['bucket', 'region']);
    expect(Object.keys(serviceProblems('swift', form({})))).toEqual(['endpoint', 'container']);
  });

  it('wants just a server name, and a port from 1 to 65535', () => {
    expect(serviceProblems('sftp', form({ host: 'sftp://host' })).host).toMatch(/just the server/);
    expect(serviceProblems('sftp', form({ host: 'me@host' })).host).toBe('Put the username in its own field.');
    for (const port of ['0', '65536', '22a', '-1']) {
      expect(serviceProblems('sftp', form({ host: 'host', port })).port, port).toBe('A port is a number from 1 to 65535.');
    }
    expect(serviceProblems('sftp', form({ host: 'host', port: '2222' }))).toEqual({});
  });

  it('wants a share’s name alone, and no folder going up', () => {
    expect(serviceProblems('smb', form({ host: 'nas', share: 'media/photos' })).share).toMatch(/just the share/);
    expect(serviceProblems('smb', form({ host: 'nas', share: 'media', folder: 'a/../b' })).folder).toBe('A folder can’t go up with “..”.');
  });

  it('checks web addresses', () => {
    expect(serviceProblems('webdav', form({ url: 'cloud.example.com/dav' }))).toEqual({});
    expect(serviceProblems('webdav', form({ url: 'ftp://cloud.example.com' })).url).toMatch(/https:\/\//);
    expect(serviceProblems('webdav', form({ url: 'https://me:pw@cloud.example.com' })).url).toMatch(/own fields/);
    expect(serviceProblems('s3', form({ bucket: 'b', region: 'r', endpoint: 'http://minio:9000' }))).toEqual({});
  });

  it('wants a username with an SFTP password, and not a key file as well', () => {
    expect(serviceProblems('sftp', form({ host: 'host', password: 'pw' })).username).toMatch(/needs a username/);
    expect(serviceProblems('sftp', form({ host: 'host', username: 'me', password: 'pw', keyFile: '~/.ssh/id' })).keyFile).toMatch(/not both/);
    expect(serviceProblems('sftp', form({ host: 'host' }))).toEqual({});
  });

  it('wants both S3 keys or neither', () => {
    expect(serviceProblems('s3', form({ bucket: 'b', region: 'r', accessKeyId: 'id' })).secretAccessKey).toMatch(/secret access key too/);
    expect(serviceProblems('s3', form({ bucket: 'b', region: 'r', secretAccessKey: 's' })).accessKeyId).toMatch(/access key ID too/);
  });

  it('puts an address’s missing parts on the address', () => {
    expect(formProblems('address', form({ address: 'smb://nas' }))).toEqual({ address: 'Share is needed. Write the address as in smb://nas/share.' });
    expect(formProblems('address', form({ address: 's3://bucket' }))).toEqual({ address: 'S3 needs more than an address. Choose S3 to fill in the rest.' });
    expect(formProblems('address', form({ address: 'sftp://host', password: 'pw' }))).toEqual({ username: 'Signing in with a password needs a username.' });
    expect(formProblems('address', form({ address: 'smb://nas/media' }))).toEqual({});
  });
});

describe('defaultName', () => {
  it('names a remote from its server and share or folder', () => {
    expect(defaultName('smb', form({ host: 'nas', share: 'media' }))).toBe('media on nas');
    expect(defaultName('smb', form({ host: 'nas', share: 'home', folder: 'justin/Documents' }))).toBe('Documents on nas');
    expect(defaultName('smb', form({ host: 'nas' }))).toBe('nas');
    expect(defaultName('sftp', form({ host: 'host', folder: '/srv/files' }))).toBe('files on host');
    expect(defaultName('webdav', form({ url: 'https://cloud.example.com/remote.php/dav/files/me' }))).toBe('me on cloud.example.com');
    expect(defaultName('s3', form({ bucket: 'photos' }))).toBe('photos');
    expect(defaultName('swift', form({ container: 'files', folder: 'old' }))).toBe('old in files');
    expect(defaultName('address', form({ address: 'smb://nas/media' }))).toBe('media on nas');
  });

  it('is empty until there’s enough', () => {
    expect(defaultName('smb', form({}))).toBe('');
    expect(defaultName('address', form({ address: 'nas' }))).toBe('');
  });
});

describe('remoteId', () => {
  it('keeps letters, digits and dashes', () => {
    expect(remoteId('media on nas', new Set())).toBe('media-on-nas');
    expect(remoteId('Café Files!', new Set())).toBe('cafe-files');
    expect(remoteId('***', new Set())).toBe('remote');
  });

  it('adds a number when the id is taken', () => {
    expect(remoteId('media on nas', new Set(['media-on-nas', 'media-on-nas-2']))).toBe('media-on-nas-3');
  });
});

describe('buildRemote', () => {
  it('builds an SMB share with the secrets in its options', () => {
    expect(built('smb', { host: 'nas', share: 'My Share', folder: '/photos/', username: 'justin', password: ' pw ' })).toEqual({
      id: 'photos-on-nas',
      name: 'photos on nas',
      scheme: 'smb',
      root: 'photos',
      options: { endpoint: 'smb://nas/My%20Share', username: 'justin', password: ' pw ' },
    });
  });

  it('reads a domain from DOMAIN\\user', () => {
    expect(built('smb', { host: 'nas', share: 'media', username: 'HOME\\justin' }).options).toEqual({
      endpoint: 'smb://nas/media',
      username: 'justin',
      domain: 'HOME',
    });
  });

  it('builds SFTP with a key or a password, the folder from the root', () => {
    expect(built('sftp', { host: 'host', port: '2222', username: 'me', keyFile: '~/.ssh/id_ed25519', folder: 'srv/files' })).toMatchObject({
      scheme: 'sftp',
      root: '/srv/files',
      options: { endpoint: 'ssh://host:2222', user: 'me', key: '~/.ssh/id_ed25519' },
    });
    expect(built('sftp', { host: '::1', username: 'me', password: 'pw' }).options).toEqual({ endpoint: 'ssh://[::1]', user: 'me', password: 'pw' });
  });

  it('builds FTP and FTPS', () => {
    expect(built('ftp', { host: 'ftp.example.com' })).toMatchObject({ scheme: 'ftp', root: null, options: { endpoint: 'ftps://ftp.example.com' } });
    expect(built('ftp', { host: 'ftp.example.com', secure: '', port: '2121', username: 'me', password: 'pw' }).options).toEqual({
      endpoint: 'ftp://ftp.example.com:2121',
      user: 'me',
      password: 'pw',
    });
  });

  it('builds WebDAV, putting https:// in front of a bare address', () => {
    expect(built('webdav', { url: 'cloud.example.com/dav', username: 'me', password: 'pw' })).toMatchObject({
      scheme: 'webdav',
      root: null,
      options: { endpoint: 'https://cloud.example.com/dav', username: 'me', password: 'pw' },
    });
  });

  it('builds S3, B2 and Swift with the backend’s option names', () => {
    expect(built('s3', { bucket: 'b', region: 'auto', endpoint: 'acc.r2.cloudflarestorage.com', accessKeyId: 'id', secretAccessKey: ' key\n', folder: 'x' })).toMatchObject({
      scheme: 's3',
      root: 'x',
      options: { bucket: 'b', region: 'auto', endpoint: 'https://acc.r2.cloudflarestorage.com', access_key_id: 'id', secret_access_key: 'key' },
    });
    expect(built('b2', { bucket: 'b', bucketId: 'bid', keyId: 'kid', applicationKey: 'k' }).options).toEqual({
      bucket: 'b',
      bucket_id: 'bid',
      application_key_id: 'kid',
      application_key: 'k',
    });
    expect(built('swift', { endpoint: 'https://swift.example.com/v1/AUTH_a', container: 'c', token: 't' }).options).toEqual({
      endpoint: 'https://swift.example.com/v1/AUTH_a',
      container: 'c',
      token: 't',
    });
  });

  it('builds from an address, the fields beside it winning over its login', () => {
    expect(built('address', { address: 'smb://guest@nas/media', username: 'justin', password: 'pw' })).toEqual({
      id: 'media-on-nas',
      name: 'media on nas',
      scheme: 'smb',
      root: null,
      options: { endpoint: 'smb://nas/media', username: 'justin', password: 'pw' },
    });
  });

  it('takes a typed name, and gives it a free id', () => {
    expect(built('smb', { host: 'nas', share: 'media' }, '  Music  ', ['music'])).toMatchObject({ id: 'music-2', name: 'Music' });
  });

  it('gives the problems instead when there are any', () => {
    expect(buildRemote('smb', form({ host: 'nas' }), '', new Set())).toEqual({ ok: false, problems: { share: 'Share is needed.' } });
  });
});
