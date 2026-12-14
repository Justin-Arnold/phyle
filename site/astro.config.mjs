// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';
import { rehypeCodeBlocks } from './src/plugins/rehype-code-blocks.mjs';
import { shikiTheme } from './src/plugins/shiki-theme.mjs';

export default defineConfig({
	site: 'https://phyle.lab118.xyz',
	base: '/',
	trailingSlash: 'always',
	output: 'static',
	redirects: {
		'/docs': '/docs/getting-started/',
	},
	markdown: {
		shikiConfig: { theme: shikiTheme, wrap: false },
		rehypePlugins: [rehypeCodeBlocks],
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
			// Code blocks go through the same plugin and component as the rest of the site,
			// so every command block looks and copies the same way.
			expressiveCode: false,
			disable404Route: true,
			pagefind: true,
			lastUpdated: false,
			social: [
				{ icon: 'github', label: 'Phyle on GitHub', href: 'https://github.com/Justin-Arnold/phyle' },
			],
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
						{ label: 'Getting started', slug: 'docs/getting-started' },
						{ label: 'Install, in full', slug: 'docs/install' },
					],
				},
				{
					label: 'Using Phyle',
					items: [
						{ label: 'Panes and navigation', slug: 'docs/panes-and-navigation' },
						{ label: 'Remotes', slug: 'docs/remotes' },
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
