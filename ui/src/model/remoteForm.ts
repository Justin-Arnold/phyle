// The Connect to Server form: the providers it offers and the fields each
// one asks for, checking what was typed, reading a server address such as
// `smb://nas/share`, and turning the fields into the remote the backend
// adds with `remote_add`.
//
// What the backend reads from a remote's options (src-tauri/src/remote/):
//
// - SMB, scheme `smb`: `endpoint` (smb://server[:port][/share]), `username`,
//   `password` and `domain`. Without a share the remote is the whole server,
//   its shares the folders at its top. `root` is a folder inside the share.
// - SFTP, scheme `sftp`: `endpoint` (ssh://host), `port`, `user`, and `auth`,
//   how it signs in: `ssh` as `ssh` would with ~/.ssh/config, `password`
//   with `password`, `key` with the key file `key` and its `passphrase`, or
//   `agent` with the one agent key whose fingerprint is `identity`. `root`
//   is a folder from the login folder, or from / when it starts with /;
//   without one the whole server shows, opening at the login folder.
// - FTP, scheme `ftp`: `endpoint` (ftp:// or ftps://host[:port]), `user` and
//   `password`.
// - WebDAV, scheme `webdav`: `endpoint` (the folder's http(s) address),
//   `username` and `password`.
// - S3, scheme `s3`: `bucket` and `region`, which it needs, and `endpoint`,
//   `access_key_id` and `secret_access_key`.
// - B2, scheme `b2`: `bucket`, `bucket_id`, `application_key_id` and
//   `application_key`.
// - Swift, scheme `swift`: `endpoint` (the storage URL), `container` and
//   `token`.
//
// Passwords and keys go to the backend in the options like any other value;
// the backend files every secret option in the system keyring.
//
// Editing a saved remote fills the same form from its settings, which never
// hold a secret: a field whose secret is saved is left blank, and a blank
// one keeps the saved secret.

import type { RemoteChanges_Deserialize, RemoteConfig_Deserialize, RemoteSettings_Serialize } from '@/api/bindings';

/** A provider the dialog offers. `address` reads a typed address into one of the others. */
export type ProviderId = 'address' | 'smb' | 'sftp' | 'ftp' | 'webdav' | 's3' | 'b2' | 'swift';

/** A provider the backend connects to. */
export type ServiceId = Exclude<ProviderId, 'address'>;

/** One field of the form. Providers share fields where they mean the same, so switching keeps what was typed. */
export type FieldKey =
  | 'address'
  | 'host'
  | 'port'
  | 'share'
  | 'folder'
  | 'username'
  | 'password'
  | 'domain'
  | 'keyFile'
  | 'secure'
  | 'url'
  | 'endpoint'
  | 'region'
  | 'bucket'
  | 'bucketId'
  | 'accessKeyId'
  | 'secretAccessKey'
  | 'keyId'
  | 'applicationKey'
  | 'container'
  | 'token'
  | 'signIn'
  | 'passphrase'
  | 'agentKey';

/** What is typed in each field. A switch is `'true'` when on and `''` when off. */
export type FormValues = Record<FieldKey, string>;

/**
 * How a field is shown: plain text, a hidden secret, a port number, an
 * on/off switch, one of fixed `choices`, a key file with the ones found
 * offered, or one of the SSH agent's keys.
 */
export type FieldKind = 'text' | 'secret' | 'port' | 'switch' | 'choice' | 'key-file' | 'agent-key';

/** One of a choice field's options. */
export interface Choice {
  readonly value: string;
  readonly label: string;
}

export interface FieldSpec {
  readonly key: FieldKey;
  readonly label: string;
  readonly kind: FieldKind;
  readonly required: boolean;
  readonly placeholder?: string;
  /** Said under the field. */
  readonly hint?: string;
  readonly choices?: readonly Choice[];
  /** The field shows only while the field `key` has one of the values `is`. */
  readonly when?: { readonly key: FieldKey; readonly is: readonly string[] };
}

export interface ProviderSpec {
  readonly id: ProviderId;
  readonly label: string;
  /** A few words on what it connects to. */
  readonly detail: string;
  readonly fields: readonly FieldSpec[];
}

/** Why fields can't be used, by field; `name` is the display name. */
export type Problems = Partial<Record<FieldKey | 'name', string>>;

/** A typed address, read into a provider and its fields, or why it can't be. */
export type AddressReading =
  | { readonly ok: true; readonly provider: ServiceId; readonly values: Partial<FormValues> }
  | { readonly ok: false; readonly reason: string };

/** The form turned into a remote to save, or why it can't be. */
export type BuiltRemote =
  | { readonly ok: true; readonly config: RemoteConfig_Deserialize }
  | { readonly ok: false; readonly problems: Problems };

/** A saved remote's settings read into the form, with the fields whose secret is saved; or why they can't be. */
export type EditForm =
  | { readonly ok: true; readonly provider: ServiceId; readonly values: FormValues; readonly saved: ReadonlySet<FieldKey> }
  | { readonly ok: false; readonly reason: string };

