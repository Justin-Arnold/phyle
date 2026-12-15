// The site's own links, with the base path from site.config.mjs in front.
const base = import.meta.env.BASE_URL.replace(/\/$/, '');

/** href('/install/') -> '/install/' at the root, '/phyle/install/' under /phyle/ */
export function href(path: string): string {
	if (!path.startsWith('/')) return path;
	return `${base}${path}`;
}
