// Entrances and small responses. Everything is visible without this script,
// and with reduced motion turned on, the CSS shows the final state at once.
const reduce = matchMedia('(prefers-reduced-motion: reduce)');

// Reveal on scroll
const revealables = document.querySelectorAll<HTMLElement>('[data-reveal]');
if ('IntersectionObserver' in window && !reduce.matches) {
	const io = new IntersectionObserver(
		(entries) => {
			for (const entry of entries) {
				if (entry.isIntersecting) {
					entry.target.classList.add('is-in');
					io.unobserve(entry.target);
				}
			}
		},
		{ rootMargin: '0px 0px 60px 0px' },
	);
	revealables.forEach((el) => {
		const finish = () => el.classList.add('is-done');
		const onAnimation = (event: AnimationEvent) => {
			if (event.target === el && event.animationName === 'enter') finish();
		};
		el.addEventListener('animationend', onAnimation);
		el.addEventListener('animationcancel', onAnimation);
		// Tabbing here before the entrance starts produces no animation events.
		el.addEventListener('focusin', finish, { once: true });
		io.observe(el);
	});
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