/** The edited form turned into the changes to save, or why it can't be. */
export type EditedRemote =
  | { readonly ok: true; readonly changes: RemoteChanges_Deserialize }
  | { readonly ok: false; readonly problems: Problems };

/** No fields with a saved secret, as when adding a remote. */
const NONE_SAVED: ReadonlySet<FieldKey> = new Set();

const field = (
  key: FieldKey,
  label: string,
  options: Partial<Pick<FieldSpec, 'kind' | 'required' | 'placeholder' | 'hint' | 'choices' | 'when'>> = {},
): FieldSpec => ({
  key,
  label,
  kind: options.kind ?? 'text',
  required: options.required ?? false,
  ...(options.placeholder === undefined ? {} : { placeholder: options.placeholder }),
  ...(options.hint === undefined ? {} : { hint: options.hint }),
  ...(options.choices === undefined ? {} : { choices: options.choices }),
  ...(options.when === undefined ? {} : { when: options.when }),
});

/** How an SFTP remote signs in, as the backend's `auth` option spells it. */
export type SignIn = 'ssh' | 'password' | 'key' | 'agent';

export const SIGN_IN_CHOICES: readonly Choice[] = [
  { value: 'ssh', label: 'My SSH settings' },
  { value: 'password', label: 'Password' },
  { value: 'key', label: 'Key file' },
  { value: 'agent', label: 'SSH agent key' },
];

const signingInWith = (...methods: SignIn[]) => ({ key: 'signIn' as const, is: methods });

const username = field('username', 'Username');
const password = field('password', 'Password', { kind: 'secret' });

/** The providers, in the order the dialog lists them. */
export const PROVIDERS: readonly ProviderSpec[] = [
  {
    id: 'address',
    label: 'Server Address',
    detail: 'Type an address',
    fields: [
      field('address', 'Address', {
        required: true,
        placeholder: 'smb://nas/share',
        hint: 'smb://, sftp://, ftp://, ftps://, davs://, https://, s3:// or b2://',
      }),
      username,
      password,
    ],
  },
  {
    id: 'smb',
    label: 'SMB',
    detail: 'Windows and NAS shares',
    fields: [
      field('host', 'Server', { required: true, placeholder: 'nas.local' }),
      field('share', 'Share', { placeholder: 'media', hint: 'Leave empty for all the server’s shares.' }),
      field('folder', 'Folder', { placeholder: 'photos/2024', hint: 'A folder inside the share to open at.' }),
      field('username', 'Username', { hint: 'Leave empty to connect as a guest.' }),
      password,
      field('domain', 'Domain', { placeholder: 'WORKGROUP' }),
      field('port', 'Port', { kind: 'port', placeholder: '445' }),
    ],
  },
  {
    id: 'sftp',
    label: 'SFTP',
    detail: 'Files over SSH',
    fields: [
      field('host', 'Server', { required: true, placeholder: 'server.example.com', hint: 'A name from your SSH settings works too.' }),
      field('port', 'Port', { kind: 'port', placeholder: '22' }),
      field('username', 'Username', { hint: 'Leave empty to use your SSH settings.' }),
      field('signIn', 'Sign in with', { kind: 'choice', choices: SIGN_IN_CHOICES }),
      field('password', 'Password', { kind: 'secret', required: true, when: signingInWith('password') }),
      field('keyFile', 'Key file', {
        kind: 'key-file',
        required: true,
        placeholder: '~/.ssh/id_ed25519',
        hint: 'A private key, or a .pub file whose key the SSH agent holds.',
        when: signingInWith('key'),
      }),
      field('passphrase', 'Passphrase', { kind: 'secret', when: signingInWith('key') }),
      field('agentKey', 'Agent key', { kind: 'agent-key', required: true, when: signingInWith('agent') }),
      field('folder', 'Folder', {
        placeholder: '/srv/files',
        hint: 'From your login folder, or from / when it starts with /. Leave empty for the whole server.',
      }),
    ],
  },
  {
    id: 'ftp',
    label: 'FTP/FTPS',
    detail: 'File Transfer Protocol',
    fields: [
      field('host', 'Server', { required: true, placeholder: 'ftp.example.com' }),
      field('secure', 'Encrypt the connection (FTPS)', { kind: 'switch' }),
      field('username', 'Username', { hint: 'Leave empty to sign in anonymously.' }),
      password,
      field('folder', 'Folder', { placeholder: '/pub' }),
      field('port', 'Port', { kind: 'port', placeholder: '21' }),
    ],
  },
  {
    id: 'webdav',
    label: 'WebDAV',
    detail: 'Nextcloud and other web folders',
    fields: [
      field('url', 'Web address', { required: true, placeholder: 'https://cloud.example.com/remote.php/dav/files/me' }),
      username,
      password,
    ],
  },
  {
    id: 's3',
    label: 'S3',
    detail: 'Amazon S3 and compatible',
    fields: [
      field('bucket', 'Bucket', { required: true, placeholder: 'my-bucket' }),
      field('region', 'Region', { required: true, placeholder: 'us-east-1' }),
      field('endpoint', 'Endpoint', {
        placeholder: 'https://s3.amazonaws.com',
        hint: 'For other S3 services, such as MinIO or Cloudflare R2.',
      }),
      field('accessKeyId', 'Access key ID', { hint: 'Leave both keys empty to use the AWS settings on this computer.' }),
      field('secretAccessKey', 'Secret access key', { kind: 'secret' }),
      field('folder', 'Folder', { placeholder: 'backups' }),
    ],
  },
  {
    id: 'b2',
    label: 'B2',
    detail: 'Backblaze B2',
    fields: [
      field('bucket', 'Bucket', { required: true, placeholder: 'my-bucket' }),
      field('bucketId', 'Bucket ID', { required: true }),
      field('keyId', 'Application key ID', { required: true }),
      field('applicationKey', 'Application key', { kind: 'secret', required: true }),
      field('folder', 'Folder', { placeholder: 'backups' }),
    ],
  },
  {
    id: 'swift',
    label: 'Swift',
    detail: 'OpenStack object storage',
    fields: [
      field('endpoint', 'Storage URL', { required: true, placeholder: 'https://swift.example.com/v1/AUTH_account' }),
      field('container', 'Container', { required: true, placeholder: 'files' }),
      field('token', 'Auth token', { kind: 'secret' }),
      field('folder', 'Folder', { placeholder: 'backups' }),
    ],
  },
];

