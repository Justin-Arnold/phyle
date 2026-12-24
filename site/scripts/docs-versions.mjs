import { execFileSync } from 'node:child_process';
import { mkdirSync, readdirSync, readFileSync, unlinkSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const docs = 'site/src/content/docs/docs';
const output = new URL('../src/content/docs/docs/versions/', import.meta.url);
const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' });
const newest = (a, b) => b.localeCompare(a, 'en', { numeric: true });

// Only materialise tagged, published docs. Never substitute today's content
// for a missing release. 0.1.0 predates the website.
export function prepareDocs() {
	const tags = new Set(git('tag', '--list', 'v*').trim().split('\n'));
	const versions = readdirSync(new URL('../../changelog/', import.meta.url))
		.filter(file => /^\d+\.\d+\.\d+\.json$/.test(file))
		.map(file => file.slice(0, -5))
		.sort(newest);
	const stable = process.env.PHYLE_STABLE_TAG?.slice(1) ?? versions.find(v => tags.has('v' + v));
	if (!stable || !tags.has('v' + stable) || !versions.includes(stable)) {
		throw new Error('Missing Stable docs. Fetch release tags with git fetch --tags.');
	}

	// A local preview can switch stable tags. Remove only stale generated
	// pages, and leave unchanged files alone for Astro's content cache.
	mkdirSync(output, { recursive: true });
	const stale = new Set(readdirSync(output, { recursive: true })
		.filter(name => /^\d+\.\d+\.\d+\/[a-z0-9-]+\.mdx$/.test(name)));
	for (const version of versions) {
		if (newest(version, stable) < 0) continue;
		const tag = 'v' + version;
		if (!tags.has(tag)) {
			if (process.env.PHYLE_STABLE_TAG) throw new Error(`Missing ${tag}. Fetch release tags to build the docs.`);
			continue;
		}
		const files = git('ls-tree', '--name-only', tag, docs + '/').trim().split('\n')
			.filter(file => file.endsWith('.mdx'));
		if (!files.length) {
			if (version === stable) throw new Error(`No docs in ${tag}.`);
			continue;
		}
		const prefix = version === stable ? 'docs' : 'docs/' + version;
		const dir = new URL(version + '/', output);
		mkdirSync(dir, { recursive: true });
		const read = path => git('show', tag + ':' + path);
		const write = (name, source) => {
			const path = new URL(name, dir);
			if (stale.delete(version + '/' + name) && readFileSync(path, 'utf8') === source) return;
			writeFileSync(path, source);
		};

		// Keep the current site chrome, but use this release's text, shortcuts
		// and install examples. Old pages must not read today's version number.
		write('shortcuts.ts', read('site/src/data/shortcuts.ts'));
		// Each release keeps the license it shipped under.
		write('license.json', JSON.stringify({ license: JSON.parse(read('package.json')).license }) + '\n');
		// Stable shares the site's up-to-date install commands.
		write('install.ts', version === stable
			? "export * from '../../../../../data/install';\n"
			: read('site/src/data/install.ts'));
		write('changelog.ts', `export const latest = { version: '${version}' };\n`);
		for (const file of files) {
			const name = file.slice(docs.length + 1);
			const slug = name === 'index.mdx' ? '' : '/' + name.slice(0, -4);
			let source = read(file);
			// The footer already links to this edition's license.
			const earlyDocs = version === '0.1.1' || version === '0.1.2';
			if (earlyDocs) {
				source = source
					.replace('Phyle is MIT licensed, and its source is at', "Phyle's source is at")
					.replace(', under the MIT licence.', '.');
			}
			// These shortcut guides predate the shared caution.
			if (version === stable && earlyDocs && name === 'keyboard-shortcuts.mdx') {
				source = source.replace('## Window', "import ShortcutNotice from '../../../components/ShortcutNotice.astro';\n\n<ShortcutNotice />\n\n## Window");
			}
			// The fallback moved after these guides shipped. Keep the archive as published.
			if (version === stable && earlyDocs && name === 'remotes.mdx') {
				source = source.replace('planned for 0.8.', 'on the [roadmap](/roadmap/#v0-9).');
			}
			const page = source
				.replaceAll('/docs/', `/${prefix}/`)
				.replace(/^---\n/, `---\nslug: ${prefix}${slug}\n`)
				.replaceAll("from '../../../data/", "from './")
				.replaceAll("from '../../../", "from '../../../../../")
				.replace('import ShortcutTable ', "import { shortcutGroups } from './shortcuts';\nimport ShortcutTable ")
				.replaceAll('<ShortcutTable ', '<ShortcutTable groups={shortcutGroups} ');
			write(name, page);
		}
	}
	for (const name of stale) {
		const path = new URL(name, output);
		if (readFileSync(path, 'utf8').startsWith('---\nslug: docs')) unlinkSync(path);
	}
	return 'v' + stable;
}
