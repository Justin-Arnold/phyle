// A stand-in for Phyle's backend in browser tests: a small in-memory file
// tree behind Tauri's IPC mock. It answers the commands the file operations
// use, runs jobs through a stand-in queue that sends `job:changed` like the
// real one, and refuses writes in `deniedFolders` without the right sudo
// password.

import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import type {
  BatchItem_Deserialize,
  BatchReport_Serialize,
  Disposal,
  ErrorKind,
  FavoriteChange,
  HostKey,
  Identities_Serialize,
  ItemReport_Serialize,
  JobRequest_Deserialize,
  JournalEntry_Serialize,
  LaunchRequest,
  LogLine_Deserialize,
  NetworkServer_Serialize,
  RemoteChanges_Deserialize,
  RemoteConfig_Deserialize,
  RemoteHealth_Serialize,
  RemotePrompt,
  RemoteInfo_Serialize,
  RemoteSettings_Serialize,
  RemoteStatus,
} from '@/api/bindings';
import { fullLocation, nameOf, parentOf } from '@/model/paths';
import { FakeJobs, type Worked } from './jobs';
import type { ListingChannel } from './listing';

export interface FakeItem {
  kind: 'directory' | 'file';
  size: number;
  modifiedAt: number;
  /** What a preview reads from the file. */
  content?: string;
}

/** A one-pixel PNG, served as every image's media URL. */
export const PIXEL_PNG =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

export interface FakeDrive {
  name: string;
  path: string;
  devicePath: string | null;
  isRemovable: boolean;
  isMounted: boolean;
  needsUnlock: boolean;
  /** Where mounting puts it; `path` once mounted. */
  mountsAt?: string;
  passphrase?: string;
  /** What appears under the mount folder once it's mounted. */
  contents?: Record<string, Partial<FakeItem>>;
}

export interface FakeRemote {
  id: string;
  name: string;
  /** How its connection stands, as the backend reports it. */
  status: RemoteStatus;
  message?: string;
  /** Where it opens, inside it: an SFTP server's login folder. */
  home?: string;
  /** Its SFTP server's key, not trusted yet: checks and listings fail until it is. */
  hostKey?: HostKey;
  /** Keys met after `hostKey` on the way, through jump hosts: each is shown once the one before is trusted. */
  laterHostKeys?: HostKey[];
  /** Its protocol: `smb` unless said. */
  scheme?: string;
  rootListsShares?: boolean;
  root?: string | null;
  /** Its settings, secrets included, which `remote_get` never gives. */
  options?: Record<string, string>;
  /** Why it can't change or go, as while a job on it runs. A rename still goes through. */
  busy?: string;
  /**
   * A code its server asks for at a login, as a second factor: listings fail
   * as needing a sign-in until a check, which asks for it, is answered with it.
   */
  code?: string;
}

/** Whether a remote's option is a secret, roughly as the backend judges one. */
function isFakeSecret(key: string): boolean {
  return /password|passphrase|token|secret/i.test(key);
}

/** Whether `path` is on the remote `id`: its top or under it. */
function onRemote(path: string, id: string): boolean {
  return path === `remote://${id}` || path.startsWith(`remote://${id}/`);
}

export interface FakeCall {
  readonly cmd: string;
  readonly args: Record<string, unknown>;
}

/** A command error as the backend sends it: a plain object, not an Error. */
function fail(code: string, message: string, path: string | null = null, batch?: unknown): never {
  throw { code, message, path, ...(batch === undefined ? {} : { batch }) };
}

export class FakeBackend {
  readonly home = '/home/test';
  readonly items = new Map<string, FakeItem>();
  /** Trashed items by the path they had, with what was inside them. */
  readonly trash = new Map<string, Map<string, FakeItem>>();
  readonly calls: FakeCall[] = [];
  /** Folders a change inside needs sudo for. */
  readonly deniedFolders = new Set<string>();
  pendingProbe?: Promise<boolean>;
  failFavoriteChange = false;
  readonly sudoPassword = 'secret';
  readonly groups = [{ id: 'favorites', name: 'Favorites', sortOrder: 0, createdAt: 0, updatedAt: 0 }];
  favorites: { isFile: boolean; id: string; groupId: string; name: string; path: string; icon: string; color: string | null; sortOrder: number; createdAt: number; updatedAt: number }[] = [];
  recents: { path: string; name: string; visitedAt: number }[] = [];
  readonly tags = new Map<string, string>();
  drives: FakeDrive[] = [];
  remotes: FakeRemote[] = [];
  /** The servers found on the network, while it's being looked at. */
  networkServers: NetworkServer_Serialize[] = [];
  /** What a found server's `.local` name gives to connect with, by its id, where this computer resolves it. */
  readonly localNames = new Map<string, string>();
  /** Why looking at the network fails, if it does. */
  networkFailure: string | null = null;
  /** The SSH keys Connect to Server offers for SFTP. */
  sshKeys: Identities_Serialize = { agent: [], agentError: null, files: [] };
  /** The URL the media server gives for a file, by its path; any other gets a one-pixel picture. */
  readonly mediaUrls = new Map<string, string>();
  /** How many entries a listing sends at a time; 0 sends a folder in one batch. */
  listingBatch = 0;
  /** How long a listing waits before each batch, in milliseconds. */
  listingDelay = 0;
  /** Folders whose listing sends its entries and then waits, until it's stopped or `release` lets it finish. */
  readonly hangingFolders = new Set<string>();
  /** Files no app opens, which `launch_default` refuses as the backend does. */
  noRecommendations = false;
  extraRecommendations = 0;
  savedApp: string | null = null;
  readonly withoutApp = new Set<string>();
  /** Folders whose listing fails after sending its entries, with the error it fails with. */
  readonly failingFolders = new Map<string, { code: ErrorKind; message: string }>();
  /** The listings stopped, by id. */
  readonly stoppedListings = new Set<string>();
  private readonly hung = new Map<string, () => void>();
  /** The journal, newest first: what `journal_list` returns and `journal_log` adds to. */
  journal: JournalEntry_Serialize[] = [];
  readonly protectedJobs = new Set<string>();
  failJournalClear = false;
  /** Whether `paths` share a device with `folder`, as `paths_same_device` answers. */
  sameDevice: (paths: readonly string[], folder: string) => boolean = () => true;
  /** The job queue: set `jobs.hold` to keep jobs running until `jobs.release()`. */
  readonly jobs = new FakeJobs((request, sudo) => this.work(request, sudo));

