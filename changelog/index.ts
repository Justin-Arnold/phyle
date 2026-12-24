import { compareVersions, readRelease } from './model';

// Keep draft content out of the app bundle and the published changelog.
const files = import.meta.glob<unknown>(['./*.json', '!./*.draft.json'], { eager: true, import: 'default' });
export const releases = Object.entries(files)
  .map(([file, data]) => readRelease(file.slice(2, -5), data))
  .sort((a, b) => compareVersions(b.version, a.version));
