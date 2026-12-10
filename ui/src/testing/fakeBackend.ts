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
  HostKey,
  Identities_Serialize,
  ItemReport_Serialize,
  JobRequest_Deserialize,
  JournalEntry_Serialize,
  LogLine_Deserialize,
  NetworkServer_Serialize,
} from '@/api/bindings';
import { nameOf, parentOf } from '@/model/paths';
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
  /** What a connection check reports. */
  status: string;
  message?: string;
  /** Where it opens, inside it: an SFTP server's login folder. */
  home?: string;
  /** Its SFTP server's key, not trusted yet: checks and listings fail until it is. */
  hostKey?: HostKey;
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
  readonly sudoPassword = 'secret';
  readonly groups = [{ id: 'favorites', name: 'Favorites', sortOrder: 0, createdAt: 0, updatedAt: 0 }];
  favorites: { id: string; groupId: string; name: string; path: string; icon: string; color: string | null; sortOrder: number; createdAt: number; updatedAt: number }[] = [];
  recents: { path: string; name: string; visitedAt: number }[] = [];
  readonly tags = new Map<string, string>();
  drives: FakeDrive[] = [];
  remotes: FakeRemote[] = [];
  /** The servers found on the network, while it's being looked at. */
  networkServers: NetworkServer_Serialize[] = [];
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
  /** Folders whose listing fails after sending its entries, with the error it fails with. */
  readonly failingFolders = new Map<string, { code: ErrorKind; message: string }>();
  /** The listings stopped, by id. */
  readonly stoppedListings = new Set<string>();
  private readonly hung = new Map<string, () => void>();
  /** The journal, newest first: what `journal_list` returns and `journal_log` adds to. */
  journal: JournalEntry_Serialize[] = [];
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

  /** Closes the window with `running` jobs going, as the backend asks before it quits. */
  async askToQuit(running: number): Promise<void> {
    await emit('quit:asked', { running });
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
  favorite(path: string, groupId = 'favorites'): string {
    this.ids += 1;
    const id = `fav-${this.ids}`;
    const sortOrder = this.favorites.filter((each) => each.groupId === groupId).length;
    this.favorites.push({ id, groupId, name: nameOf(path), path, icon: 'folder', color: null, sortOrder, createdAt: 0, updatedAt: 0 });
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
      capabilities: { canRead: true, canWrite: true, canCreateFolders: true, canRename: true, canDelete: true, canRecursiveDelete: true, canServerSideCopy: false, canStreamMedia: false, canSearchFilenames: false, canSearchContent: false, hasPosixPermissions: false, hasOwnerGroup: false, hasSymlinks: false, isMountBacked: false },
      health: { status: 'unknown', message: null, checkedAt: null },
    };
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
      case 'folder_list':
        return this.list(args);
      case 'folder_list_stop': {
        const id = args.listing as string;
        this.stoppedListings.add(id);
        this.hung.get(id)?.();
        return null;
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
        return true;
      case 'checksum_compare': {
        const left = this.items.get(args.leftPath as string);
        const right = this.items.get(args.rightPath as string);
        const equal = left?.size === right?.size;
        return { algorithm: 'sha256', leftPath: args.leftPath, rightPath: args.rightPath, leftHash: 'a', rightHash: equal ? 'a' : 'b', leftBytes: left?.size ?? 0, rightBytes: right?.size ?? 0, equal };
      }
      case 'launch_choices':
        return {
          fileType: { key: 'ext:txt', label: 'Plain text document', mimeType: 'text/plain', extension: 'txt' },
          apps: [
            { id: 'org.gnome.TextEditor.desktop', name: 'Text Editor', description: 'Edit text files', desktopFile: '', isSystemDefault: true, isRememberedDefault: false },
            { id: 'code.desktop', name: 'Visual Studio Code', description: '', desktopFile: '', isSystemDefault: false, isRememberedDefault: false },
          ],
          rememberedAppId: null,
          systemDefaultAppId: 'org.gnome.TextEditor.desktop',
        };
      case 'groups_list':
        return this.groups;
      case 'favorites_list':
        return this.favorites;
      case 'favorite_add': {
        const added = args.favorite as { path: string; groupId?: string };
        const id = this.favorite(added.path, added.groupId ?? 'favorites');
        return this.favorites.find((each) => each.id === id);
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
          rest.splice(args.targetIndex as number, 0, moving);
          this.renumber(groupId, rest);
          if (from !== groupId) {
            this.renumber(from, this.favorites.filter((each) => each.groupId === from).sort((a, b) => a.sortOrder - b.sortOrder));
          }
        }
        return this.favorites;
      }
      case 'group_add': {
        this.ids += 1;
        const group = { id: `group-${this.ids}`, name: args.name as string, sortOrder: this.groups.length, createdAt: 0, updatedAt: 0 };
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
        return this.recents;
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
        const info = remote ? this.remoteInfo(remote) : null;
        const health = remote?.hostKey
          ? { status: 'untrusted', message: 'Phyle hasn’t connected to this server before.', checkedAt: Date.now() }
          : { status: remote?.status, message: remote?.message ?? null, checkedAt: Date.now() };
        return info && remote ? { id: remote.id, name: remote.name, scheme: 'smb', path: info.path, root: null, capabilities: info.capabilities, health } : fail('missing', 'No such remote');
      }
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
        delete remote.hostKey;
        return null;
      }
      case 'ssh_identities':
        return this.sshKeys;
      case 'remote_delete':
        this.remotes = this.remotes.filter((each) => each.id !== args.id);
        return true;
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
        return this.journal.slice(0, args.limit as number);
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