const SPECS = new Map(PROVIDERS.map((spec) => [spec.id, spec]));

export function providerSpec(id: ProviderId): ProviderSpec {
  const spec = SPECS.get(id);
  if (!spec) {
    throw new Error(`No provider ${id}`);
  }
  return spec;
}

/** An empty form. FTP starts encrypted. */
export function emptyValues(): FormValues {
  return {
    address: '',
    host: '',
    port: '',
    share: '',
    folder: '',
    username: '',
    password: '',
    domain: '',
    keyFile: '',
    secure: 'true',
    url: '',
    endpoint: '',
    region: '',
    bucket: '',
    bucketId: '',
    accessKeyId: '',
    secretAccessKey: '',
    keyId: '',
    applicationKey: '',
    container: '',
    token: '',
    signIn: 'ssh',
    passphrase: '',
    agentKey: '',
  };
}

/** What Connect to Server knows of the SSH keys on this computer. */
export interface SshKeys {
  readonly files: readonly { readonly path: string; readonly encrypted: boolean }[];
}

/** `~/` at the start of a path, as the user's home folder. */
function sameFile(a: string, b: string, home: string): boolean {
  const full = (path: string) => (path.startsWith('~/') && home !== '' ? `${home}/${path.slice(2)}` : path);
  return full(a.trim()) === full(b.trim());
}

/** Whether the key file typed is one of the encrypted keys found. */
export function isEncryptedKey(keyFile: string, keys: SshKeys | null, home = ''): boolean {
  return keys?.files.some((file) => file.encrypted && sameFile(file.path, keyFile, home)) ?? false;
}

/**
 * The fields of `spec` to show for what's chosen: a field with `when` only
 * while its condition holds. A passphrase shows only for a key file found to
 * be encrypted, once one has been typed, or when one is `saved`.
 */
export function shownFields(
  spec: ProviderSpec,
  values: FormValues,
  keys: SshKeys | null = null,
  home = '',
  saved: ReadonlySet<FieldKey> = NONE_SAVED,
): FieldSpec[] {
  return spec.fields.filter((each) => {
    if (each.when && !each.when.is.includes(values[each.when.key])) {
      return false;
    }
    if (each.key === 'passphrase') {
      return values.passphrase !== '' || saved.has('passphrase') || isEncryptedKey(values.keyFile, keys, home);
    }
    return true;
  });
}

/** A key type as people say it: `ssh-ed25519` is ED25519. */
export function keyType(algorithm: string): string {
  if (algorithm.includes('ed25519')) {
    return 'ED25519';
  }
  if (algorithm.includes('ecdsa')) {
    return 'ECDSA';
  }
  if (algorithm.includes('rsa')) {
    return 'RSA';
  }
  return algorithm.replace(/^ssh-/, '').toUpperCase();
}

/** The start of a `SHA256:` fingerprint, enough to tell keys apart. */
export function shortFingerprint(fingerprint: string): string {
  const [, hash = fingerprint] = fingerprint.split(':', 2);
  return hash.slice(0, 12);
}

/**
 * A server and port typed in one field, as in `host:2222` or
 * `[::1]:2222`, split apart. A bare IPv6 address has no port. Null when the
 * text has a stray colon or bracket.
 */
