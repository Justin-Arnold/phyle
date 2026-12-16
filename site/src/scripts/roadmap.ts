// Turns the release list into tabs: arrow keys, Home and End, one release at a
// time, and the address kept in step (/roadmap/#v0-4). Without this script the
// releases are plain links and CSS shows the one in the address (see roadmap.astro).
const road = document.querySelector<HTMLElement>('[data-road]');
const list = road?.querySelector<HTMLElement>('[data-tabs]');
if (road && list) {
	const reduce = matchMedia('(prefers-reduced-motion: reduce)');
	const tabs = [...list.querySelectorAll<HTMLAnchorElement>('[data-tab]')];
	const panels = [...road.querySelectorAll<HTMLElement>('[data-panel]')];
	const slugs = tabs.map((t) => t.dataset.tab!);
	const narrow = matchMedia('(width < 56rem)');

	road.classList.add('is-tabs');
	list.setAttribute('role', 'tablist');
	list.setAttribute('aria-label', 'Releases');
	const orient = () => list.setAttribute('aria-orientation', narrow.matches ? 'horizontal' : 'vertical');
	orient();
	narrow.addEventListener('change', orient);
	list.querySelectorAll('li').forEach((li) => li.setAttribute('role', 'presentation'));
	tabs.forEach((t, i) => {
		t.setAttribute('role', 'tab');
		t.setAttribute('aria-controls', slugs[i]);
	});
	panels.forEach((p) => {
		p.setAttribute('role', 'tabpanel');
		p.setAttribute('aria-labelledby', `tab-${p.dataset.panel}`);
		p.tabIndex = 0;
	});

	let current = -1;
	function select(index: number, opts: { focus?: boolean; push?: boolean } = {}) {
		if (index < 0 || index >= slugs.length) return;
		road!.dataset.dir = index > current ? 'fwd' : 'back';
		const first = current === -1;
		current = index;
		tabs.forEach((t, i) => {
			const on = i === index;
			t.setAttribute('aria-selected', String(on));
			t.tabIndex = on ? 0 : -1;
		});
		panels.forEach((p, i) => {
			const on = i === index;
			p.hidden = !on;
			p.classList.remove('enter');
			if (on && !first && !reduce.matches) {
				void p.offsetWidth;
				p.classList.add('enter');
			}
		});
		const tab = tabs[index];
		if (opts.focus) {
			// The keys can land on a tab that's off screen (End from 0.1 on a short
			// window): bring it into view, clear of the fixed header (see .rm-tab's
			// scroll-margin in roadmap.css).
			tab.focus({ preventScroll: true });
			tab.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'auto' });
		}
		if (opts.push) history.replaceState(null, '', `#${slugs[index]}`);
	}

	tabs.forEach((t, i) => {
		t.addEventListener('click', (e) => {
			e.preventDefault();
			select(i, { push: true });
		});
		t.addEventListener('keydown', (e) => {
			let next = -1;
			if (e.key === 'ArrowRight' || e.key === 'ArrowDown') next = (i + 1) % tabs.length;
			else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') next = (i - 1 + tabs.length) % tabs.length;
			else if (e.key === 'Home') next = 0;
			else if (e.key === 'End') next = tabs.length - 1;
			if (next >= 0) {
				e.preventDefault();
				select(next, { focus: true, push: true });
			}
		});
	});

	// "Before" and "Next" sit at the foot of a release, and scroll once. If the
	// newly focused tab is on screen with the top of the window in view, they go
	// there, so the release reads from its start; in a window too short for that,
	// they scroll just far enough to show the tab.
	const listPane = list.parentElement!;
	const cols = listPane.querySelector<HTMLElement>('.rm-cols');
	road.querySelectorAll<HTMLAnchorElement>('[data-go]').forEach((a) => {
		a.addEventListener('click', (e) => {
			e.preventDefault();
			const index = slugs.indexOf(a.dataset.go!);
			if (index < 0) return;
			select(index, { push: true });
			const tab = tabs[index];
			tab.focus({ preventScroll: true });
			const behavior: ScrollBehavior = reduce.matches ? 'auto' : 'smooth';
			const top = road!.getBoundingClientRect().top + scrollY - parseFloat(getComputedStyle(road!).scrollMarginTop);
			// Where the tab's foot sits in the list when the list isn't stuck: right
			// under the column heads (a sticky list is somewhere else right now).
			const listTop = listPane.getBoundingClientRect().top + (cols?.offsetHeight ?? 0);
			const tabFoot = listTop + tab.getBoundingClientRect().bottom - list!.getBoundingClientRect().top + scrollY;
			const air = parseFloat(getComputedStyle(tab).scrollMarginBottom);
			if (tabFoot - top <= innerHeight - air) {
				const r = tab.getBoundingClientRect();
				const header = parseFloat(getComputedStyle(tab).scrollMarginTop);
				const hidden = r.top < header || r.bottom > innerHeight;
				if (scrollY > top || hidden) scrollTo({ top, behavior });
			} else {
				tab.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior });
			}
		});
	});

	const defaultIndex = slugs.indexOf(road.dataset.default!);
	const fromHash = () => {
		const i = slugs.indexOf(location.hash.slice(1));
		return i >= 0 ? i : defaultIndex;
	};
	const linked = slugs.includes(location.hash.slice(1));
	select(fromHash());
	// Reached by a link to one release: show the window, not the page's top.
	if (linked) road.scrollIntoView({ block: 'start' });
	addEventListener('hashchange', () => select(fromHash()));
}