  /** Lets every waiting listing finish, and the folders' later listings too. */
  release(): void {
    this.hangingFolders.clear();
    for (const resume of this.hung.values()) {
      resume();
    }
  }
  private clock = 1_700_000_000;
  private ids = 0;
  /** Questions put to the window, by request, waiting for `remote_answer`. */
  private readonly asking = new Map<number, (answers: string[] | null) => void>();
  private nextRequest = 1;

  /** Puts a server's questions to the window, as a login does, and waits for the answers; null if cancelled or withdrawn. */
  async ask(prompt: Omit<RemotePrompt, 'request'>): Promise<{ request: number; answers: Promise<string[] | null> }> {
    const request = this.nextRequest++;
    const answers = new Promise<string[] | null>((resolve) => this.asking.set(request, resolve));
    await emit('remote:prompt', { ...prompt, request });
    return { request, answers };
  }

  /** Takes back questions nobody answered, as a login that stopped waiting does. */
  async withdraw(request: number): Promise<void> {
    this.asking.get(request)?.(null);
    this.asking.delete(request);
    await emit('remote:prompt-closed', { request });
  }

  /** A check of `remote`, whose server asks for its code first. */
  private async signIn(remote: FakeRemote & { code: string }): Promise<RemoteInfo_Serialize> {
    const { request, answers } = await this.ask({
      id: remote.id,
      name: '',
      instruction: 'Open your authenticator.',
      prompts: [{ text: 'Verification code: ', echo: false }],
    });
    const answered = await answers;
    await emit('remote:prompt-closed', { request });
    if (answered === null) {
      remote.status = 'authRequired';
      remote.message = `Signing in to ${remote.name} was cancelled.`;
    } else if (answered[0] === remote.code) {
      delete (remote as FakeRemote).code;
      remote.status = 'connected';
      remote.message = undefined;
    } else {
      remote.status = 'authRequired';
      remote.message = `The server refused the sign-in for ${remote.name}.`;
    }
    return this.remoteDetails(remote);
  }

  constructor(paths: Record<string, Partial<FakeItem> & { kind?: FakeItem['kind'] }> = {}) {
    this.add('/', { kind: 'directory' });
    this.add('/home', { kind: 'directory' });
    this.add(this.home, { kind: 'directory' });
    for (const [path, item] of Object.entries(paths)) {
      this.add(path, item);
    }
  }

  add(path: string, item: Partial<FakeItem> = {}): void {
    const parent = parentOf(path);
    if (parent !== null && !this.items.has(parent)) {
      this.add(parent, { kind: 'directory' });
    }
    const content = item.content;
    this.items.set(path, {
      kind: item.kind ?? 'file',
      size: item.size ?? content?.length ?? 100,
      modifiedAt: item.modifiedAt ?? (this.clock += 1),
      ...(content === undefined ? {} : { content }),
    });
  }

  has(path: string): boolean {
    return this.items.has(path);
  }

  names(folder: string): string[] {
    return this.childrenOf(folder).map(nameOf).sort();
  }

  /** The calls made of `cmd`, oldest first. */
  callsOf(cmd: string): Record<string, unknown>[] {
    return this.calls.filter((call) => call.cmd === cmd).map((call) => call.args);
  }

  /** What the jobs started asked for, oldest first; only those of `kind` when it's given. */
  started<Kind extends JobRequest_Deserialize['kind']>(kind?: Kind): Extract<JobRequest_Deserialize, { kind: Kind }>[] {
    return this.callsOf('job_start')
      .map((args) => (args.start as { request: JobRequest_Deserialize }).request)
      .filter((request): request is Extract<JobRequest_Deserialize, { kind: Kind }> => kind === undefined || request.kind === kind);
  }

  /** Reports that the servers found on the network are now `servers`, as the backend does when they change. */
  async announceNetwork(servers: NetworkServer_Serialize[]): Promise<void> {
    this.networkServers = servers;
    await emit('network:changed', { servers });
  }

