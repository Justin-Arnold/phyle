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

// ---- Server Address: cycle through the address kinds it takes ----
const addr = document.querySelector<HTMLElement>('[data-addresses]');
if (addr && !reduce.matches) {
	const list: string[] = JSON.parse(addr.dataset.addresses || '[]');
	let i = 0;
	let visible = false;
	let timer = 0;
	const sleep = (ms: number) => new Promise((r) => (timer = window.setTimeout(r, ms)));
	const io = new IntersectionObserver(([e]) => {
		const was = visible;
		visible = e.isIntersecting;
		if (visible && !was) run();
	});
	io.observe(addr);
	let running = false;
	async function run() {
		if (running) return;
		running = true;
		while (visible && !reduce.matches) {
			await sleep(1600);
			const text = addr!.textContent || '';
			for (let n = text.length; n >= 0; n--) {
				addr!.textContent = text.slice(0, n);
				await sleep(28);
			}
			i = (i + 1) % list.length;
			const next = list[i];
			for (let n = 1; n <= next.length; n++) {
				addr!.textContent = next.slice(0, n);
				await sleep(70);
			}
		}
		clearTimeout(timer);
		running = false;
	}
}

// ---- Use-case cards: replay the move on hover ----
document.querySelectorAll<HTMLElement>('.who-card').forEach((card) => {
	card.addEventListener('pointerenter', () => {
		if (reduce.matches) return;
		card.classList.remove('replay');
		void card.offsetWidth;
		card.classList.add('replay');
	});
});
