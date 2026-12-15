// Prefixes the site's own links in the docs (/install/, /roadmap/#v1-0) with the
// base path from site.config.mjs, so the docs keep working under any base.
import { visit } from 'unist-util-visit';
import { BASE_PATH } from '../../site.config.mjs';

const base = BASE_PATH.replace(/\/$/, '');

export function rehypeBaseLinks() {
	return (tree) => {
		if (!base) return;
		visit(tree, 'element', (node) => {
			for (const attr of ['href', 'src']) {
				const v = node.properties?.[attr];
				if (typeof v === 'string' && v.startsWith('/') && !v.startsWith('//') && !v.startsWith(`${base}/`)) {
					node.properties[attr] = base + v;
				}
			}
		});
	};
}