  /** Says the remote `id`'s health changed, as the backend's checks do. */
  async reportHealth(id: string, health: RemoteHealth_Serialize): Promise<void> {
    const remote = this.remotes.find((each) => each.id === id);
    if (remote) {
      remote.status = health.status;
      remote.message = health.message ?? undefined;
    }
    await emit('remote:health', { id, health });
  }

  /** Closes the window with `running` jobs going, as the backend asks before it quits. */
  async askToQuit(running: number, commands = 0): Promise<void> {
    await emit('quit:asked', { running, commands });
  }

  /** Folders other apps asked to show, waiting for `shows_take`. */
  readonly shows: { folder: string; item: string | null }[] = [];

  /** Another app asks to show `shows`, as `phyle <folder>` or D-Bus does. */
  async askToShow(shows: readonly { folder: string; item: string | null }[]): Promise<void> {
    this.shows.push(...shows);
    await emit('show:asked', null);
  }

  /** Moves tags with items a job moved, all at once, and says so as the backend does. */
  async moveTagsAsAJob(moves: readonly (readonly [string, string])[]): Promise<void> {
    const moved = moves.flatMap(([from, to]) => {
      const color = this.tags.get(from);
      return color === undefined ? [] : [{ from, to, color }];
    });
    moved.forEach(({ from }) => this.tags.delete(from));
    moved.forEach(({ to, color }) => this.tags.set(to, color));
    await emit('tags:moved', null);
  }

  install(): void {
    mockIPC((cmd, payload) => this.handle(cmd, (payload ?? {}) as Record<string, unknown>), { shouldMockEvents: true });
  }

  uninstall(): void {
    clearMocks();
  }

  private childrenOf(folder: string): string[] {
    return [...this.items.keys()].filter((path) => path !== folder && parentOf(path) === folder);
  }

  /** `path` and everything inside it. */
  private tree(path: string): string[] {
    return [...this.items.keys()].filter((each) => each === path || each.startsWith(`${path}/`));
  }

  private checkAccess(folder: string | null, password: unknown): void {
    if (folder === null || !this.deniedFolders.has(folder)) {
      return;
    }
    if (password === null || password === undefined) {
      fail('denied', 'Permission denied (os error 13)', folder);
    }
    if (password !== this.sudoPassword) {
      fail('sudo_rejected', 'sudo did not accept the password.');
    }
  }

  /** Adds a favourite to a group, at its end. */
  favorite(path: string, groupId = 'favorites', isFile = false): string {
    this.ids += 1;
    const id = `fav-${this.ids}`;
    const sortOrder = this.favorites.filter((each) => each.groupId === groupId).length;
    this.favorites.push({ id, groupId, name: nameOf(path), path, isFile, icon: isFile ? 'file' : 'folder', color: null, sortOrder, createdAt: 0, updatedAt: 0 });
    return id;
  }

  /** The favourites' names in a group, in order. */
  favoriteNames(groupId = 'favorites'): string[] {
    return this.favorites
      .filter((each) => each.groupId === groupId)
      .sort((a, b) => a.sortOrder - b.sortOrder)
      .map((each) => each.name);
  }

  private renumber(groupId: string, ordered: typeof this.favorites): void {
    ordered.forEach((each, index) => {
      each.groupId = groupId;
      each.sortOrder = index;
    });
  }

  private driveInfo(drive: FakeDrive) {
    return {
      name: drive.name,
      path: drive.path,
      devicePath: drive.devicePath,
      detail: null,
      isRemovable: drive.isRemovable,
      isMounted: drive.isMounted,
      isEncrypted: drive.passphrase !== undefined,
      needsUnlock: drive.needsUnlock,
      capabilities: null,
      health: null,
    };
  }

  private remoteInfo(remote: FakeRemote) {
    return {
      name: remote.name,
      path: `remote://${remote.id}/`,
      devicePath: null,
      detail: 'smb',
      isRemovable: false,
      isMounted: true,
      isEncrypted: false,
      needsUnlock: false,
      capabilities: { canRead: true, canWrite: true, canCreateFolders: true, rootListsShares: remote.rootListsShares ?? false, canRename: true, canDelete: true, canRecursiveDelete: true, canServerSideCopy: false, canStreamMedia: false, canSearchFilenames: false, canSearchContent: false, hasPosixPermissions: false, hasOwnerGroup: false, hasSymlinks: false, isMountBacked: false },
      health: this.healthOf(remote),
    };
  }

  /** What the backend says of a remote it adds, edits or checks. */
  private remoteDetails(remote: FakeRemote): RemoteInfo_Serialize {
    const info = this.remoteInfo(remote);
    return {
      id: remote.id,
      name: remote.name,
      scheme: remote.scheme ?? 'smb',
      path: info.path,
      root: remote.root ?? null,
      capabilities: info.capabilities,
      health: { ...this.healthOf(remote), checkedAt: Math.floor(Date.now() / 1000) },
    };
  }

  private remoteById(id: unknown): FakeRemote {
    return this.remotes.find((each) => each.id === id) ?? fail('remote_config', `No remote with the id “${String(id)}” is saved.`);
  }

  /** The favourites, recent places and tags on the remote `id`. */
  private dependentsOf(id: string) {
    return {
      favorites: this.favorites.filter((each) => onRemote(each.path, id)).length,
      recents: this.recents.filter((each) => onRemote(each.path, id)).length,
      tags: [...this.tags.keys()].filter((path) => onRemote(path, id)).length,
    };
  }

