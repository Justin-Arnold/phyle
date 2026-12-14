// Click a code block (or its button) to copy its command. Shared by the site and the docs.
const live = (() => {
	let el = document.getElementById('copy-status');
	if (!el) {
		el = document.createElement('div');
		el.id = 'copy-status';
		el.setAttribute('role', 'status');
		el.setAttribute('aria-live', 'polite');
		el.className = 'sr-only';
		el.style.cssText =
			'position:absolute;width:1px;height:1px;padding:0;margin:-1px;overflow:hidden;clip:rect(0,0,0,0);white-space:nowrap;border:0';
		document.body.append(el);
	}
	return el;
})();

const CHECK =
	'<svg class="copy-icon copy-check" viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>';

document.querySelectorAll<HTMLButtonElement>('.copy-btn').forEach((btn) => {
	if (!btn.querySelector('.copy-check')) btn.insertAdjacentHTML('afterbegin', CHECK);
});

async function writeClipboard(text: string) {
	try {
		await navigator.clipboard.writeText(text);
		return true;
	} catch {
		const ta = document.createElement('textarea');
		ta.value = text;
		ta.setAttribute('readonly', '');
		ta.style.cssText = 'position:fixed;opacity:0;top:0;left:0';
		document.body.append(ta);
		ta.select();
		let ok = false;
		try {
			ok = document.execCommand('copy');
		} catch {
			ok = false;
		}
		ta.remove();
		return ok;
	}
}

const timers = new WeakMap<Element, number>();

async function copyFrom(block: HTMLElement) {
	const btn = block.querySelector<HTMLButtonElement>('.copy-btn');
	if (!btn) return;
	const text = btn.dataset.copy ?? '';
	const ok = await writeClipboard(text);
	const label = btn.querySelector('.copy-text');
	const isCommand = block.classList.contains('is-shell');
	if (ok) {
		block.classList.add('is-copied');
		if (label) label.textContent = 'Copied';
		live.textContent = isCommand ? 'Command copied' : 'Code copied';
	} else {
		if (label) label.textContent = 'Select to copy';
		live.textContent = 'Copying failed. Select the text to copy it.';
	}
	clearTimeout(timers.get(block));
	timers.set(
		block,
		window.setTimeout(() => {
			block.classList.remove('is-copied');
			if (label) label.textContent = 'Copy';
		}, 1800),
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