export function splitServer(text: string): { host: string; port: string } | null {
  const typed = text.trim();
  const bracketed = /^\[([^\]]+)\](?::(\d*))?$/.exec(typed);
  if (bracketed) {
    return { host: bracketed[1] ?? '', port: bracketed[2] ?? '' };
  }
  if (/[[\]]/.test(typed)) {
    return null;
  }
  const colons = typed.split(':').length - 1;
  if (colons === 1) {
    const [host = '', port = ''] = typed.split(':');
    return /^\d+$/.test(port) && host !== '' ? { host, port } : null;
  }
  return { host: typed, port: '' };
}

/** Fields an address can carry. Any other field a provider needs means picking that provider instead. */
const IN_ADDRESS: ReadonlySet<FieldKey> = new Set(['host', 'port', 'share', 'folder', 'username', 'password', 'domain', 'secure', 'url', 'bucket']);

/** How each provider's address is written, for when one lacks a part. */
const ADDRESS_EXAMPLE: Record<ServiceId, string> = {
  smb: 'smb://nas/share',
  sftp: 'sftp://user@server/folder',
  ftp: 'ftp://server/folder',
  webdav: 'davs://server/folder',
  s3: 's3://bucket/folder',
  b2: 'b2://bucket/folder',
  swift: '',
};

const SCHEME = /^[A-Za-z][A-Za-z0-9+.-]*:\/\//;