  /** The remote's health as the backend would report it: a server key not trusted wins. */
  private healthOf(remote: FakeRemote): RemoteHealth_Serialize {
    return remote.hostKey
      ? { status: 'untrusted', message: 'Phyle hasn’t connected to this server before.', checkedAt: 1 }
      : { status: remote.status, message: remote.message ?? null, checkedAt: 1 };
  }

  private entry(path: string) {
    const item = this.items.get(path);
    if (!item) {
      return fail('missing', `No such item: ${path}`, path);
    }
    const name = nameOf(path);
    return {
      name,
      path,
      kind: item.kind,
      size: item.kind === 'directory' ? null : item.size,
      modifiedAt: item.modifiedAt,
      isHidden: name.startsWith('.'),
      isSymlink: false,
      isReadonly: false,
      tagColor: this.tags.get(path) ?? null,
    };
  }

  private relocate(from: string, to: string, keep: boolean): void {
    const moved = this.tree(from).map((path) => [path, this.items.get(path)] as const);
    if (!keep) {
      for (const [path] of moved) {
        this.items.delete(path);
      }
    }
    for (const [path, item] of moved) {
      if (item) {
        this.items.set(to + path.slice(from.length), { ...item });
      }
    }
  }

  /** A folder's listing, sent through the call's channel as `listingBatch` and `listingDelay` say. */
  private async list(args: Record<string, unknown>): Promise<null> {
    const path = args.path as string;
    const id = args.listing as string;
    const channel = args.batches as ListingChannel;
    const wait = () =>
      this.listingDelay > 0 ? new Promise((resolve) => setTimeout(resolve, this.listingDelay)) : Promise.resolve();
    await wait();
    const untrusted = this.remotes.find((remote) => remote.hostKey && path.startsWith(`remote://${remote.id}/`));
    if (untrusted) {
      return fail('remote_host_key_unknown', 'Phyle hasn’t connected to this server before.', path);
    }
    const asks = this.remotes.find((remote) => remote.code !== undefined && path.startsWith(`remote://${remote.id}/`));
    if (asks) {
      return fail('remote_sign_in_needed', `Nobody answered ${asks.name}’s server in time.`, path);
    }
    if (!this.items.has(path)) {
      return fail('missing', `No such folder: ${path}`, path);
    }
    const entries = this.childrenOf(path).map((child) => this.entry(child));
    const size = this.listingBatch > 0 ? this.listingBatch : Math.max(entries.length, 1);
    for (let start = 0; start < entries.length; start += size) {
      if (start > 0) {
        await wait();
      }
      if (this.stoppedListings.has(id)) {
        return fail('cancelled', 'The listing was stopped.', path);
      }
      channel.onmessage({ entries: entries.slice(start, start + size), done: false });
    }
    if (this.hangingFolders.has(path)) {
      await new Promise<void>((resolve) => this.hung.set(id, resolve));
      this.hung.delete(id);
    }
    if (this.stoppedListings.has(id)) {
      return fail('cancelled', 'The listing was stopped.', path);
    }
    const failure = this.failingFolders.get(path);
    if (failure) {
      return fail(failure.code, failure.message, path);
    }
    channel.onmessage({ entries: [], done: true });
    return null;
  }

  /** Copies or moves each item, refusing denied folders without the sudo password. */
  private transfer(mode: 'copy' | 'move', items: readonly BatchItem_Deserialize[], password: string | null): BatchReport_Serialize {
    const reports: ItemReport_Serialize[] = items.map((item, index) => {
      const report = { index, from: item.from, to: item.to, affected: false, errors: [] };
      try {
        this.checkAccess(parentOf(item.to), password);
        if (!this.items.has(item.from)) {
          fail('missing', `No such item: ${item.from}`, item.from);
        }
        if (this.items.has(item.to)) {
          if (!item.overwrite) {
            fail('exists', `Already exists: ${item.to}`, item.to);
          }
          for (const path of this.tree(item.to)) {
            this.items.delete(path);
          }
        }
        this.relocate(item.from, item.to, mode === 'copy');
        return { ...report, status: 'completed' as const, affected: true };
      } catch (error) {
        const { code, message, path } = error as { code: ErrorKind; message: string; path: string | null };
        if (code === 'sudo_rejected') {
          throw error;
        }
        return { ...report, status: 'failed' as const, errors: [{ code, message, path }] };
      }
    });
    return { items: reports, cancelled: false };
  }

  private remove(paths: readonly string[], disposal: Disposal): BatchReport_Serialize {
    const reports = paths.map((path, index) => {
      const saved = new Map(this.tree(path).map((each) => [each, this.items.get(each) as FakeItem]));
      for (const each of saved.keys()) {
        this.items.delete(each);
      }
      if (disposal === 'trash') {
        this.trash.set(path, saved);
      }
      return { index, from: path, to: null, status: 'completed' as const, affected: true, errors: [] };
    });
    return { items: reports, cancelled: false };
  }

