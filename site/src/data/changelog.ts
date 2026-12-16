import { releases as history } from '../../../changelog';
import { readDraft } from '../../../changelog/model';
import { href } from '../lib/url';
import { buildRoadmap } from './roadmap';

// A release being prepared on dev may already have a date. Pages supplies
// the published tag. Local builds can preview all dated notes offline.
const stableTag = process.env.PHYLE_STABLE_TAG;
const start = stableTag ? history.findIndex(r => 'v' + r.version === stableTag) : 0;
if (start < 0) throw new Error('Missing release notes for ' + stableTag);
export const releases = history.slice(start);
export const latest = releases[0]!;
export const releaseLink = (version: string) => href('/changelog/#v' + version);

const files = import.meta.glob<unknown>('../../../changelog/*.draft.json', { eager: true, import: 'default' });
const drafts = Object.entries(files).map(([path, data]) =>
	readDraft(path.split('/').pop()!.replace(/\.draft\.json$/, ''), data)
);
export const roadmap = buildRoadmap(releases, [...history.slice(0, start), ...drafts]);
export const active = roadmap.find(r => r.status === 'in-progress');
