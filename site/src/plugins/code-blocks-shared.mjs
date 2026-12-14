export const isShell = (lang) => ['sh', 'bash', 'shell', 'console', 'zsh'].includes(lang);

export function blockLabel(lang) {
	if (isShell(lang)) return 'Terminal';
	if (lang === 'nix') return 'Nix';
	if (lang === 'ini' || lang === 'conf') return 'Config';
	return lang.toUpperCase();
}

// The copy icon: two panes, one over the other. Used by every code block on the site.
export const copyIconPaths = [
	'M9 9.75A1.75 1.75 0 0 1 10.75 8h7.5A1.75 1.75 0 0 1 20 9.75v9.5A1.75 1.75 0 0 1 18.25 21h-7.5A1.75 1.75 0 0 1 9 19.25z',
	'M15 8V5.75A1.75 1.75 0 0 0 13.25 4h-7.5A1.75 1.75 0 0 0 4 5.75v9.5A1.75 1.75 0 0 0 5.75 17H9',
];
export const checkIconPaths = ['M5 12.5l4.5 4.5L19 7.5'];
