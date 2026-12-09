import type { Entry } from '@/model/entry';
import { SYNTHETIC_ROOT, gather, oneBatch, type FolderSource } from './folderSource';

/** The generated folders, by name under `SYNTHETIC_ROOT`, and their sizes. */
export const SYNTHETIC_FOLDERS: Readonly<Record<string, number>> = {
  '50000-items': 50_000,
  '5000-items': 5_000,
  '200-items': 200,
};

const extensions = ['jpg', 'png', 'txt', 'pdf', 'rs', 'md', 'mkv', 'flac', 'tar.gz', ''];
// 2026-01-01, in whole seconds as the backend sends times.
const START = 1_767_225_600;

/** A small, fast generator, so every run makes the same listing. */
function seeded(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state * 1_664_525 + 1_013_904_223) >>> 0;
    return state / 0x1_0000_0000;
  };
}

/** `count` entries in `folder`: about one in twenty a folder, the rest files. */
export function syntheticListing(folder: string, count: number): Entry[] {
  const random = seeded(count);
  const entries: Entry[] = [];
  for (let index = 0; index < count; index += 1) {
    const isFolder = random() < 0.05;
    const extension = extensions[Math.floor(random() * extensions.length)] ?? '';
    const stem = `item ${String(index + 1).padStart(5, '0')}`;
    const name = isFolder || extension === '' ? stem : `${stem}.${extension}`;
    entries.push({
      name,
      path: `${folder}/${name}`,
      kind: isFolder ? 'directory' : 'file',
      size: isFolder ? null : Math.floor(random() * 50_000_000),
      modifiedAt: START + Math.floor(random() * 30_000_000),
      isHidden: random() < 0.02,
      isSymlink: false,
      isReadonly: false,
      tagColor: null,
    });
  }
  return entries;
}

function rootListing(): Entry[] {
  return Object.keys(SYNTHETIC_FOLDERS).map((name) => ({
    name,
    path: `${SYNTHETIC_ROOT}/${name}`,
    kind: 'directory',
    size: null,
    modifiedAt: START,
    isHidden: false,
    isSymlink: false,
    isReadonly: true,
    tagColor: null,
  }));
}

/** Generated folders only; the home folder is the generated root. */
export function syntheticSource(): FolderSource {
  const cache = new Map<string, Entry[]>();

  async function listed(path: string): Promise<Entry[]> {
    const cached = cache.get(path);
    if (cached) {
      return cached;
    }
    const name = path.slice(SYNTHETIC_ROOT.length + 1);
    const count = SYNTHETIC_FOLDERS[name];
    const listing = path === SYNTHETIC_ROOT ? rootListing() : count === undefined ? [] : syntheticListing(path, count);
    cache.set(path, listing);
    return listing;
  }

  return {
    async home() {
      return SYNTHETIC_ROOT;
    },
    stream: (path, _sudoPassword, onBatch) => oneBatch(path, () => listed(path), onBatch),
    list: (path, _sudoPassword, options = {}) =>
      gather((onBatch) => oneBatch(path, () => listed(path), onBatch), options.signal),
    async watch() {},
    onChanged() {
      return () => {};
    },
  };
}
