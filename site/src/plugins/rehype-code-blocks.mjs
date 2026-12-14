// Wraps every highlighted <pre> from Markdown in the site's code-block frame:
// a label, one copy button with the same icon everywhere, and a shell prompt for commands.
// The .astro <CodeBlock> component renders the exact same markup.
import { visit } from 'unist-util-visit';
import { toString } from 'hast-util-to-string';
import { h, s } from 'hastscript';
import { blockLabel, isShell, copyIconPaths } from './code-blocks-shared.mjs';

export function rehypeCodeBlocks() {
	return (tree) => {
		visit(tree, 'element', (node, index, parent) => {
			if (node.tagName !== 'pre' || !parent || index == null) return;
			if (parent.properties?.className?.includes?.('codeblock')) return;
			const lang = String(node.properties?.dataLanguage ?? 'text');
			const code = toString(node).replace(/\n+$/, '');
			const wrapper = frame(node, lang, code);
			parent.children[index] = wrapper;
		});
	};
}

export function frame(pre, lang, code) {
	const shell = isShell(lang);
	pre.properties = pre.properties || {};
	pre.properties.tabIndex = 0;
	delete pre.properties.style;
	return h(
		'div',
		{ className: ['codeblock', shell ? 'is-shell' : 'is-code', 'not-content'], dataLang: lang },
		[
			h('div', { className: ['codeblock-bar'] }, [
				h('span', { className: ['codeblock-label'] }, blockLabel(lang)),
				h(
					'button',
					{
						type: 'button',
						className: ['copy-btn'],
						dataCopy: code,
						ariaLabel: shell ? 'Copy command' : 'Copy code',
						title: shell ? 'Copy command' : 'Copy code',
					},
					[
						s(
							'svg',
							{ viewBox: '0 0 24 24', width: 18, height: 18, ariaHidden: 'true', class: 'copy-icon' },
							copyIconPaths.map((d) => s('path', { d })),
						),
						h('span', { className: ['copy-text'] }, 'Copy'),
					],
				),
			]),
			pre,
		],
	);
}