/** Decodes `%` escapes, leaving text with a broken one as it is. */
function decoded(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** The non-empty, decoded parts of a URL's path. */
function pathParts(pathname: string): string[] {
  return pathname
    .split('/')
    .filter((part) => part !== '')
    .map(decoded);
}

/** The user, password and port of an address, leaving out the empty ones. */
function login(url: URL): Partial<FormValues> {
  return {
    ...(url.username === '' ? {} : { username: decoded(url.username) }),
    ...(url.password === '' ? {} : { password: decoded(url.password) }),
    ...(url.port === '' ? {} : { port: url.port }),
  };
}

/**
 * Reads a server address into the provider it names and that provider's
 * fields. Takes smb:// and cifs://, Windows' \\server\share, sftp:// and
 * ssh://, ftp:// and ftps://, dav://, davs://, http:// and https:// (as
 * WebDAV), s3:// and b2://.
 */
export function readAddress(text: string): AddressReading {
  let typed = text.trim();
  if (typed === '') {
    return { ok: false, reason: 'Type the server’s address, such as smb://nas/share.' };
  }
  if (typed.startsWith('\\\\')) {
    typed = `smb:${typed.replaceAll('\\', '/')}`;
  } else if (typed.startsWith('//')) {
    typed = `smb:${typed}`;
  }
  if (!SCHEME.test(typed)) {
    return { ok: false, reason: 'Start the address with its protocol, such as smb:// or sftp://.' };
  }
  let url: URL;
  try {
    url = new URL(typed);
  } catch {
    return { ok: false, reason: 'Phyle can’t read this address. Check it for spaces or stray characters.' };
  }
  const scheme = url.protocol.slice(0, -1).toLowerCase();
  const host = url.hostname;
  if (host === '') {
    return { ok: false, reason: 'The address has no server in it.' };
  }
  const parts = pathParts(url.pathname);
  const folder = parts.join('/');

  switch (scheme) {
    case 'smb':
    case 'cifs': {
      const values: Partial<FormValues> = { host, share: parts[0] ?? '', folder: parts.slice(1).join('/'), ...login(url) };
      // Some programs write a domain into the user as DOMAIN;user.
      const [domain, user] = (values.username ?? '').split(';', 2);
      if (user !== undefined && domain !== undefined) {
        values.domain = domain;
        values.username = user;
      }
      return { ok: true, provider: 'smb', values };
    }
    case 'sftp':
    case 'ssh': {
      const values: Partial<FormValues> = { host: url.host.startsWith('[') ? host.slice(1, -1) : host, ...login(url) };
      // sftp://host/~/docs is docs in the login folder.
      values.folder = parts[0] === '~' ? parts.slice(1).join('/') : folder === '' ? '' : `/${folder}`;
      if (values.password !== undefined) {
        values.signIn = 'password';
      }
      return { ok: true, provider: 'sftp', values };
    }
    case 'ftp':
    case 'ftps':
      return {
        ok: true,
        provider: 'ftp',
        values: { host, secure: scheme === 'ftps' ? 'true' : '', folder: folder === '' ? '' : `/${folder}`, ...login(url) },
      };
    case 'http':
    case 'https':
    case 'dav':
    case 'davs':
    case 'webdav':
    case 'webdavs': {
      const secure = scheme === 'https' || scheme === 'davs' || scheme === 'webdavs';
      const { username: user, password: secret } = login(url);
      return {
        ok: true,
        provider: 'webdav',
        values: {
          url: `${secure ? 'https' : 'http'}://${url.host}${url.pathname}${url.search}`,
          ...(user === undefined ? {} : { username: user }),
          ...(secret === undefined ? {} : { password: secret }),
        },
      };
    }
    case 's3':
      return { ok: true, provider: 's3', values: { bucket: host, folder } };
    case 'b2':
      return { ok: true, provider: 'b2', values: { bucket: host, folder } };
    default:
      return { ok: false, reason: `Phyle can’t connect to ${scheme}:// addresses.` };
  }
}

/**
 * The provider and fields the form stands for. A typed address is read into
 * its provider, and the username and password typed beside it win over any
 * in the address. Null when the address can't be read.
 */
export function resolveForm(provider: ProviderId, values: FormValues): { provider: ServiceId; values: FormValues } | null {
  if (provider !== 'address') {
    return { provider, values };
  }
  const reading = readAddress(values.address);
  return reading.ok ? { provider: reading.provider, values: withLogin(reading.values, values) } : null;
}

/**
 * An address's fields on an empty form, with the username and password typed
 * beside the address winning. A password has SFTP sign in with it.
 */
function withLogin(fromAddress: Partial<FormValues>, typed: Pick<FormValues, 'username' | 'password'>): FormValues {
  const merged: FormValues = { ...emptyValues(), ...fromAddress };
  if (typed.username.trim() !== '') {
    merged.username = typed.username;
  }
  if (typed.password.trim() !== '') {
    merged.password = typed.password;
    merged.signIn = 'password';
  }
  return merged;
}

/** A web address with https:// put in front when it has no protocol. */
function webAddress(text: string): string {
  const typed = text.trim();
  return SCHEME.test(typed) ? typed : `https://${typed}`;
}

/** Why a web address can't be used, or null. */
function webAddressProblem(text: string, example: string): string | null {
  let url: URL;
  try {
    url = new URL(webAddress(text));
  } catch {
    return `Type a web address, such as ${example}.`;
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') {
    return 'The address has to start with https:// or http://.';
  }
  if (url.username !== '' || url.password !== '') {
    return 'Put the username and password in their own fields.';
  }
  return null;
}

/** Why one field's text can't be used, or null. The text is trimmed and not empty. */
function valueProblem(key: FieldKey, text: string, provider: ServiceId): string | null {
  switch (key) {
    case 'host':
      if (text.includes('@')) {
        return 'Put the username in its own field.';
      }
      if (/[\s/\\]/.test(text) || splitServer(text) === null) {
        return 'Type just the server’s name or address, such as nas.local.';
      }
      return valueProblem('port', splitServer(text)?.port || '1', provider);
    case 'port': {
      const port = /^\d+$/.test(text) ? Number(text) : 0;
      return port >= 1 && port <= 65_535 ? null : 'A port is a number from 1 to 65535.';
    }
    case 'share':
      return /[/\\]/.test(text) ? 'Type just the share’s name. A folder inside it goes under Folder.' : null;
    case 'folder':
      return text.split('/').includes('..') ? 'A folder can’t go up with “..”.' : null;
    case 'url':
      return webAddressProblem(text, 'https://cloud.example.com/dav');
    case 'endpoint':
      return webAddressProblem(text, provider === 'swift' ? 'https://swift.example.com/v1/AUTH_account' : 'https://s3.example.com');
    case 'bucket':
      return text.includes('/') ? 'Type just the bucket’s name. A folder inside it goes under Folder.' : null;
    case 'container':
      return text.includes('/') ? 'Type just the container’s name. A folder inside it goes under Folder.' : null;
    default:
      return null;
  }
}

/**
 * Why the fields of one provider can't be used, by field. Empty when they
 * can. A field left blank whose secret is `saved` counts as filled.
 */
export function serviceProblems(provider: ServiceId, values: FormValues, saved: ReadonlySet<FieldKey> = NONE_SAVED): Problems {
  const problems: Problems = {};
  const filled = (key: FieldKey) => values[key].trim() !== '' || saved.has(key);
  for (const spec of shownFields(providerSpec(provider), values, null, '', saved)) {
    if (spec.kind === 'switch') {
      continue;
    }
    const text = values[spec.key].trim();
    if (text === '') {
      if (spec.required && !saved.has(spec.key)) {
        problems[spec.key] = `${spec.label} is needed.`;
      }
      continue;
    }
    const problem = valueProblem(spec.key, text, provider);
    if (problem !== null) {
      problems[spec.key] = problem;
    }
  }
  // A port typed after the server moves to Port, unless Port says otherwise.
  const typedPort = splitServer(values.host)?.port ?? '';
  if (typedPort !== '' && filled('port') && Number(typedPort) !== Number(values.port.trim()) && !problems.host) {
    problems.host = `The port here is ${typedPort}, but Port says ${values.port.trim()}.`;
  }
  // A folder opens inside a share, so a server alone has none.
  if (provider === 'smb' && filled('folder') && !filled('share')) {
    problems.share ??= 'Choose a share for the folder.';
  }
  if (provider === 's3' && filled('accessKeyId') !== filled('secretAccessKey')) {
    if (filled('accessKeyId')) {
      problems.secretAccessKey ??= 'Type the secret access key too.';
    } else {
      problems.accessKeyId ??= 'Type the access key ID too.';
    }
  }
  return problems;
}

/** Why the form can't be used, by field, for any provider. Empty when it can. */
export function formProblems(provider: ProviderId, values: FormValues, saved: ReadonlySet<FieldKey> = NONE_SAVED): Problems {
  if (provider !== 'address') {
    return serviceProblems(provider, values, saved);
  }
  const reading = readAddress(values.address);
  if (!reading.ok) {
    return { address: reading.reason };
  }
  const resolved = { provider: reading.provider, values: withLogin(reading.values, values) };
  const found = serviceProblems(resolved.provider, resolved.values);
  const problems: Problems = {};
  const hidden: FieldKey[] = [];
  for (const [key, problem] of Object.entries(found) as [FieldKey, string][]) {
    if (key === 'username' || key === 'password') {
      problems[key] = problem;
    } else {
      hidden.push(key);
    }
  }
  const [first] = hidden;
  if (first !== undefined) {
    const spec = providerSpec(resolved.provider);
    problems.address = hidden.every((key) => IN_ADDRESS.has(key))
      ? `${found[first] ?? ''} Write the address as in ${ADDRESS_EXAMPLE[resolved.provider]}.`
      : `${spec.label} needs more than an address. Choose ${spec.label} to fill in the rest.`;
  }
  return problems;
}

/** The last part of a `/`-separated path, or ''. */
function lastPart(path: string): string {
  return pathParts(path).at(-1) ?? '';
}

/** "folder on host" when there's a folder, else just "host". */
function placeName(place: string, folder: string, joiner: string): string {
  const inside = lastPart(folder);
  if (place === '') {
    return '';
  }
  return inside === '' ? place : `${inside} ${joiner} ${place}`;
}

/** The name a new remote gets when none is typed, from its server and share or folder. '' until there's enough. */
export function defaultName(provider: ProviderId, values: FormValues): string {
  const resolved = resolveForm(provider, values);
  if (resolved === null) {
    return '';
  }
  const v = resolved.values;
  const trim = (key: FieldKey) => v[key].trim();
  switch (resolved.provider) {
    case 'smb':
      return placeName(trim('host'), [trim('share'), trim('folder')].join('/'), 'on');
    case 'sftp':
    case 'ftp':
      return placeName(trim('host'), trim('folder'), 'on');
    case 'webdav': {
      try {
        const url = new URL(webAddress(trim('url')));
        return placeName(url.hostname, url.pathname, 'on');
      } catch {
        return '';
      }
    }
    case 's3':
    case 'b2':
      return placeName(trim('bucket'), trim('folder'), 'in');
    case 'swift':
      return placeName(trim('container'), trim('folder'), 'in');
  }
}

/**
 * The id for a new remote: its name in lowercase letters, digits and dashes,
 * the only characters the backend allows besides `_`, with a number added
 * when the id is taken. It shows in the remote's `remote://<id>/` paths.
 */
export function remoteId(name: string, taken: ReadonlySet<string>): string {
  const base =
    name
      .normalize('NFKD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .slice(0, 48)
      .replace(/^-+|-+$/g, '') || 'remote';
  let id = base;
  for (let count = 2; taken.has(id); count += 1) {
    id = `${base}-${count}`;
  }
  return id;
}

/** The server and port typed, with a port typed after the server taken when Port is empty. */
function server(values: FormValues): { host: string; port: string } {
  const split = splitServer(values.host) ?? { host: values.host.trim(), port: '' };
  return { host: split.host, port: values.port.trim() || split.port };
}

/** A server as an address writes it, with brackets around an IPv6 address. */
function bracketed(host: string): string {
  return host.includes(':') ? `[${host}]` : host;
}

/** The server and port as an address writes them. */
function hostPort(values: FormValues): string {
  const { host, port } = server(values);
  return port === '' ? bracketed(host) : `${bracketed(host)}:${port}`;
}

/** A folder with no leading or trailing slashes, or null for none. */
function innerFolder(folder: string): string | null {
  const parts = folder.split('/').filter((part) => part !== '');
  return parts.length === 0 ? null : parts.join('/');
}

/** A folder from the server's root, for FTP, or null for none. */
function rootFolder(folder: string): string | null {
  const inner = innerFolder(folder);
  return inner === null ? null : `/${inner}`;
}

/**
 * An SFTP folder as typed: from / when it starts with /, otherwise from the
 * login folder. Null for none, and for / alone, which is the same.
 */
function sftpFolder(folder: string): string | null {
  const inner = innerFolder(folder);
  if (inner === null) {
    return null;
  }
  return folder.trim().startsWith('/') ? `/${inner}` : inner;
}

/** Options with the empty ones left out. */
function options(entries: readonly (readonly [string, string])[]): Record<string, string> {
  return Object.fromEntries(entries.filter(([, value]) => value.trim() !== ''));
}

/** The scheme, root and options the backend reads for one provider's fields. */
function serviceConfig(provider: ServiceId, values: FormValues): Pick<RemoteConfig_Deserialize, 'scheme' | 'root' | 'options'> {
  const v = Object.fromEntries(Object.entries(values).map(([key, value]) => [key, key === 'password' || key === 'passphrase' ? value : value.trim()])) as FormValues;
  const secret = (value: string) => (value.trim() === '' ? '' : value);
  switch (provider) {
    case 'smb': {
      // Windows writes a domain into the user as DOMAIN\user.
      let { username: user, domain } = v;
      const slash = user.indexOf('\\');
      if (slash > 0 && domain === '') {
        domain = user.slice(0, slash);
        user = user.slice(slash + 1);
      }
      return {
        scheme: 'smb',
        root: innerFolder(v.folder),
        options: options([
          ['endpoint', v.share === '' ? `smb://${hostPort(v)}` : `smb://${hostPort(v)}/${encodeURIComponent(v.share)}`],
          ['username', user],
          ['password', secret(v.password)],
          ['domain', domain],
        ]),
      };
    }
    case 'sftp': {
      const { host, port } = server(v);
      const signIn = (SIGN_IN_CHOICES.some((choice) => choice.value === v.signIn) ? v.signIn : 'ssh') as SignIn;
      return {
        scheme: 'sftp',
        root: sftpFolder(v.folder),
        options: options([
          ['endpoint', `ssh://${bracketed(host)}`],
          ['port', port],
          ['user', v.username],
          ['auth', signIn],
          ['password', signIn === 'password' ? secret(v.password) : ''],
          ['key', signIn === 'key' ? v.keyFile : ''],
          ['passphrase', signIn === 'key' ? secret(v.passphrase) : ''],
          ['identity', signIn === 'agent' ? v.agentKey : ''],
        ]),
      };
    }
    case 'ftp':
      return {
        scheme: 'ftp',
        root: rootFolder(v.folder),
        options: options([
          ['endpoint', `${v.secure === 'true' ? 'ftps' : 'ftp'}://${hostPort(v)}`],
          ['user', v.username],
          ['password', secret(v.password)],
        ]),
      };
    case 'webdav':
      return {
        scheme: 'webdav',
        root: null,
        options: options([
          ['endpoint', webAddress(v.url)],
          ['username', v.username],
          ['password', secret(v.password)],
        ]),
      };
    case 's3':
      return {
        scheme: 's3',
        root: innerFolder(v.folder),
        options: options([
          ['bucket', v.bucket],
          ['region', v.region],
          ['endpoint', v.endpoint === '' ? '' : webAddress(v.endpoint)],
          ['access_key_id', v.accessKeyId],
          ['secret_access_key', secret(v.secretAccessKey)],
        ]),
      };
    case 'b2':
      return {
        scheme: 'b2',
        root: innerFolder(v.folder),
        options: options([
          ['bucket', v.bucket],
          ['bucket_id', v.bucketId],
          ['application_key_id', v.keyId],
          ['application_key', secret(v.applicationKey)],
        ]),
      };
    case 'swift':
      return {
        scheme: 'swift',
        root: innerFolder(v.folder),
        options: options([
          ['endpoint', webAddress(v.endpoint)],
          ['container', v.container],
          ['token', secret(v.token)],
        ]),
      };
  }
}

/**
 * The remote the form describes, ready for `remote_add`: named `name`, or
 * the default name when that's blank, with an id none of `taken` has.
 */
export function buildRemote(provider: ProviderId, values: FormValues, name: string, taken: ReadonlySet<string>): BuiltRemote {
  const problems = formProblems(provider, values);
  const resolved = resolveForm(provider, values);
  if (Object.keys(problems).length > 0 || resolved === null) {
    return { ok: false, problems };
  }
  const chosen = name.trim() || defaultName(provider, values);
  if (chosen === '') {
    return { ok: false, problems: { name: 'Name is needed.' } };
  }
  return {
    ok: true,
    config: { id: remoteId(chosen, taken), name: chosen, ...serviceConfig(resolved.provider, resolved.values) },
  };
}

/**
 * Each provider's fields whose value the backend keeps in the keyring, and
 * the option each is saved as. An SFTP key file's path is kept there too,
 * though it's no secret, and comes back unless the keyring is locked.
 */
const KEPT_FIELDS: Record<ServiceId, Partial<Record<FieldKey, string>>> = {
  smb: { password: 'password' },
  sftp: { password: 'password', passphrase: 'passphrase', keyFile: 'key' },
  ftp: { password: 'password' },
  webdav: { password: 'password' },
  s3: { secretAccessKey: 'secret_access_key' },
  b2: { applicationKey: 'application_key' },
  swift: { token: 'token' },
};

const SERVICES: ReadonlySet<string> = new Set(Object.keys(KEPT_FIELDS));

/** A URL, or null when `text` isn't one. */
function urlOf(text: string | undefined): URL | null {
  try {
    return text ? new URL(text) : null;
  } catch {
    return null;
  }
}

/** A URL's server as the Server field takes it: an IPv6 address without its brackets. */
const serverOf = (url: URL) => (url.hostname.startsWith('[') ? url.hostname.slice(1, -1) : url.hostname);

/**
 * A saved remote's settings read back into the form: the reverse of what
 * adding it built. Its secrets aren't in them, so their fields stay blank
 * and are named in `saved`. Settings the form can't show, such as an
 * address with a password in it, can't be edited.
 */
export function formFromSettings(settings: RemoteSettings_Serialize): EditForm {
  const scheme = settings.scheme.toLowerCase();
  if (!SERVICES.has(scheme)) {
    return { ok: false, reason: `Phyle can’t edit ${settings.scheme} remotes.` };
  }
  const provider = scheme as ServiceId;
  const kept = KEPT_FIELDS[provider];
  const keptOptions = new Set(Object.values(kept));
  const unreadable: EditForm = {
    ok: false,
    reason: 'Its settings hold more than this form shows, so it can’t be edited here. Remove it and connect to it again.',
  };
  if (settings.secrets.some((key) => !keptOptions.has(key))) {
    return unreadable;
  }
  const option = (key: string) => settings.options[key] ?? '';
  const folder = settings.root ?? '';
  const values = emptyValues();
  switch (provider) {
    case 'smb': {
      const url = urlOf(settings.options.endpoint);
      if (!url) {
        return unreadable;
      }
      Object.assign(values, {
        host: serverOf(url),
        port: url.port,
        share: pathParts(url.pathname)[0] ?? '',
        folder,
        username: option('username'),
        domain: option('domain'),
      });
      break;
    }
    case 'sftp': {
      const url = urlOf(settings.options.endpoint);
      if (!url) {
        return unreadable;
      }
      const auth = option('auth');
      Object.assign(values, {
        host: serverOf(url),
        port: option('port') || url.port,
        username: option('user'),
        signIn: SIGN_IN_CHOICES.some((choice) => choice.value === auth) ? auth : 'ssh',
        keyFile: option('key'),
        agentKey: option('identity'),
        folder,
      });
      break;
    }
    case 'ftp': {
      const url = urlOf(settings.options.endpoint);
      if (!url) {
        return unreadable;
      }
      Object.assign(values, {
        host: serverOf(url),
        port: url.port,
        secure: url.protocol === 'ftps:' ? 'true' : '',
        username: option('user'),
        folder,
      });
      break;
    }
    case 'webdav':
      Object.assign(values, { url: option('endpoint'), username: option('username') });
      break;
    case 's3':
      Object.assign(values, {
        bucket: option('bucket'),
        region: option('region'),
        endpoint: option('endpoint'),
        accessKeyId: option('access_key_id'),
        folder,
      });
      break;
    case 'b2':
      Object.assign(values, {
        bucket: option('bucket'),
        bucketId: option('bucket_id'),
        keyId: option('application_key_id'),
        folder,
      });
      break;
    case 'swift':
      Object.assign(values, { endpoint: option('endpoint'), container: option('container'), folder });
      break;
  }
  const saved = new Set(
    (Object.entries(kept) as [FieldKey, string][]).filter(([, key]) => settings.secrets.includes(key)).map(([field]) => field),
  );
  return { ok: true, provider, values, saved };
}

/**
 * The changes the edited form makes to the saved remote `settings`. A field
 * left blank whose secret is `saved` keeps it, so it isn't sent. Any option
 * the form no longer sets is cleared, so a secret the chosen sign-in doesn't
 * use, such as an SFTP password once signing in with a key, goes too.
 */
export function changesFrom(
  provider: ServiceId,
  values: FormValues,
  name: string,
  settings: RemoteSettings_Serialize,
  saved: ReadonlySet<FieldKey>,
): EditedRemote {
  const problems = serviceProblems(provider, values, saved);
  if (Object.keys(problems).length > 0) {
    return { ok: false, problems };
  }
  const chosen = name.trim() || defaultName(provider, values);
  if (chosen === '') {
    return { ok: false, problems: { name: 'Name is needed.' } };
  }
  const config = serviceConfig(provider, values);
  const options = config.options ?? {};
  const kept = KEPT_FIELDS[provider];
  const keeping = new Set(
    shownFields(providerSpec(provider), values, null, '', saved)
      .filter((field) => saved.has(field.key) && values[field.key].trim() === '')
      .map((field) => kept[field.key])
      .filter((key): key is string => key !== undefined),
  );
  const before = new Set([...Object.keys(settings.options), ...settings.secrets]);
  const clear = [...before].filter((key) => !(key in options) && !keeping.has(key)).sort();
  return { ok: true, changes: { name: chosen, root: config.root ?? null, options, clear } };
}
