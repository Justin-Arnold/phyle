// Recolours the pixel-art dusk scene (art/dusk.png, 480×240) into the app's own
// palette, Gneiss: Nord's colours on neutral grey darks. Writes src/assets/dusk.png.
//
//   node scripts/dusk.mjs
//
// Every pixel keeps its place and its lightness; only its colour moves:
// - the sky's greys become neutral, lifted so the sky is the page's #1c1c1c;
// - the green of the pines and slopes turns to Nord frost (teal low down,
//   frost blue in the mid-tones, snow at the peaks);
// - the gold of the moon and stars becomes Nord yellow;
// - a faint, dithered band of Nord purple sits low in the sky behind the peaks.
import sharp from 'sharp';
import { fileURLToPath } from 'node:url';

const src = fileURLToPath(new URL('../art/dusk.png', import.meta.url));
const out = fileURLToPath(new URL('../src/assets/dusk.png', import.meta.url));

const hex = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const PAGE = 0x1c; // the page background, #1c1c1c
const SKY = 0x15; // the scene's own sky
const LIFT = PAGE - SKY;

const yellow = hex('#ebcb8b');

// The direction each Nord colour leans away from grey.
const lean = (c) => {
	const m = (c[0] + c[1] + c[2]) / 3;
	const d = c.map((v) => v - m);
	const n = Math.hypot(...d) || 1;
	return d.map((v) => v / n);
};
const toTeal = lean(hex('#8fbcbb'));
const toBlue = lean(hex('#81a1c1'));
const toSnow = lean(hex('#d8dee9'));
const toPurple = lean(hex('#b48ead'));
const mix = (a, b, t) => a.map((v, i) => v * (1 - t) + b[i] * t);
const clamp = (v) => Math.max(0, Math.min(255, Math.round(v)));

const { data, info } = await sharp(src).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
const { width, height } = info;

const at = (x, y) => {
	const i = (y * width + x) * 4;
	return [data[i], data[i + 1], data[i + 2]];
};
const kind = ([r, g, b]) => {
	const m = (r + g + b) / 3;
	if (r - b > 18 && r >= g) return 'gold';
	if (g - m > 1.5) return 'green';
	return 'sky';
};

// The ridge line, per column: the first row from the top that's land.
const ridge = new Array(width).fill(height);
for (let x = 0; x < width; x++) {
	for (let y = 0; y < height; y++) {
		const c = at(x, y);
		const m = (c[0] + c[1] + c[2]) / 3;
		if (kind(c) === 'green' && m > 30) {
			ridge[x] = y;
			break;
		}
	}
}
// Smoothed, so the glow follows the range rather than every pine.
const smooth = ridge.map((_, x) => {
	let s = 0;
	let n = 0;
	for (let k = -24; k <= 24; k++) {
		const v = ridge[Math.min(width - 1, Math.max(0, x + k))];
		if (v < height) {
			s += v;
			n++;
		}
	}
	return n ? s / n : height;
});
// How far each column is from the nearest one with land, so the glow fades out
// over open sky instead of stopping in a straight line.
const landAt = ridge.map((v, x) => (v < height ? x : -1)).filter((x) => x >= 0);
const landDist = ridge.map((_, x) => Math.min(...landAt.map((l) => Math.abs(l - x))));
const ridgeNear = ridge.map((_, x) => {
	const l = landAt.reduce((best, c) => (Math.abs(c - x) < Math.abs(best - x) ? c : best), landAt[0]);
	return smooth[l];
});

// An ordered dither, so the glow reads as pixel art, not a gradient.
const bayer = [
	[0, 8, 2, 10],
	[12, 4, 14, 6],
	[3, 11, 1, 9],
	[15, 7, 13, 5],
];

const outData = Buffer.alloc(data.length);
for (let y = 0; y < height; y++) {
	for (let x = 0; x < width; x++) {
		const i = (y * width + x) * 4;
		const c = at(x, y);
		const m = (c[0] + c[1] + c[2]) / 3;
		const d = c.map((v) => v - m);
		const mag = Math.hypot(...d);
		const lifted = m + LIFT;
		const k = kind(c);
		let o;
		if (k === 'gold') {
			// moon, stars and the shooting star: Nord yellow, as light as before
			const t = Math.min(1, m / 210);
			o = yellow.map((v) => v * (0.35 + 0.75 * t));
			const peak = Math.max(...o);
			if (peak > 255) o = o.map((v) => (v * 255) / peak);
		} else if (k === 'green') {
			// slopes and pines: teal in the dark, frost blue in the mid-tones, snow on top
			const t = Math.min(1, Math.max(0, (m - 28) / 150));
			const way = t < 0.5 ? mix(toTeal, toBlue, t * 2) : mix(toBlue, toSnow, (t - 0.5) * 2);
			o = way.map((v) => lifted + v * mag * 1.3);
		} else {
			o = [lifted, lifted, lifted];
		}
		// the dusk: purple, low in the sky, on sky pixels only
		const above = ridgeNear[x] - y;
		if (k === 'sky' && above > 0 && above < 48) {
			const fall = 1 - above / 48; // strongest at the ridge
			const edge = Math.min(1, Math.min(x, width - 1 - x) / 30) * Math.max(0, 1 - landDist[x] / 36);
			const strength = fall * fall * edge;
			const threshold = (bayer[y % 4][x % 4] + 0.5) / 16;
			if (strength > threshold) {
				const amt = 6 + 7 * fall;
				o = o.map((v, j) => v + toPurple[j] * amt + 2);
			}
		}
		outData[i] = clamp(o[0]);
		outData[i + 1] = clamp(o[1]);
		outData[i + 2] = clamp(o[2]);
		outData[i + 3] = 255;
	}
}

await sharp(outData, { raw: { width, height, channels: 4 } })
	.png({ compressionLevel: 9, palette: true, colours: 256, dither: 0 })
	.toFile(out);
console.log(`wrote ${out}`);
