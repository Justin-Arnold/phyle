// Entrances and small responses. Everything is visible without this script,
// and with reduced motion turned on, the CSS shows the final state at once.
const root = document.documentElement;
const reduce = matchMedia('(prefers-reduced-motion: reduce)');

// Reveal on scroll
const revealables = document.querySelectorAll<HTMLElement>('[data-reveal]');
if ('IntersectionObserver' in window && !reduce.matches) {
	root.classList.add('reveal-ready');
	const io = new IntersectionObserver(
		(entries) => {
			for (const entry of entries) {
				if (entry.isIntersecting) {
					entry.target.classList.add('is-in');
					io.unobserve(entry.target);
				}
			}
		},
		{ rootMargin: '0px 0px -8% 0px', threshold: 0.12 },
	);
	revealables.forEach((el) => io.observe(el));
	// Anything already on screen at load enters straight away.
	requestAnimationFrame(() => {
		revealables.forEach((el) => {
			const r = el.getBoundingClientRect();
			if (r.top < innerHeight && r.bottom > 0) el.classList.add('is-in');
		});
	});
} else {
	revealables.forEach((el) => el.classList.add('is-in'));
}

// Header: a hairline and shadow once the page scrolls
const header = document.querySelector<HTMLElement>('[data-header]');
if (header) {
	const onScroll = () => header.classList.toggle('is-scrolled', scrollY > 8);
	onScroll();
	addEventListener('scroll', onScroll, { passive: true });
}

// Spotlight that follows the pointer on cards (fine pointers only)
if (matchMedia('(pointer: fine)').matches && !reduce.matches) {
	document.querySelectorAll<HTMLElement>('[data-spot]').forEach((el) => {
		el.addEventListener('pointermove', (e) => {
			const r = el.getBoundingClientRect();
			el.style.setProperty('--mx', `${e.clientX - r.left}px`);
			el.style.setProperty('--my', `${e.clientY - r.top}px`);
		});
	});
}
