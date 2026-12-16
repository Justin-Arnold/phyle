import { getCollection } from 'astro:content';
import { releases } from '../data/changelog';
import { href } from './url';

export const docsPaths = new Set((await getCollection('docs')).map(page => href('/' + page.id + '/')));
export const versions = releases.map(r => r.version).filter(v => docsPaths.has(href(`/docs/${v}/`)));

const edition = /^docs\/(preview|\d+\.\d+\.\d+)(?:\/|$)/;
export function docsVersion(id: string) {
	return edition.exec(id)?.[1];
}

// Stay on the same article when possible. A page added in a later
// version has no counterpart, so link to that version's overview.
export function docsLink(id: string, version?: string) {
	const root = version ? 'docs/' + version : 'docs';
	const topic = id.replace(edition, 'docs/').slice('docs/'.length);
	const target = topic ? root + '/' + topic : root;
	const link = href('/' + target + '/');
	return docsPaths.has(link) ? link : href('/' + root + '/');
}
