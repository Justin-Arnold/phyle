const reduce = matchMedia('(prefers-reduced-motion: reduce)');

// ---- Tour: the pinned screenshot follows the step you're reading ----
const tour = document.querySelector<HTMLElement>('[data-tour]');
if (tour && 'IntersectionObserver' in window) {
	tour.classList.add('is-enhanced');
	const steps = [...tour.querySelectorAll<HTMLElement>('[data-step]')];
	const stage = [...tour.querySelectorAll<HTMLElement>('[data-stage]')];
	const ticks = [...tour.querySelectorAll<HTMLElement>('[data-tick]')];
	let current = 0;
	const setActive = (i: number) => {
		if (i === current) return;
		const dir = i > current ? 'down' : 'up';
		tour.dataset.dir = dir;
		current = i;
		stage.forEach((el, j) => el.toggleAttribute('data-active', j === i));
		ticks.forEach((el, j) => el.toggleAttribute('data-active', j === i));
		steps.forEach((el, j) => el.toggleAttribute('data-current', j === i));
	};
	steps[0]?.toggleAttribute('data-current', true);
	const io = new IntersectionObserver(
		(entries) => {
			for (const e of entries) {
				if (e.isIntersecting) setActive(Number((e.target as HTMLElement).dataset.step));
			}
		},
		{ rootMargin: '-45% 0px -45% 0px' },
	);
	steps.forEach((s) => io.observe(s));
}

// ---- Places: the moving list has a button to pause it (it also pauses on hover
// and focus). With reduced motion it never moves, so the button stays hidden.
const marquee = document.querySelector<HTMLElement>('[data-marquee]');
const toggle = marquee?.querySelector<HTMLButtonElement>('[data-marquee-toggle]');
if (marquee && toggle) {
	const sync = () => {
		toggle.hidden = reduce.matches;
	};
	sync();
	reduce.addEventListener('change', sync);
	toggle.addEventListener('click', () => {
		const paused = marquee.classList.toggle('is-paused');
		// Play means play, even while the pointer or focus is still on the list
		marquee.classList.toggle('is-playing', !paused);
		toggle.setAttribute('aria-pressed', String(paused));
	});
	// Once pointer and focus have both left, hover and focus pause it again.
	const settle = () => {
		if (!marquee.matches(':hover') && !marquee.matches(':focus-within')) marquee.classList.remove('is-playing');
	};
	marquee.addEventListener('pointerleave', () => requestAnimationFrame(settle));
	marquee.addEventListener('focusout', () => requestAnimationFrame(settle));
}

// ---- Server Address: types each kind of address once, then rests on the first.
const addr = document.querySelector<HTMLElement>('[data-addresses]');
if (addr && !reduce.matches && 'IntersectionObserver' in window) {
	const list: string[] = JSON.parse(addr.dataset.addresses || '[]');
	const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));
	const erase = async () => {
		const text = addr.textContent || '';
		for (let n = text.length; n >= 0; n--) {
			addr.textContent = text.slice(0, n);
			await sleep(28);
		}
	};
	const type = async (next: string) => {
		for (let n = 1; n <= next.length; n++) {
			addr.textContent = next.slice(0, n);
			await sleep(70);
		}
	};
	const io = new IntersectionObserver(async ([e]) => {
		if (!e.isIntersecting) return;
		io.disconnect();
		// one pass through the list, back to where it started, then still
		for (const next of [...list.slice(1), list[0]]) {
			if (reduce.matches) break;
			await sleep(1400);
			await erase();
			await type(next);
		}
		addr.textContent = list[0];
		addr.closest('.address')?.classList.add('is-done');
	});
	io.observe(addr);
}

// ---- Who it's for: point at a card to send its file across again
document.querySelectorAll<HTMLElement>('.work-card').forEach((card) => {
	card.addEventListener('pointerenter', () => {
		if (reduce.matches) return;
		card.classList.remove('replay', 'is-in');
		void card.offsetWidth;
		card.classList.add('is-in', 'replay');
	});
});

// ---- Kinds of work: on a phone, three show and a button opens the other three.
// Without this script, all six show.
const work = document.querySelector<HTMLElement>('[data-work]');
const workMore = document.querySelector<HTMLButtonElement>('[data-work-more]');
if (work && workMore) {
	workMore.addEventListener('click', () => {
		work.classList.add('is-open');
		workMore.setAttribute('aria-expanded', 'true');
		// the button goes away, so focus moves to the first card it opened
		const first = work.querySelector<HTMLElement>('.work-card-more');
		if (first) {
			first.tabIndex = -1;
			first.focus({ preventScroll: false });
		}
	});
}
