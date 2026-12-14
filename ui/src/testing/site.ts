// Only loaded by the site's capture script. All paths and connections are fixtures.
import { mockWindows } from '@tauri-apps/api/mocks';
import { emit } from '@tauri-apps/api/event';
import { useSettings } from '@/stores/settings';
import { FakeBackend } from './fakeBackend';
import { usePane } from '@/stores/pane';
import { useLayout } from '@/stores/layout';
import { useTransfers } from '@/stores/transfers';
import { useFolderCompare } from '@/stores/folderCompare';

const project = '/Projects/Highlands';
const archive = 'remote://vault/Highlands';
const backup = '/Backups/Highlands';
const backend = new FakeBackend();
backend.remotes = [
  { id: 'vault', name: 'Field Archive', scheme: 'sftp', status: 'connected' },
  { id: 'studio', name: 'Studio Share', scheme: 'smb', status: 'idle' },
];
backend.networkServers = [{
  id: 'ridge.invalid', name: 'Ridge', host: 'ridge.invalid', addresses: [],
  services: [{ kind: 'smb', port: 445, address: 'smb://ridge.invalid', remote: null }],
}];

const shared = ['Audio', 'Footage', 'Maps', 'Stills', 'Storyboards'];
const files: Record<string, number> = {
  'call-sheet.pdf': 383000,
  'credits.txt': 1250,
  'field-notes.md': 8600,
  'locations.csv': 12500,
  'mix.wav': 45600000,
  'poster.png': 3580000,
  'rough-cut.mp4': 824000000,
  'subtitles.srt': 28000,
  'trailer.mp4': 126000000,
};
const additions = ['mix.wav', 'poster.png', 'rough-cut.mp4', 'trailer.mp4'];
let modifiedAt = 1739350800;
for (const name of [...shared, ...Object.keys(files)]) {
  modifiedAt -= 3380;
  const item = files[name] ? { size: files[name], modifiedAt } : { kind: 'directory' as const, modifiedAt };
  backend.add(project + '/' + name, item);
  if (!additions.includes(name)) {
    backend.add(archive + '/' + name, item);
    backend.add(backup + '/' + name, item);
  }
}
backend.add(archive + '/Dailies', { kind: 'directory', modifiedAt });
backend.add(archive + '/originals.tar', { size: 6400000000, modifiedAt });
backend.add(archive + '/sound-check.wav', { size: 28100000, modifiedAt });
backend.favorite('/Projects');
backend.favorite(project);
backend.favorite('/Backups');
backend.tags.set(project + '/Footage', 'green');
backend.tags.set(project + '/rough-cut.mp4', 'yellow');

mockWindows('main');
backend.install();
await import('../main');

const left = usePane('left');
const right = usePane('right');
while (!left.location || !right.location) {
  await new Promise(requestAnimationFrame);
}
useLayout().set({ previewVisible: false, sidebarWidth: 280, split: 50 });
useSettings().update({ dateFormat: 'iso', columnWidths: { name: 180, size: 80, modified: 152 } });
await Promise.all([left.open(project), right.open(archive)]);
left.focusPath(project + '/rough-cut.mp4');

export function queue() {
  backend.jobs.hold = true;
  for (const name of ['rough-cut.mp4', 'mix.wav', 'trailer.mp4']) {
    void useTransfers().transfer([project + '/' + name], archive, 'copy');
  }
}

export async function progress() {
  const running = [...backend.jobs.jobs.values()].find(job => job.state.status === 'running');
  if (!running) throw new Error('Missing running transfer');
  const { state } = running;
  await emit('job:changed', {
    ...state, progress: { ...state.progress, processedBytes: 516000000, totalBytes: files['rough-cut.mp4'] },
  });
}

export async function compare() {
  // Phyle compares two local folders. Supply the fake IPC result for the backup.
  await right.open(backup);
  backend.comparison = {
    leftRoot: project, rightRoot: backup, truncated: false,
    onlyLeft: additions.length, onlyRight: 0, differing: 0,
    identical: backend.names(backup).length,
    entries: additions.map((name) => {
      const item = backend.items.get(project + '/' + name)!;
      return {
        relativePath: name, name, isDir: false, status: 'only_left',
        left: { size: item.size, modifiedAt: item.modifiedAt, isDir: false }, right: null,
      };
    }),
  };
  useFolderCompare().open(project, backup);
}