  private restore(paths: readonly string[]): BatchReport_Serialize {
    const reports = paths.map((path, index): ItemReport_Serialize => {
      const saved = this.trash.get(path);
      if (!saved) {
        const message = 'This item is no longer in the Trash and cannot be restored.';
        return { index, from: path, to: null, status: 'failed', affected: false, errors: [{ code: 'missing', message, path }] };
      }
      for (const [each, item] of saved) {
        this.items.set(each, item);
      }
      this.trash.delete(path);
      return { index, from: path, to: null, status: 'completed', affected: true, errors: [] };
    });
    return { items: reports, cancelled: false };
  }

  /** What a job does to the tree. */
  private work(request: JobRequest_Deserialize, sudo: string | null): Worked {
    switch (request.kind) {
      case 'cleanup': {
        const paths = request.items.map(item => item.path);
        if (request.action !== 'move') {
          return { outcome: { kind: 'batch', report: this.remove(paths, request.action) } };
        }
        const items = paths.map(from => ({
          from, to: `${request.destination!.path}/${nameOf(from)}`, overwrite: false, symlinkMode: 'preserve' as const,
        }));
        return { outcome: { kind: 'batch', report: this.transfer('move', items, null) } };
      }
      case 'copy':
      case 'move':
        return { outcome: { kind: 'batch', report: this.transfer(request.kind, request.items, sudo) } };
      case 'delete':
        return { outcome: { kind: 'batch', report: this.remove(request.paths, request.disposal) } };
      case 'restore':
        return { outcome: { kind: 'batch', report: this.restore(request.paths) } };
      case 'sync': {
        const trashed = this.remove(request.trash, 'trash');
        const blocked = new Set(trashed.items.filter((item) => item.status !== 'completed').map((item) => item.from));
        const copied = this.transfer('copy', request.items.filter((item) => !blocked.has(item.to)), sudo);
        return { outcome: { kind: 'synced', trashed, copied } };
      }
      case 'archive': {
        this.checkAccess(parentOf(request.destination), sudo);
        if (this.items.has(request.destination) && !request.overwrite) {
          return fail('exists', `Already exists: ${request.destination}`, request.destination);
        }
        this.add(request.destination, { size: 500 });
        return { outcome: { kind: 'packed' } };
      }
      case 'extract': {
        const paths = request.paths.map((path) => {
          const folder = `${request.destinationDirectory}/${nameOf(path).replace(/\.(zip|7z|tar(\.gz|\.zst)?)$/i, '')}`;
          this.add(folder, { kind: 'directory' });
          this.add(`${folder}/inside.txt`, { content: 'inside' });
          return folder;
        });
        return { outcome: { kind: 'extracted', paths } };
      }
      case 'rename':
        for (const step of request.steps) {
          this.relocate(step.from, step.to, false);
        }
        return { outcome: { kind: 'renamed', renamed: { cancelled: false, failure: null, stuck: null } } };
      case 'measure': {
        const paths = request.paths.flatMap((path) => this.tree(path));
        const files = paths.filter((path) => this.items.get(path)?.kind === 'file');
        const bytes = files.reduce((sum, path) => sum + (this.items.get(path)?.size ?? 0), 0);
        const sizes = { logicalBytes: bytes, diskBytes: bytes, files: files.length, directories: paths.length - files.length, symlinks: 0, skipped: 0 };
        return { outcome: { kind: 'measured', sizes } };
      }
    }
  }

