export const SOURCE_URL = 'https://github.com/Justin-Arnold/phyle';

export const nav = [
	{ href: '/install/', label: 'Install', key: 'install' },
	{ href: '/roadmap/', label: 'Roadmap', key: 'roadmap' },
	{ href: '/docs/getting-started/', label: 'Docs', key: 'docs' },
] as const;

export type NavKey = (typeof nav)[number]['key'] | 'home';
