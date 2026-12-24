// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { SITE_URL, BASE_PATH } from './site.config.mjs';
import { rehypeCodeBlocks } from './src/plugins/rehype-code-blocks.mjs';
import { rehypeBaseLinks } from './src/plugins/rehype-base-links.mjs';
import { prepareDocs } from './scripts/docs-versions.mjs';

process.env.PHYLE_STABLE_TAG = prepareDocs();

export default defineConfig({
	site: SITE_URL,
	base: BASE_PATH,
	trailingSlash: 'always',
	output: 'static',
	markdown: {
		// Code blocks are highlighted by the site's own code block (src/lib/code-block.mjs),
		// so a fenced block in the docs and a <CodeBlock> on a page are the same thing.
		syntaxHighlight: false,
		rehypePlugins: [rehypeCodeBlocks, rehypeBaseLinks],
	},
	image: {
		responsiveStyles: false,
	},
	integrations: [
		starlight({
			title: 'Phyle',
			description:
				'A keyboard-friendly dual-pane file manager for Linux, with saved connections to NAS shares, SFTP hosts and cloud storage.',
			logo: { src: './assets/icon.svg', alt: '' },
			favicon: '/favicon.svg',
			expressiveCode: false,
			disable404Route: true,
			pagefind: true,
			lastUpdated: false,
			routeMiddleware: './src/docs-navigation.ts',
			social: [{ icon: 'github', label: 'Phyle on GitHub', href: 'https://github.com/Justin-Arnold/phyle' }],
			customCss: ['./src/styles/starlight.css'],
			components: {
				Header: './src/components/starlight/Header.astro',
				ThemeProvider: './src/components/starlight/ThemeProvider.astro',
				ThemeSelect: './src/components/starlight/ThemeSelect.astro',
				MobileMenuFooter: './src/components/starlight/MobileMenuFooter.astro',
				Footer: './src/components/starlight/Footer.astro',
				Head: './src/components/starlight/Head.astro',
			},
			sidebar: [
				{
					label: 'Start here',
					items: [
						{ label: 'Overview', slug: 'docs' },
						{ label: 'Getting started', slug: 'docs/getting-started' },
						{ label: 'Install, in full', slug: 'docs/install' },
					],
				},
				{
					label: 'Using Phyle',
					items: [
						{ label: 'Panes and navigation', slug: 'docs/panes-and-navigation' },
						{ label: 'Remotes', slug: 'docs/remotes' },
						{ label: 'Transfers, compare and tools', slug: 'docs/transfers-and-tools' },
						{ label: 'Keyboard shortcuts', slug: 'docs/keyboard-shortcuts' },
					],
				},
				{
					label: 'Contributing',
					items: [{ label: 'Building from source', slug: 'docs/building-from-source' }],
				},
			],
		}),
	],
});