  private handle(cmd: string, args: Record<string, unknown>): unknown {
    this.calls.push({ cmd, args });
    if (this.jobs.answers(cmd)) {
      return this.jobs.answer(cmd, args);
    }
    switch (cmd) {
      case 'folder_home':
        return this.home;
      case 'shows_take':
        return this.shows.splice(0);
      case 'folder_list':
        return this.list(args);
      case 'folder_list_stop': {
        const id = args.listing as string;
        this.stoppedListings.add(id);
        this.hung.get(id)?.();
        return null;
      }
      case 'entry_exists': {
        const pending = this.pendingProbe;
        this.pendingProbe = undefined;
        return pending ?? this.items.has(args.path as string);
      }
      case 'entry_details':
        return { ...this.entry(args.path as string), createdAt: null, accessedAt: null, permissions: null };
      case 'entry_rename': {
        const from = args.from as string;
        const to = args.to as string;
        this.checkAccess(parentOf(to), args.sudoPassword);
        if (this.items.has(to)) {
          return fail('exists', `Already exists: ${to}`, to);
        }
        this.relocate(from, to, false);
        return null;
      }
      case 'folder_create':
      case 'file_create': {
        const path = args.path as string;
        this.checkAccess(parentOf(path), args.sudoPassword);
        if (this.items.has(path)) {
          return fail('exists', `Already exists: ${path}`, path);
        }
        this.add(path, { kind: cmd === 'folder_create' ? 'directory' : 'file', size: 0 });
        return null;
      }
      case 'paths_same_device':
        return this.sameDevice(args.paths as string[], args.targetDirectory as string);
      case 'checksum_compare': {
        const left = this.items.get(args.leftPath as string);
        const right = this.items.get(args.rightPath as string);
        const equal = left?.size === right?.size;
        return { algorithm: 'sha256', leftPath: args.leftPath, rightPath: args.rightPath, leftHash: 'a', rightHash: equal ? 'a' : 'b', leftBytes: left?.size ?? 0, rightBytes: right?.size ?? 0, equal };
      }
      case 'launch_default':
        if (this.withoutApp.has(args.path as string)) {
          fail('no_default_app', 'No app is set to open this kind of file.', args.path as string);
        }
        return null;
      case 'launch_icon':
        return null;
      case 'launch_reset_default':
        this.savedApp = null;
        return null;
      case 'launch_with': {
        const request = args.request as LaunchRequest;
        if (request.paths.length >= 10 && !request.confirmed) {
          return { appName: 'Text Editor', appId: request.appId, count: request.paths.length };
        }
        if (request.remember) {
          this.savedApp = request.appId;
        }
        return null;
      }
      case 'launch_choices': {
        const hasSystem = !this.noRecommendations && !this.withoutApp.has((args.paths as string[])[0]!);
        return {
          fileType: { key: 'mime:text/plain', label: 'Plain text document', mimeType: 'text/plain', extension: 'txt' },
          otherApps: [{ id: 'kate.desktop', name: 'Kate', isSystemDefault: false, isRememberedDefault: false }],
          apps: this.noRecommendations ? [] : [
            { id: 'org.gnome.TextEditor.desktop', name: 'Text Editor', isSystemDefault: hasSystem, isRememberedDefault: this.savedApp === 'org.gnome.TextEditor.desktop' },
            { id: 'code.desktop', name: 'Visual Studio Code', isSystemDefault: false, isRememberedDefault: this.savedApp === 'code.desktop' },
            ...Array.from({ length: this.extraRecommendations }, (_, index) => ({
              id: `viewer-${index}.desktop`, name: `Viewer ${index + 1}`, isSystemDefault: false, isRememberedDefault: false,
            })),
          ],
          hasSavedDefault: this.savedApp !== null,
          rememberedAppId: this.savedApp,
          systemDefaultAppId: hasSystem ? 'org.gnome.TextEditor.desktop' : null,
        };
      }
      case 'groups_list':
        return this.groups;
      // Copies, as the real backend's answers are: a store that keeps the
      // same array would never see it change.
      case 'favorites_list':
        return this.favorites.map((each) => ({ ...each }));
      case 'favorites_change': {
        if (this.failFavoriteChange) {
          return fail('db', 'Couldn’t save favourites');
        }
        const change = args.change as FavoriteChange;
        if (change.action === 'remove') {
          this.favorites = this.favorites.filter((each) => !change.ids.includes(each.id));
        } else {
          const group = change.action === 'add' ? 'favorites' : change.group;
          if (!this.groups.some((each) => each.id === group)) {
            return fail('missing', 'The group no longer exists.');
          }
          const members = this.favorites.filter((each) => each.groupId === group).sort((a, b) => a.sortOrder - b.sortOrder);
          let index = change.action === 'add' ? members.length : change.index ?? members.length;
          const copy = change.action === 'copy' ? this.favorites.find((each) => each.id === change.id) : null;
          const items = change.action === 'copy' ? (copy ? [copy] : []) : change.items;
          for (const item of items) {
            const saved = members.some((each) => fullLocation(each.path, this.home) === fullLocation(item.path, this.home));
            if (!saved) {
              const id = this.favorite(item.path, group, item.isFile);
              const added = this.favorites.at(-1)!;
              added.name = item.name;
              if (copy) {
                Object.assign(added, copy, { id, groupId: group });
              }
              members.splice(index++, 0, added);
            }
          }
          this.renumber(group, members);
        }
        for (const group of this.groups) {
          this.renumber(group.id, this.favorites.filter((each) => each.groupId === group.id).sort((a, b) => a.sortOrder - b.sortOrder));
        }
        return this.favorites.map((each) => ({ ...each }));
      }
      case 'favorite_add': {
        // As the backend does, a path already saved comes back as it is, in its own group.
        const added = args.favorite as { path: string; groupId?: string };
        const saved = this.favorites.find((each) => each.path === added.path && each.groupId === (added.groupId ?? 'favorites'));
        const id = saved?.id ?? this.favorite(added.path, added.groupId ?? 'favorites');
        return this.favorites.find((each) => each.id === id);
      }
      case 'favorite_rename': {
        if (this.failFavoriteChange) {
          return fail('db', 'Couldn’t save favourites');
        }
        const saved = this.favorites.find((item) => item.id === args.id);
        if (!saved) {
          return fail('missing', 'The shortcut no longer exists.');
        }
        const name = (args.name as string).trim();
        if (!name) {
          return fail('invalid_input', 'Enter a shortcut name.');
        }
        saved.name = name;
        return { ...saved };
      }
      case 'favorite_remove':
        this.favorites = this.favorites.filter((each) => each.id !== args.id);
        return null;
      case 'favorite_move': {
        const moving = this.favorites.find((each) => each.id === args.id);
        const groupId = args.targetGroupId as string;
        if (moving) {
          const from = moving.groupId;
          const rest = this.favorites.filter((each) => each.groupId === groupId && each.id !== moving.id).sort((a, b) => a.sortOrder - b.sortOrder);
          if (rest.some((each) => fullLocation(each.path, this.home) === fullLocation(moving.path, this.home))) {
            return this.favorites;
          }
          rest.splice(args.targetIndex as number, 0, moving);
          this.renumber(groupId, rest);
          if (from !== groupId) {
            this.renumber(from, this.favorites.filter((each) => each.groupId === from).sort((a, b) => a.sortOrder - b.sortOrder));
          }
        }
        return this.favorites;
      }
      case 'group_rename':
      case 'group_add': {
        const name = (args.name as string).trim();
        if (!name || this.groups.some((each) => each.id !== args.id && each.name.toLowerCase() === name.toLowerCase())) {
          return fail('invalid_input', 'Choose a unique group name.');
        }
        if (args.id !== undefined) {
          const group = this.groups.find((each) => each.id === args.id);
          if (!group || group.id === 'favorites') {
            return fail('invalid_input', 'Cannot rename this group.');
          }
          group.name = name;
          return { ...group };
        }
        this.ids += 1;
        const group = { id: `group-${this.ids}`, name, sortOrder: this.groups.length, createdAt: 0, updatedAt: 0 };
        this.groups.push(group);
        return group;
      }
      case 'group_remove': {
        const index = this.groups.findIndex((each) => each.id === args.id);
        if (index > 0) {
          this.groups.splice(index, 1);
          this.favorites = this.favorites.filter((each) => each.groupId !== args.id);
        }
        return null;
      }
      case 'recents_list':
        return this.recents.map((each) => ({ ...each }));
      case 'recents_remove':
        this.recents = this.recents.filter((each) => each.path !== args.path);
        return null;
      case 'recents_clear':
        this.recents = [];
        return null;
      case 'tags_list':
        return Object.fromEntries(this.tags);
      case 'tags_set':
        for (const path of args.paths as string[]) {
          if (args.color === null) {
            this.tags.delete(path);
          } else {
            this.tags.set(path, args.color as string);
          }
        }
        return null;
      case 'network_browse':
        if (args.on && this.networkFailure !== null) {
          return fail('io', this.networkFailure);
        }
        return args.on ? this.networkServers : [];
      case 'network_servers':
        return this.networkServers;
      case 'drives_list':
        return [...this.drives.map((drive) => this.driveInfo(drive)), ...this.remotes.map((remote) => this.remoteInfo(remote))];
      case 'drive_unlock': {
        const drive = this.drives.find((each) => each.devicePath === args.devicePath);
        if (!drive || drive.passphrase !== args.password) {
          return fail('unlock_rejected', 'The passphrase was not accepted.');
        }
        drive.needsUnlock = false;
        return this.driveInfo(drive);
      }
      case 'drive_mount': {
        const drive = this.drives.find((each) => each.devicePath === args.devicePath);
        if (!drive) {
          return fail('missing', 'No such drive');
        }
        drive.isMounted = true;
        drive.path = drive.mountsAt ?? drive.path;
        this.add(drive.path, { kind: 'directory' });
        for (const [path, item] of Object.entries(drive.contents ?? {})) {
          this.add(path, item);
        }
        return this.driveInfo(drive);
      }
      case 'drive_eject': {
        const drive = this.drives.find((each) => each.devicePath === args.devicePath);
        const mountPaths = drive ? [drive.path] : [];
        if (drive) {
          for (const path of this.tree(drive.path)) {
            this.items.delete(path);
          }
          drive.isMounted = false;
        }
        return { ejected: true, mountPaths };
      }
      case 'remote_test': {
        const remote = this.remotes.find((each) => each.id === args.id);
        if (!remote) {
          return fail('missing', 'No such remote');
        }
        if (remote.code !== undefined) {
          return this.signIn(remote as FakeRemote & { code: string });
        }
        return this.remoteDetails(remote);
      }
      case 'remote_answer': {
        const answer = this.asking.get(args.request as number);
        this.asking.delete(args.request as number);
        answer?.((args.answers as string[] | null) ?? null);
        return answer !== undefined;
      }
      case 'remote_add': {
        const config = args.config as RemoteConfig_Deserialize;
        if (this.remotes.some((each) => each.id === config.id)) {
          return fail('remote_exists', `A remote with the id “${config.id}” is already saved.`);
        }
        const remote: FakeRemote = {
          id: config.id,
          name: config.name,
          status: 'connected',
          scheme: config.scheme,
          root: config.root ?? null,
          options: { ...config.options },
        };
        this.remotes.push(remote);
        void emit('remotes:changed', null);
        return this.remoteDetails(remote);
      }
      case 'remote_get': {
        const remote = this.remoteById(args.id);
        const options = Object.entries(remote.options ?? {});
        const settings: RemoteSettings_Serialize = {
          id: remote.id,
          name: remote.name,
          scheme: remote.scheme ?? 'smb',
          root: remote.root ?? null,
          options: Object.fromEntries(options.filter(([key]) => !isFakeSecret(key))),
          secrets: options.map(([key]) => key).filter(isFakeSecret).sort(),
        };
        return settings;
      }
      case 'remote_update': {
        const remote = this.remoteById(args.id);
        const changes = args.changes as RemoteChanges_Deserialize;
        const root = changes.root?.trim() || null;
        const moves = root !== (remote.root ?? null) || Object.keys(changes.options ?? {}).length > 0 || (changes.clear ?? []).length > 0;
        if (moves && remote.busy) {
          return fail('remote_busy', remote.busy);
        }
        const options = { ...remote.options, ...changes.options };
        for (const key of changes.clear ?? []) {
          delete options[key];
        }
        Object.assign(remote, { name: changes.name.trim(), root, options });
        void emit('remotes:changed', null);
        return this.remoteDetails(remote);
      }
      case 'network_connect_address': {
        const server = this.networkServers.find((each) => each.id === args.id);
        const service = server?.services.find((each) => each.kind === args.kind && each.port === args.port);
        return service ? (this.localNames.get(server!.id) ?? service.address) : null;
      }
      case 'remote_dependents':
        return this.dependentsOf(args.id as string);
      case 'remote_home': {
        const remote = this.remotes.find((each) => each.id === args.id);
        return remote ? `remote://${remote.id}/${remote.home ?? ''}` : fail('missing', 'No such remote');
      }
      case 'remote_host_key':
        return this.remotes.find((each) => each.id === args.id)?.hostKey ?? null;
      case 'remote_trust_host_key': {
        const remote = this.remotes.find((each) => each.id === args.id);
        if (!remote?.hostKey || remote.hostKey.fingerprint !== args.fingerprint) {
          return fail('remote_host_key_unknown', 'The server’s key changed since it was shown.');
        }
        const next = remote.laterHostKeys?.shift();
        if (next) {
          remote.hostKey = next;
        } else {
          delete remote.hostKey;
        }
        return null;
      }
      case 'ssh_identities':
        return this.sshKeys;
      case 'remote_delete': {
        const id = args.id as string;
        const remote = this.remotes.find((each) => each.id === id);
        if (remote?.busy) {
          return fail('remote_busy', remote.busy);
        }
        this.remotes = this.remotes.filter((each) => each.id !== id);
        this.favorites = this.favorites.filter((each) => !onRemote(each.path, id));
        this.recents = this.recents.filter((each) => !onRemote(each.path, id));
        [...this.tags.keys()].filter((path) => onRemote(path, id)).forEach((path) => this.tags.delete(path));
        void emit('remotes:changed', null);
        return remote !== undefined;
      }
      case 'remote_set_open':
        return [];
      case 'preview_text': {
        const content = this.items.get(args.path as string)?.content ?? '';
        const max = (args.maxBytes as number | null) ?? content.length;
        return { text: content.slice(0, max), truncated: content.length > max, bytesRead: Math.min(max, content.length) };
      }
      case 'preview_bytes':
        return new TextEncoder().encode(this.items.get(args.path as string)?.content ?? '').buffer;
      case 'preview_stream_url':
        return this.mediaUrls.get(args.path as string) ?? PIXEL_PNG;
      case 'git_info':
        return null;
      case 'checksum_file': {
        const item = this.items.get(args.path as string);
        return { algorithm: 'sha256', path: args.path, hash: `sha256-of-${item?.size ?? 0}`, bytes: item?.size ?? 0 };
      }
      case 'search_run': {
        const root = args.root as string;
        const query = (args.query as string).toLowerCase();
        const results = [...this.items.keys()]
          .filter((path) => path !== root && path.startsWith(`${root}/`) && nameOf(path).toLowerCase().includes(query))
          .map((path) => {
            const item = this.items.get(path);
            const name = nameOf(path);
            const at = name.toLowerCase().indexOf(query);
            return {
              name,
              path,
              parentPath: parentOf(path) ?? '/',
              kind: item?.kind === 'directory' ? 'directory' : 'file',
              category: item?.kind === 'directory' ? 'directory' : 'file',
              size: item?.kind === 'directory' ? null : (item?.size ?? 0),
              modifiedAt: item?.modifiedAt ?? null,
              matchSource: 'name',
              matchIndices: Array.from({ length: query.length }, (_, index) => at + index),
              score: 1,
            };
          });
        void emit('search:results', {
          jobId: args.jobId,
          root,
          query: args.query,
          scannedEntries: this.items.size,
          matchedEntries: results.length,
          done: true,
          results,
        });
        return { results, scannedEntries: this.items.size, matchedEntries: results.length };
      }
      case 'journal_list':
      case 'journal_clear': {
        const clearable = (entry: JournalEntry_Serialize) => entry.finishedAt !== null && !this.protectedJobs.has(entry.id);
        if (cmd === 'journal_clear') {
          if (this.failJournalClear) {
            return fail('db', 'The journal is busy');
          }
          this.journal = this.journal.filter((entry) => !clearable(entry));
        }
        return { entries: this.journal.slice(0, args.limit as number), canClear: this.journal.some(clearable) };
      }
      case 'journal_log': {
        const line = args.line as LogLine_Deserialize;
        const at = (this.clock += 1);
        const entry: JournalEntry_Serialize = {
          id: `log-${(this.ids += 1)}`,
          kind: 'log',
          operation: line.operation,
          label: line.label,
          detail: line.detail ?? '',
          path: line.path ?? null,
          status: line.failed ? 'failed' : 'completed',
          progress: null,
          error: null,
          createdAt: at,
          updatedAt: at,
          finishedAt: at,
        };
        this.journal.unshift(entry);
        void emit('journal:changed', null);
        return entry;
      }
      case 'watch_folders':
        return args.paths;
      case 'clipboard_put_files':
        return true;
      case 'clipboard_get_files':
      case 'prefs_load':
        return null;
      default:
        // recents_push, tags_move, launch_*, prefs_save and the like succeed quietly.
        return null;
    }
  }
}
