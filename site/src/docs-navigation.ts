import { defineRouteMiddleware } from '@astrojs/starlight/route-data';
import { docsPaths, docsVersion } from './lib/docs';
import { href } from './lib/url';

export const onRequest = defineRouteMiddleware(({ locals, url }) => {
	const route = locals.starlightRoute;
	const version = docsVersion(route.id);

	// Match Stable's sidebar order against the pages in the selected edition.
	if (!version) return;
	const root = href('/docs/');
	const prefix = root + version + '/';
	const links = [];
	for (const group of route.sidebar) {
		if (group.type !== 'group') continue;
		group.entries = group.entries.filter(entry => {
			if (entry.type !== 'link') return false;
			entry.href = entry.href.replace(root, prefix);
			entry.isCurrent = entry.href === url.pathname;
			return docsPaths.has(entry.href);
		});
		links.push(...group.entries.filter(entry => entry.type === 'link'));
	}
	route.sidebar = route.sidebar.filter(group => group.type === 'group' && group.entries.length);
	const i = links.findIndex(link => link.isCurrent);
	route.pagination = { prev: links[i - 1], next: i >= 0 ? links[i + 1] : undefined };
	route.head.push({ tag: 'meta', attrs: { name: 'robots', content: 'noindex' } });

	// Keep results free of duplicate editions. Name the scope outside Stable.
	route.entry.data.pagefind = false;
	locals.t = new Proxy(locals.t, {
		apply(translate, context, args) {
			return args[0] === 'search.label' ? 'Search Stable' : Reflect.apply(translate, context, args);
		},
	});
});
