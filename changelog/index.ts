import { compareVersions, readRelease } from './model';

// Both Astro and the app use Vite. Bundle the same files with no runtime requests.
const files = import.meta.glob<unknown>('./*.json', { eager: true, import: 'default' });
export const releases = Object.entries(files)
  .map(([file, data]) => readRelease(file.slice(2, -5), data))
  .sort((a, b) => compareVersions(b.version, a.version));
