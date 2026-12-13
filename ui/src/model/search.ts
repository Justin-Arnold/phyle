// The search dialog's filters, as the backend's search options and as the
// chips that show which are set. Times are whole seconds, as the backend
// compares them with items' change times.

import type { SearchOptions_Deserialize } from '@/api/bindings';

export type SearchMatch = 'names' | 'contents' | 'both';
export type SearchKind = 'any' | 'files' | 'folders';
export type SearchAge = 'any' | 'today' | 'week' | 'month' | 'year';
export type SearchSize = 'any' | 'small' | 'medium' | 'large' | 'huge';
export type ContentLimit = 4 | 24 | 100;

export interface SearchFilters {
  /** Search the active folder, or the home folder. */
  readonly root: 'folder' | 'home';
  /** All subfolders, or only the folder itself. */
  readonly deep: boolean;
  readonly match: SearchMatch;
  readonly kind: SearchKind;
  /** Extensions without dots, at most `MAX_EXTENSIONS`. */
  readonly extensions: readonly string[];
  readonly age: SearchAge;
  readonly size: SearchSize;
  readonly hidden: boolean;
  /** Local searches only: skip what .gitignore and .ignore files list. */
  readonly respectIgnore: boolean;
  /** Local searches only. */
  readonly followSymlinks: boolean;
  /** Content searches only. */
  readonly caseSensitive: boolean;
  readonly regex: boolean;
  /** The biggest file whose contents are searched, in MB. */
  readonly contentLimit: ContentLimit;
}

export const MAX_EXTENSIONS = 32;
export const RESULT_LIMIT = 120;

export const defaultFilters: SearchFilters = {
  root: 'folder',
  deep: true,
  match: 'names',
  kind: 'any',
  extensions: [],
  age: 'any',
  size: 'any',
  hidden: false,
  respectIgnore: true,
  followSymlinks: false,
  caseSensitive: false,
  regex: false,
  contentLimit: 24,
};

const MB = 1024 * 1024;
const DAY = 24 * 60 * 60;

/** The size buckets' bounds in bytes: at least `min`, under `max`. */
export const SIZE_BOUNDS: Record<Exclude<SearchSize, 'any'>, { min: number | null; max: number | null }> = {
  small: { min: null, max: MB },
  medium: { min: MB, max: 100 * MB },
  large: { min: 100 * MB, max: 1024 * MB },
  huge: { min: 1024 * MB, max: null },
};

/** When an age starts, in whole seconds: today from local midnight, the others counted back from now. */
export function ageStart(age: SearchAge, now: Date): number | null {
  const seconds = Math.floor(now.getTime() / 1000);
  switch (age) {
    case 'any':
      return null;
    case 'today': {
      const midnight = new Date(now);
      midnight.setHours(0, 0, 0, 0);
      return Math.floor(midnight.getTime() / 1000);
    }
    case 'week':
      return seconds - 7 * DAY;
    case 'month':
      return seconds - 30 * DAY;
    case 'year':
      return seconds - 365 * DAY;
  }
}

/** Extensions typed as "jpg, .png  webp": lowercase, without dots, no repeats, at most `MAX_EXTENSIONS`. */
export function parseExtensions(text: string): string[] {
  const found = text
    .split(/[\s,;]+/)
    .map((part) => part.trim().replace(/^\.+/, '').toLowerCase())
    .filter((part) => part !== '' && !part.includes('/'));
  return [...new Set(found)].slice(0, MAX_EXTENSIONS);
}

/** The backend's options for `filters`; `local` says whether the root is a local folder. */
export function searchOptions(filters: SearchFilters, local: boolean, now: Date): SearchOptions_Deserialize {
  const bounds = filters.size === 'any' ? { min: null, max: null } : SIZE_BOUNDS[filters.size];
  const contents = filters.match !== 'names';
  return {
    limit: RESULT_LIMIT,
    matchScope: filters.match === 'names' ? 'name' : filters.match === 'contents' ? 'content' : 'all',
    includeHidden: filters.hidden,
    respectIgnore: local ? filters.respectIgnore : false,
    followSymlinks: local ? filters.followSymlinks : false,
    includeFiles: filters.kind !== 'folders',
    // Folders have no contents to match, so a contents search leaves them out.
    includeDirectories: filters.kind !== 'files' && filters.match !== 'contents',
    maxDepth: filters.deep ? null : 1,
    extensions: [...filters.extensions],
    minSizeBytes: bounds.min,
    maxSizeBytes: bounds.max,
    modifiedAfter: ageStart(filters.age, now),
    modifiedBefore: null,
    caseSensitive: contents ? filters.caseSensitive : false,
    regex: contents ? filters.regex : false,
    maxContentBytes: filters.contentLimit * MB,
  };
}

