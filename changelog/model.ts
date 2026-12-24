import { BASE_PATH, SITE_URL } from '../site/site.config.mjs';

export const sections = {
  features: 'New features',
  improvements: 'Improvements',
  fixes: 'Fixes',
};

export interface Change {
  title: string;
  description: string;
  docs?: string;
  roadmap?: string;
}

export interface Notes {
  version: string;
  title: string;
  groups: { label: string; items: Change[] }[];
}

export interface Release extends Notes {
  date: string;
}

export function siteUrl(path: string): string {
  return SITE_URL + BASE_PATH.replace(/\/$/, '') + path;
}

export function isVersion(value: unknown): value is string {
  return typeof value === 'string' && /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(value);
}

export function compareVersions(a: string, b: string): number {
  return a.localeCompare(b, 'en', { numeric: true });
}

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function text(value: unknown): value is string {
  return typeof value === 'string' && value.trim().length > 0 && !/[\r\n]/.test(value);
}

// Keep paths relative to the site, even in the JSON bundled in the app.
function change(value: unknown, feature: boolean): value is Change {
  if (!record(value) || !text(value.title) || !text(value.description)) return false;
  if (Object.keys(value).some(k => !['title', 'description', 'docs', 'roadmap'].includes(k))) return false;
  if (value.roadmap !== undefined && (!text(value.roadmap) || !/^[a-z0-9-]+$/.test(value.roadmap))) return false;
  if (value.docs === undefined) return !feature;
  return text(value.docs) && /^\/(?:[a-z0-9-]+\/)*(?:#[a-z0-9-]+)?$/.test(value.docs);
}

export function readDraft(version: string, data: unknown): Notes {
  if (!isVersion(version) || !record(data) || !text(data.title)) {
    throw new Error('Invalid changelog filename or title: ' + version);
  }
  const groups: Notes['groups'] = [];
  for (const [key, label] of Object.entries(sections)) {
    const items = data[key];
    if (items === undefined) continue;
    if (!Array.isArray(items) || !items.every(item => change(item, key === 'features'))) {
      throw new Error('Invalid ' + key + ' in ' + version);
    }
    if (items.length) groups.push({ label, items });
  }
  if (!groups.length || Object.keys(data).some(k => !['title', ...Object.keys(sections)].includes(k))) {
    throw new Error('Missing changes or unknown field in ' + version);
  }
  return { version, title: data.title, groups };
}

export function readRelease(version: string, data: unknown): Release {
  if (!record(data)) throw new Error('Invalid changelog entry: ' + version);
  const { date, ...notes } = data;
  if (!text(date) || !/^\d{4}-\d{2}-\d{2}$/.test(date) ||
      !Number.isFinite(Date.parse(date)) || new Date(date).toISOString().slice(0, 10) !== date) {
    throw new Error('Invalid release date for ' + version);
  }
  return { ...readDraft(version, notes), date };
}

export function releaseDate(date: string): string {
  return new Intl.DateTimeFormat('en-US', { dateStyle: 'long', timeZone: 'UTC' }).format(new Date(date));
}
