// Turns the release list into a release switcher. Without this script every release
// is listed on the page and the rail is a set of in-page links.
const road = document.querySelector<HTMLElement>('[data-road]');
const rail = road?.querySelector<HTMLElement>('[data-rail] ol');
if (road && rail) {
	const reduce = matchMedia('(prefers-reduced-motion: reduce)');
	const tabs = [...rail.querySelectorAll<HTMLAnchorElement>('[data-tab]')];
	const panels = [...road.querySelectorAll<HTMLElement>('[data-panel]')];
	const slugs = tabs.map((t) => t.dataset.tab!);

	road.classList.add('is-tabs');
	rail.setAttribute('role', 'tablist');
	rail.setAttribute('aria-label', 'Releases');
	rail.querySelectorAll('li').forEach((li) => li.setAttribute('role', 'presentation'));
	tabs.forEach((t) => {
		t.setAttribute('role', 'tab');
		t.removeAttribute('aria-current');
	});
	panels.forEach((p) => {
		p.setAttribute('role', 'tabpanel');
		p.setAttribute('aria-labelledby', `tab-${p.dataset.panel}`);
		p.tabIndex = 0;
		p.classList.add('is-in');
	});

	let current = -1;
	function select(index: number, opts: { focus?: boolean; push?: boolean } = {}) {
		if (index < 0 || index >= slugs.length) return;
		const dir = index > current ? 'fwd' : 'back';
		road!.dataset.dir = dir;
		current = index;
		tabs.forEach((t, i) => {
			const on = i === index;
			t.setAttribute('aria-selected', String(on));
			t.tabIndex = on ? 0 : -1;
			t.parentElement?.classList.toggle('is-selected', on);
		});
		panels.forEach((p, i) => {
			const on = i === index;
			p.hidden = !on;
			if (on && !reduce.matches) {
				p.classList.remove('enter');
				void p.offsetWidth;
				p.classList.add('enter');
			}
		});
		rail!.style.setProperty('--sel', String(index));
		const tab = tabs[index];
		tab.scrollIntoView({ block: 'nearest', inline: 'center', behavior: reduce.matches ? 'auto' : 'smooth' });
		if (opts.focus) tab.focus({ preventScroll: true });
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

	road.querySelectorAll<HTMLAnchorElement>('[data-go]').forEach((a) => {
		a.addEventListener('click', (e) => {
			e.preventDefault();
			const i = slugs.indexOf(a.dataset.go!);
			select(i, { push: true, focus: true });
			const railTop = road!.getBoundingClientRect().top + scrollY - 72;
			if (scrollY > railTop) scrollTo({ top: railTop, behavior: reduce.matches ? 'auto' : 'smooth' });
		});
	});

	const fromHash = () => {
		const i = slugs.indexOf(location.hash.slice(1));
		return i >= 0 ? i : 0;
	};
	select(fromHash());
	addEventListener('hashchange', () => select(fromHash()));
}