/** A filter that's set, as a chip: what it says, and the filters with it cleared. */
export interface SearchChip {
  readonly id: string;
  readonly label: string;
  readonly cleared: SearchFilters;
}

const AGES: Record<SearchAge, string> = {
  any: '',
  today: 'Changed today',
  week: 'Changed in the last 7 days',
  month: 'Changed in the last 30 days',
  year: 'Changed in the last year',
};

const SIZES: Record<SearchSize, string> = {
  any: '',
  small: 'Under 1 MB',
  medium: '1–100 MB',
  large: '100 MB–1 GB',
  huge: '1 GB and over',
};

/** The chips for the filters that differ from the defaults, each removable. */
export function searchChips(filters: SearchFilters): SearchChip[] {
  const chips: SearchChip[] = [];
  const add = (id: string, label: string, change: Partial<SearchFilters>) =>
    chips.push({ id, label, cleared: { ...filters, ...change } });
  if (filters.root === 'home') {
    add('root', 'In the home folder', { root: defaultFilters.root });
  }
  if (!filters.deep) {
    add('deep', 'This folder only', { deep: true });
  }
  if (filters.kind !== 'any') {
    add('kind', filters.kind === 'files' ? 'Files only' : 'Folders only', { kind: 'any' });
  }
  for (const extension of filters.extensions) {
    add(`ext:${extension}`, `.${extension}`, { extensions: filters.extensions.filter((each) => each !== extension) });
  }
  if (filters.age !== 'any') {
    add('age', AGES[filters.age], { age: 'any' });
  }
  if (filters.size !== 'any') {
    add('size', SIZES[filters.size], { size: 'any' });
  }
  if (filters.hidden) {
    add('hidden', 'Hidden files', { hidden: false });
  }
  if (!filters.respectIgnore) {
    add('ignore', 'Ignored files too', { respectIgnore: true });
  }
  if (filters.followSymlinks) {
    add('symlinks', 'Following links', { followSymlinks: false });
  }
  if (filters.match !== 'names') {
    if (filters.caseSensitive) {
      add('case', 'Match case', { caseSensitive: false });
    }
    if (filters.regex) {
      add('regex', 'Regular expression', { regex: false });
    }
    if (filters.contentLimit !== defaultFilters.contentLimit) {
      add('limit', `Files up to ${filters.contentLimit} MB`, { contentLimit: defaultFilters.contentLimit });
    }
  }
  return chips;
}

/** A name split into runs, marked where the query matched; `indices` count characters, not UTF-16 units. */
export function highlightRuns(name: string, indices: readonly number[]): { text: string; hit: boolean }[] {
  const characters = Array.from(name);
  const hits = new Set(indices);
  const runs: { text: string; hit: boolean }[] = [];
  characters.forEach((character, index) => {
    const hit = hits.has(index);
    const last = runs.at(-1);
    if (last && last.hit === hit) {
      last.text += character;
    } else {
      runs.push({ text: character, hit });
    }
  });
  return runs;
}

/**
 * A content hit's line split around its match. The backend gives the match
 * as UTF-8 byte offsets into the line; out-of-range or reversed offsets show
 * the line unmarked.
 */
export function snippetRuns(line: string, startByte?: number, endByte?: number): { text: string; hit: boolean }[] {
  const bytes = new TextEncoder().encode(line);
  if (startByte === undefined || endByte === undefined || startByte < 0 || endByte > bytes.length || startByte >= endByte) {
    return line === '' ? [] : [{ text: line, hit: false }];
  }
  const decoder = new TextDecoder();
  const parts = [
    { text: decoder.decode(bytes.subarray(0, startByte)), hit: false },
    { text: decoder.decode(bytes.subarray(startByte, endByte)), hit: true },
    { text: decoder.decode(bytes.subarray(endByte)), hit: false },
  ];
  return parts.filter((part) => part.text !== '');
}
