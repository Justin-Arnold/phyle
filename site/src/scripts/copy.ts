// Click a code block, or its button, to copy exactly what it holds (the button's
// data-copy, never the "$" prompt). Shared by the site and the docs.
const live = (() => {
	let el = document.getElementById('copy-status');
	if (!el) {
		el = document.createElement('div');
		el.id = 'copy-status';
		el.setAttribute('role', 'status');
		el.setAttribute('aria-live', 'polite');
		el.className = 'sr-only';
		document.body.append(el);
	}
	return el;
})();

async function writeClipboard(text: string) {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		return false;
	}
}

/** Without clipboard access, select the text so Ctrl+C finishes the job. */
function selectCode(block: HTMLElement) {
	const pre = block.querySelector('pre');
	const sel = window.getSelection();
	if (!pre || !sel) return;
	const range = document.createRange();
	range.selectNodeContents(pre);
	sel.removeAllRanges();
	sel.addRange(range);
}

const timers = new WeakMap<Element, number>();

async function copyFrom(block: HTMLElement) {
	const btn = block.querySelector<HTMLButtonElement>('.copy-btn');
	const toast = block.querySelector<HTMLElement>('.copy-toast');
	if (!btn) return;
	const idle = btn.dataset.idleLabel ?? btn.getAttribute('aria-label') ?? 'Copy';
	btn.dataset.idleLabel = idle;
	const ok = await writeClipboard(btn.dataset.copy ?? '');
	const command = block.classList.contains('is-shell');
	block.classList.remove('is-copied', 'is-failed');
	void block.offsetWidth; // restart the animation on a second click
	if (ok) {
		block.classList.add('is-copied');
		if (toast) toast.textContent = 'Copied';
		btn.setAttribute('aria-label', 'Copied');
		live.textContent = command ? 'Command copied' : 'Code copied';
	} else {
		selectCode(block);
		block.classList.add('is-failed');
		if (toast) toast.textContent = 'Press Ctrl+C';
		live.textContent = 'Couldn’t copy. The text is selected: press Ctrl+C to copy it.';
	}
	clearTimeout(timers.get(block));
	timers.set(
		block,
		window.setTimeout(() => {
			block.classList.remove('is-copied', 'is-failed');
			btn.setAttribute('aria-label', idle);
			live.textContent = '';
		}, 1900),
	);
}

document.addEventListener('click', (event) => {
	const target = event.target as HTMLElement | null;
	const block = target?.closest<HTMLElement>('.codeblock');
	if (!block) return;
	if (target?.closest('.copy-btn')) {
		copyFrom(block);
		return;
	}
	// A click anywhere on the block copies too, unless someone is selecting text.
	const selection = window.getSelection();
	if (selection && !selection.isCollapsed && block.contains(selection.anchorNode)) return;
	copyFrom(block);
});
