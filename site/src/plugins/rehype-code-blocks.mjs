// Turns every fenced code block in the docs into the site's one code block
// (src/lib/code-block.mjs), the same one <CodeBlock> draws on pages.
//
//   ```nix title="flake.nix"
//   ```
import { visit } from 'unist-util-visit';
import { toString } from 'hast-util-to-string';
import { codeBlock } from '../lib/code-block.mjs';

export function rehypeCodeBlocks() {
	return async (tree) => {
		const jobs = [];
		visit(tree, 'element', (node, index, parent) => {
			if (node.tagName !== 'pre' || !parent || index == null) return;
			const code = node.children.find((c) => c.type === 'element' && c.tagName === 'code');
			if (!code) return;
			const cls = [].concat(code.properties?.className ?? []);
			const lang = (cls.find((c) => String(c).startsWith('language-')) ?? 'language-text').slice(9);
			const meta = String(code.data?.meta ?? code.properties?.metastring ?? '');
			const title = meta.match(/title="([^"]*)"/)?.[1];
			const variant = meta.match(/variant="([^"]*)"/)?.[1];
			jobs.push(
				codeBlock({ code: toString(code), lang, title, variant }).then((el) => {
					parent.children[index] = el;
				}),
			);
		});
		await Promise.all(jobs);
	};
}
