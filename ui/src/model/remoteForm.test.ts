import { describe, expect, it } from 'vitest';
import type { RemoteConfig_Deserialize, RemoteSettings_Serialize } from '@/api/bindings';
import {
  buildRemote,
  changesFrom,
  defaultName,
  formFromSettings,
  emptyValues,
  formProblems,
  keyType,
  providerSpec,
  PROVIDERS,
  readAddress,
  remoteId,
  serviceProblems,
  shortFingerprint,
  shownFields,
  splitServer,
  type FieldKey,
  type FormValues,
  type ProviderId,
  type ServiceId,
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
    expect(new Set(secrets)).toEqual(new Set(['password', 'passphrase', 'secretAccessKey', 'applicationKey', 'token']));
  });

  it('shows SFTP only the fields of the way it signs in', () => {
    const shown = (values: Partial<FormValues>, encrypted = false) =>
      shownFields(providerSpec('sftp'), form(values), { files: [{ path: '~/.ssh/id_locked', encrypted }] }, '/home/test').map((each) => each.key);
    expect(shown({})).toEqual(['host', 'port', 'username', 'signIn', 'folder']);
    expect(shown({ signIn: 'password' })).toEqual(['host', 'port', 'username', 'signIn', 'password', 'folder']);
    expect(shown({ signIn: 'agent' })).toEqual(['host', 'port', 'username', 'signIn', 'agentKey', 'folder']);
    expect(shown({ signIn: 'key', keyFile: '~/.ssh/id_locked' })).not.toContain('passphrase');
    expect(shown({ signIn: 'key', keyFile: '/home/test/.ssh/id_locked' }, true)).toContain('passphrase');
    expect(shown({ signIn: 'key', keyFile: '~/.ssh/other', passphrase: 'typed' })).toContain('passphrase');
    expect(shown({ signIn: 'password', passphrase: 'typed' })).not.toContain('passphrase');
  });

  it('names key types and shortens fingerprints', () => {
    expect(['ssh-ed25519', 'ecdsa-sha2-nistp256', 'rsa-sha2-512', 'ssh-rsa', 'ssh-dss'].map(keyType)).toEqual(['ED25519', 'ECDSA', 'RSA', 'RSA', 'DSS']);
    expect(shortFingerprint('SHA256:abcdefghijklmnopqrstuvwxyz')).toBe('abcdefghijkl');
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

  it('reads an SFTP folder after ~ from the login folder, and a password as the way in', () => {
    expect(readAddress('sftp://host/~/docs/notes')).toMatchObject({ values: { folder: 'docs/notes' } });
    expect(readAddress('sftp://me:pw@host')).toMatchObject({ values: { password: 'pw', signIn: 'password' } });
    expect(readAddress('sftp://[::1]:2222')).toMatchObject({ values: { host: '::1', port: '2222' } });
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
    expect(serviceProblems('smb', form({}))).toEqual({ host: 'Server is needed.' });
    expect(Object.keys(serviceProblems('b2', form({})))).toEqual(['bucket', 'bucketId', 'keyId', 'applicationKey']);
    expect(Object.keys(serviceProblems('s3', form({})))).toEqual(['bucket', 'region']);
    expect(Object.keys(serviceProblems('swift', form({})))).toEqual(['endpoint', 'container']);
  });

  it('splits a port typed after the server', () => {
    expect(splitServer('host:2222')).toEqual({ host: 'host', port: '2222' });
    expect(splitServer('[::1]:2222')).toEqual({ host: '::1', port: '2222' });
    expect(splitServer('[fe80::1]')).toEqual({ host: 'fe80::1', port: '' });
    expect(splitServer('fe80::1')).toEqual({ host: 'fe80::1', port: '' });
    expect(splitServer('host')).toEqual({ host: 'host', port: '' });
    expect(splitServer('host:')).toBeNull();
    expect(splitServer('host:ssh')).toBeNull();
    expect(splitServer('[::1')).toBeNull();
  });

  it('takes a port typed after the server, unless Port says otherwise', () => {
    expect(serviceProblems('sftp', form({ host: '10.0.0.152:22' }))).toEqual({});
    expect(serviceProblems('sftp', form({ host: '10.0.0.152:22', port: '22' }))).toEqual({});
    expect(serviceProblems('sftp', form({ host: '10.0.0.152:22', port: '2222' })).host).toBe('The port here is 22, but Port says 2222.');
    expect(serviceProblems('sftp', form({ host: 'host:99999' })).host).toBe('A port is a number from 1 to 65535.');
    expect(serviceProblems('sftp', form({ host: 'host:' })).host).toMatch(/just the server/);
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

  it('wants what the chosen SFTP sign-in needs, and nothing else', () => {
    expect(serviceProblems('sftp', form({ host: 'host' }))).toEqual({});
    expect(serviceProblems('sftp', form({ host: 'host', signIn: 'password' }))).toEqual({ password: 'Password is needed.' });
    expect(serviceProblems('sftp', form({ host: 'host', signIn: 'password', password: 'pw' }))).toEqual({});
    expect(serviceProblems('sftp', form({ host: 'host', signIn: 'key' }))).toEqual({ keyFile: 'Key file is needed.' });
    expect(serviceProblems('sftp', form({ host: 'host', signIn: 'agent' }))).toEqual({ agentKey: 'Agent key is needed.' });
    // A key file left over from another choice is no problem.
    expect(serviceProblems('sftp', form({ host: 'host', signIn: 'password', password: 'pw', keyFile: 'id' }))).toEqual({});
  });

  it('takes an SMB server alone, but not a folder without its share', () => {
    expect(serviceProblems('smb', form({ host: '10.0.0.20' }))).toEqual({});
    expect(serviceProblems('smb', form({ host: 'nas', folder: 'photos' }))).toEqual({ share: 'Choose a share for the folder.' });
  });

  it('wants both S3 keys or neither', () => {
    expect(serviceProblems('s3', form({ bucket: 'b', region: 'r', accessKeyId: 'id' })).secretAccessKey).toMatch(/secret access key too/);
    expect(serviceProblems('s3', form({ bucket: 'b', region: 'r', secretAccessKey: 's' })).accessKeyId).toMatch(/access key ID too/);
  });

  it('puts an address’s missing parts on the address', () => {
    expect(formProblems('address', form({ address: 'smb://nas' }))).toEqual({});
    expect(formProblems('address', form({ address: 's3://bucket' }))).toEqual({ address: 'S3 needs more than an address. Choose S3 to fill in the rest.' });
    expect(formProblems('address', form({ address: 'sftp://host', password: 'pw' }))).toEqual({});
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

  it('builds SFTP with the SSH settings, and only what the chosen sign-in uses', () => {
    expect(built('sftp', { host: 'agents' })).toMatchObject({ scheme: 'sftp', root: null, options: { endpoint: 'ssh://agents', auth: 'ssh' } });
    expect(built('sftp', { host: 'host', port: '2222', username: 'me', signIn: 'key', keyFile: '~/.ssh/id_ed25519', passphrase: ' p ', password: 'stale' }).options).toEqual({
      endpoint: 'ssh://host',
      port: '2222',
      user: 'me',
      auth: 'key',
      key: '~/.ssh/id_ed25519',
      passphrase: ' p ',
    });
    expect(built('sftp', { host: '::1', username: 'me', signIn: 'password', password: 'pw', keyFile: 'stale' }).options).toEqual({
      endpoint: 'ssh://[::1]',
      user: 'me',
      auth: 'password',
      password: 'pw',
    });
    expect(built('sftp', { host: 'host', signIn: 'agent', agentKey: 'SHA256:abc' }).options).toEqual({ endpoint: 'ssh://host', auth: 'agent', identity: 'SHA256:abc' });
  });

  it('builds SFTP with a port typed after the server', () => {
    expect(built('sftp', { host: '10.0.0.152:22' }).options).toEqual({ endpoint: 'ssh://10.0.0.152', port: '22', auth: 'ssh' });
    expect(built('sftp', { host: '[::1]:2222' }).options).toMatchObject({ endpoint: 'ssh://[::1]', port: '2222' });
  });

  it('keeps an SFTP folder from the login folder unless it starts with /', () => {
    expect(built('sftp', { host: 'host', folder: 'srv/files/' }).root).toBe('srv/files');
    expect(built('sftp', { host: 'host', folder: '/srv/files' }).root).toBe('/srv/files');
    expect(built('sftp', { host: 'host', folder: '/' }).root).toBeNull();
  });

  it('puts a port typed after the server into SMB and FTP addresses', () => {
    expect(built('smb', { host: 'nas:4450', share: 'media' }).options).toMatchObject({ endpoint: 'smb://nas:4450/media' });
    expect(built('ftp', { host: 'fe80::1', port: '21' }).options).toMatchObject({ endpoint: 'ftps://[fe80::1]:21' });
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

  it('builds an SMB server alone, named after it', () => {
    expect(built('smb', { host: '10.0.0.20', username: 'justin', password: 'pw' })).toEqual({
      id: '10-0-0-20',
      name: '10.0.0.20',
      scheme: 'smb',
      root: null,
      options: { endpoint: 'smb://10.0.0.20', username: 'justin', password: 'pw' },
    });
  });

  it('gives the problems instead when there are any', () => {
    expect(buildRemote('smb', form({ host: 'nas', folder: 'photos' }), '', new Set())).toEqual({ ok: false, problems: { share: 'Choose a share for the folder.' } });
  });
});

/** The options the backend keeps in the keyring, and never gives back for editing. */
const SECRET_OPTIONS = new Set(['password', 'passphrase', 'secret_access_key', 'application_key', 'token']);

/** A saved remote's settings as `remote_get` gives them: its secrets named, not given. */
function settingsOf(config: RemoteConfig_Deserialize): RemoteSettings_Serialize {
  const options = Object.entries(config.options ?? {});
  return {
    id: config.id,
    name: config.name,
    scheme: config.scheme,
    root: config.root ?? null,
    options: Object.fromEntries(options.filter(([key]) => !SECRET_OPTIONS.has(key))),
    secrets: options.map(([key]) => key).filter((key) => SECRET_OPTIONS.has(key)).sort(),
  };
}

/** The form read back from `settings`, failing the test when it can't be. */
function editing(settings: RemoteSettings_Serialize) {
  const form = formFromSettings(settings);
  if (!form.ok) {
    throw new Error(`The settings were refused: ${form.reason}`);
  }
  return form;
}

/** The changes the form makes, failing the test when it has problems. */
function changed(settings: RemoteSettings_Serialize, provider: ServiceId, values: FormValues, saved: ReadonlySet<FieldKey>, name = settings.name) {
  const result = changesFrom(provider, values, name, settings, saved);
  if (!result.ok) {
    throw new Error(`The form was refused: ${JSON.stringify(result.problems)}`);
  }
  return result.changes;
}

describe('editing a saved remote', () => {
  const ADDED: [ProviderId, Partial<FormValues>][] = [
    ['smb', { host: 'nas', port: '1445', share: 'My Share', folder: 'photos/2024', username: 'justin', password: 'pw', domain: 'HOME' }],
    ['smb', { host: 'fe80::1', username: 'guest' }],
    ['sftp', { host: 'box', port: '2222', username: 'me', signIn: 'key', keyFile: '~/.ssh/id_box', passphrase: 'open', folder: '/srv' }],
    ['sftp', { host: 'agents' }],
    ['sftp', { host: 'box', signIn: 'agent', agentKey: 'SHA256:abc', folder: 'docs' }],
    ['ftp', { host: 'ftp.example.com', port: '2121', secure: '', username: 'me', password: 'pw', folder: '/pub' }],
    ['webdav', { url: 'https://cloud.example.com/dav/files/me', username: 'me', password: 'pw' }],
    ['s3', { bucket: 'media', region: 'eu-west-1', endpoint: 'https://s3.example.com', accessKeyId: 'AKIA', secretAccessKey: 'shh', folder: 'backups' }],
    ['b2', { bucket: 'media', bucketId: 'b1', keyId: 'k1', applicationKey: 'shh', folder: 'backups' }],
    ['swift', { endpoint: 'https://swift.example.com/v1/AUTH_me', container: 'files', token: 'shh' }],
  ];

  it.each(ADDED)('reads %s settings back into the form, and changes nothing when nothing is changed', (provider, values) => {
    const config = built(provider, values, 'Saved');
    const settings = settingsOf(config);
    const form = editing(settings);
    expect(form.provider).toBe(provider);
    const secretFields = (Object.keys(values) as FieldKey[]).filter((key) => ['password', 'passphrase', 'secretAccessKey', 'applicationKey', 'token'].includes(key));
    expect([...form.saved].sort()).toEqual(secretFields.sort());
    for (const key of secretFields) {
      expect(form.values[key], key).toBe('');
    }
    const changes = changed(settings, form.provider, form.values, form.saved);
    expect(changes).toEqual({ name: 'Saved', root: config.root ?? null, options: settings.options, clear: [] });
  });

  it('keeps a saved secret left blank, and sends one typed', () => {
    const settings = settingsOf(built('smb', { host: 'nas', share: 'media', username: 'justin', password: 'old' }, 'NAS'));
    const form = editing(settings);
    expect(formProblems('smb', form.values, form.saved)).toEqual({});
    const typed = changed(settings, 'smb', { ...form.values, password: 'new' }, form.saved);
    expect(typed.options).toMatchObject({ password: 'new' });
    expect(typed.clear).toEqual([]);
  });

  it('clears the secrets a new sign-in doesn’t use', () => {
    const settings = settingsOf(built('sftp', { host: 'box', signIn: 'password', password: 'pw' }, 'Box'));
    const form = editing(settings);
    expect(form.saved).toEqual(new Set(['password']));
    const changes = changed(settings, 'sftp', { ...form.values, signIn: 'key', keyFile: '~/.ssh/id_box' }, form.saved);
    expect(changes.options).toEqual({ endpoint: 'ssh://box', auth: 'key', key: '~/.ssh/id_box' });
    expect(changes.clear).toEqual(['password']);
  });

  it('clears a setting emptied, and keeps a saved passphrase on show', () => {
    const settings = settingsOf(built('sftp', { host: 'box', port: '2222', signIn: 'key', keyFile: '~/.ssh/id_box', passphrase: 'open' }, 'Box'));
    const form = editing(settings);
    expect(shownFields(providerSpec('sftp'), form.values, null, '', form.saved).map((field) => field.key)).toContain('passphrase');
    expect(changed(settings, 'sftp', { ...form.values, port: '' }, form.saved).clear).toEqual(['port']);
  });

  it('needs a required secret only when none is saved', () => {
    const settings = settingsOf(built('b2', { bucket: 'media', bucketId: 'b1', keyId: 'k1', applicationKey: 'shh' }, 'B2'));
    const form = editing(settings);
    expect(formProblems('b2', form.values, form.saved)).toEqual({});
    expect(formProblems('b2', form.values)).toEqual({ applicationKey: 'Application key is needed.' });
  });

  it('a key file the keyring couldn’t give back counts as saved', () => {
    const settings = { ...settingsOf(built('sftp', { host: 'box', signIn: 'key', keyFile: '~/.ssh/id_box' }, 'Box')), options: { endpoint: 'ssh://box', auth: 'key' }, secrets: ['key'] };
    const form = editing(settings);
    expect(form.saved).toEqual(new Set(['keyFile']));
    expect(formProblems('sftp', form.values, form.saved)).toEqual({});
    expect(changed(settings, 'sftp', form.values, form.saved)).toMatchObject({ options: { endpoint: 'ssh://box', auth: 'key' }, clear: [] });
  });

  it('won’t edit settings the form can’t show', () => {
    const dav = settingsOf(built('webdav', { url: 'https://cloud.example.com/dav' }, 'Dav'));
    expect(formFromSettings({ ...dav, options: {}, secrets: ['endpoint'] }).ok).toBe(false);
    expect(formFromSettings({ ...dav, scheme: 'gdrive' }).ok).toBe(false);
    expect(formFromSettings({ ...settingsOf(built('smb', { host: 'nas' }, 'NAS')), options: {} }).ok).toBe(false);
  });
});
