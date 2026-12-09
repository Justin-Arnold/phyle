// The Connect to Server form: the providers it offers and the fields each
// one asks for, checking what was typed, reading a server address such as
// `smb://nas/share`, and turning the fields into the remote the backend
// saves with `remote_save`.
//
// What the backend reads from a remote's options (src-tauri/src/remote/):
//
// - SMB, scheme `smb`: `endpoint` (smb://server[:port]/share), `username`,
//   `password` and `domain`. `root` is a folder inside the share. gio mounts
//   the share.
// - SFTP, scheme `sftp`: `endpoint` (ssh://host[:port]), `user`, and either
//   `password`, which has gio mount the server, or `key`, a private key
//   file without a passphrase. With neither, the SSH agent is tried, then
//   ~/.ssh/id_rsa, id_ecdsa and id_ed25519. ~/.ssh/config isn't read.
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

import type { RemoteConfig_Deserialize } from '@/api/bindings';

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
  | 'token';

/** What is typed in each field. A switch is `'true'` when on and `''` when off. */
export type FormValues = Record<FieldKey, string>;

/** How a field is shown: plain text, a hidden secret, a port number, or an on/off switch. */
export type FieldKind = 'text' | 'secret' | 'port' | 'switch';

export interface FieldSpec {
  readonly key: FieldKey;
  readonly label: string;
  readonly kind: FieldKind;
  readonly required: boolean;
  readonly placeholder?: string;
  /** Said under the field. */
  readonly hint?: string;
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

const field = (
  key: FieldKey,
  label: string,
  options: { kind?: FieldKind; required?: boolean; placeholder?: string; hint?: string } = {},
): FieldSpec => ({
  key,
  label,
  kind: options.kind ?? 'text',
  required: options.required ?? false,
  ...(options.placeholder === undefined ? {} : { placeholder: options.placeholder }),
  ...(options.hint === undefined ? {} : { hint: options.hint }),
});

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
      field('share', 'Share', { required: true, placeholder: 'media' }),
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
      field('host', 'Server', { required: true, placeholder: 'server.example.com' }),
      field('username', 'Username', { hint: 'Leave empty to use your SSH settings.' }),
      field('password', 'Password', { kind: 'secret', hint: 'Leave empty to sign in with your SSH key or agent.' }),
      field('keyFile', 'Key file', { placeholder: '~/.ssh/id_ed25519', hint: 'A private key to sign in with, instead of a password.' }),
      field('folder', 'Folder', { placeholder: '/srv/files' }),
      field('port', 'Port', { kind: 'port', placeholder: '22' }),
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
  };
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
      // GVFS writes a domain into the user as DOMAIN;user.
      const [domain, user] = (values.username ?? '').split(';', 2);
      if (user !== undefined && domain !== undefined) {
        values.domain = domain;
        values.username = user;
      }
      return { ok: true, provider: 'smb', values };
    }
    case 'sftp':
    case 'ssh':
      return { ok: true, provider: 'sftp', values: { host, folder: folder === '' ? '' : `/${folder}`, ...login(url) } };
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

/** An address's fields on an empty form, with the username and password typed beside the address winning. */
function withLogin(fromAddress: Partial<FormValues>, typed: FormValues): FormValues {
  const merged: FormValues = { ...emptyValues(), ...fromAddress };
  if (typed.username.trim() !== '') {
    merged.username = typed.username;
  }
  if (typed.password.trim() !== '') {
    merged.password = typed.password;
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
      return /[\s/\\]/.test(text) ? 'Type just the server’s name or address, such as nas.local.' : null;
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

/** Why the fields of one provider can't be used, by field. Empty when they can. */
export function serviceProblems(provider: ServiceId, values: FormValues): Problems {
  const problems: Problems = {};
  const filled = (key: FieldKey) => values[key].trim() !== '';
  for (const spec of providerSpec(provider).fields) {
    if (spec.kind === 'switch') {
      continue;
    }
    const text = values[spec.key].trim();
    if (text === '') {
      if (spec.required) {
        problems[spec.key] = `${spec.label} is needed.`;
      }
      continue;
    }
    const problem = valueProblem(spec.key, text, provider);
    if (problem !== null) {
      problems[spec.key] = problem;
    }
  }
  if (provider === 'sftp' && filled('password')) {
    // A password has gio mount the server, which needs to know who signs in.
    if (!filled('username')) {
      problems.username ??= 'Signing in with a password needs a username.';
    }
    if (filled('keyFile')) {
      problems.keyFile ??= 'Use a password or a key file, not both.';
    }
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
export function formProblems(provider: ProviderId, values: FormValues): Problems {
  if (provider !== 'address') {
    return serviceProblems(provider, values);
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

/** The server and port as an address writes them, with brackets around an IPv6 address. */
function hostPort(host: string, port: string): string {
  const name = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  return port === '' ? name : `${name}:${port}`;
}

/** A folder with no leading or trailing slashes, or null for none. */
function innerFolder(folder: string): string | null {
  const parts = folder.split('/').filter((part) => part !== '');
  return parts.length === 0 ? null : parts.join('/');
}

/**
 * A folder from the server's root, for SFTP and FTP, or null for none. The
 * backend reads an SFTP folder from the root when listing and when changing
 * permissions only if it starts with `/`.
 */
function rootFolder(folder: string): string | null {
  const inner = innerFolder(folder);
  return inner === null ? null : `/${inner}`;
}

/** Options with the empty ones left out. */
function options(entries: readonly (readonly [string, string])[]): Record<string, string> {
  return Object.fromEntries(entries.filter(([, value]) => value.trim() !== ''));
}

/** The scheme, root and options the backend reads for one provider's fields. */
function serviceConfig(provider: ServiceId, values: FormValues): Pick<RemoteConfig_Deserialize, 'scheme' | 'root' | 'options'> {
  const v = Object.fromEntries(Object.entries(values).map(([key, value]) => [key, key === 'password' ? value : value.trim()])) as FormValues;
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
          ['endpoint', `smb://${hostPort(v.host, v.port)}/${encodeURIComponent(v.share)}`],
          ['username', user],
          ['password', secret(v.password)],
          ['domain', domain],
        ]),
      };
    }
    case 'sftp':
      return {
        scheme: 'sftp',
        root: rootFolder(v.folder),
        options: options([
          ['endpoint', `ssh://${hostPort(v.host, v.port)}`],
          ['user', v.username],
          ['password', secret(v.password)],
          ['key', v.keyFile],
        ]),
      };
    case 'ftp':
      return {
        scheme: 'ftp',
        root: rootFolder(v.folder),
        options: options([
          ['endpoint', `${v.secure === 'true' ? 'ftps' : 'ftp'}://${hostPort(v.host, v.port)}`],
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
 * The remote the form describes, ready for `remote_save`: named `name`, or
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
