// The site's one code block. Every command and snippet goes through here: the
// <CodeBlock> component on pages, and fenced blocks in the docs (through
// src/plugins/rehype-code-blocks.mjs). So they all have the same title bar, the
// same language label, the same copy button and the same highlighting.
import { createHighlighter } from 'shiki';
import { h, s } from 'hastscript';
import { shikiTheme } from './shiki-theme.mjs';

const LANGS = {
	sh: { shiki: 'shellscript', label: 'Shell', shell: true },
	bash: { shiki: 'shellscript', label: 'Shell', shell: true },
	shell: { shiki: 'shellscript', label: 'Shell', shell: true },
	nix: { shiki: 'nix', label: 'Nix' },
	conf: { shiki: 'ini', label: 'Config' },
	ini: { shiki: 'ini', label: 'Config' },
	text: { shiki: 'text', label: 'Text' },
};

/** Characters that look right in prose but break a command when pasted. */
const TYPOGRAPHIC = /[‐-―‘’“” −]/;

let highlighter;
function getHighlighter() {
	highlighter ??= createHighlighter({ themes: [shikiTheme], langs: ['shellscript', 'nix', 'ini'] });
	return highlighter;
}

export const copyIcon = () =>
	s('svg', { className: ['copy-icon'], viewBox: '0 0 24 24', width: 18, height: 18, ariaHidden: 'true' }, [
		s('rect', { x: 9, y: 9, width: 11, height: 11, rx: 2 }),
		s('path', { d: 'M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1' }),
	]);
export const checkIcon = () =>
	s('svg', { className: ['copy-icon', 'copy-check'], viewBox: '0 0 24 24', width: 18, height: 18, ariaHidden: 'true' }, [
		s('path', { d: 'M20 6 9 17l-5-5' }),
	]);

/**
 * @param {{ code: string, lang?: string, title?: string, variant?: string }} options
 * @returns {Promise<import('hast').Element>}
 */
export async function codeBlock({ code, lang = 'sh', title, variant }) {
	const text = code.replace(/^\n+|\s+$/g, '');
	const bad = text.match(TYPOGRAPHIC);
	if (bad) {
		throw new Error(
			`A code block holds "${bad[0]}" (U+${bad[0].codePointAt(0).toString(16).toUpperCase()}), which breaks when pasted:\n${text}`,
		);
	}
	const info = LANGS[lang] ?? { shiki: 'text', label: lang.toUpperCase() };
	const shell = Boolean(info.shell);

	const hl = await getHighlighter();
	const root = hl.codeToHast(text, { lang: info.shiki, theme: shikiTheme.name });
	const pre = /** @type {import('hast').Element} */ (root.children[0]);
	const codeEl = /** @type {import('hast').Element} */ (pre.children[0]);
	pre.properties = { tabIndex: 0, className: ['codeblock-pre'] };
	if (shell) {
		// Each command is its own block line, so a long one wraps under itself
		// (after the prompt) instead of running off a phone's screen.
		codeEl.children = codeEl.children.filter((n) => !(n.type === 'text' && n.value === '\n'));
	}

	const label = title ?? (shell ? 'Terminal' : info.label);
	const what = shell ? 'command' : 'code';
	const classes = ['codeblock', shell ? 'is-shell' : 'is-code', 'not-content'];
	if (variant) classes.push(...variant.split(/\s+/).map((v) => `is-${v}`));

	return h('div', { className: classes, dataLang: lang }, [
		h('div', { className: ['codeblock-bar'] }, [
			h('span', { className: ['codeblock-title'] }, label),
			h('span', { className: ['codeblock-lang'] }, [h('span', { className: ['sr-only'] }, 'Language: '), info.label]),
			h(
				'button',
				{
					type: 'button',
					className: ['copy-btn'],
					dataCopy: text,
					ariaLabel: `Copy ${what}`,
					title: `Copy ${what}`,
				},
				[copyIcon(), checkIcon()],
			),
		]),
		pre,
		h('span', { className: ['copy-toast'], ariaHidden: 'true' }, 'Copied'),
	]);
}
