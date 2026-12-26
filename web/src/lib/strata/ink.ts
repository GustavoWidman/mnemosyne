/**
 * Colour says how large a block is and how old: moss for fine and new, umber for coarse and old.
 * A seam too thin for words is saturated, and pales into a ground for text as it widens.
 */
export type Tone = 'plain' | 'dim' | 'core' | 'hit';
export type Ink = {
	ground: string;
	text: string;
	soft: string;
	accent: string;
	/** The colour of a block: its level among `levels`, its age and how far it has paled, 0 to 1. */
	block: (level: number, age: number, pale: number, tone?: Tone) => string;
};

/** Ages and pallors are told apart in this many steps, so few colours are ever made. */
const STEPS = 12;
export const mix = (a: number, b: number, t: number) => a + (b - a) * t;

const GROUNDS = {
	light: {
		ground: 'oklch(0.985 0.003 120)',
		text: 'oklch(0.24 0.018 100)',
		soft: 'oklch(0.46 0.022 100)',
		accent: 'oklch(0.5 0.19 258)'
	},
	dark: {
		ground: 'oklch(0.165 0.006 120)',
		text: 'oklch(0.93 0.012 110)',
		soft: 'oklch(0.7 0.018 110)',
		accent: 'oklch(0.72 0.15 252)'
	}
};

export function ink(dark: boolean, levels: number): Ink {
	const made = new Map<string, string>();
	const block: Ink['block'] = (level, age, pale, tone = 'plain') => {
		const [old, bed] = [Math.round(age * STEPS), Math.round(pale * STEPS)];
		const key = `${level} ${old} ${bed} ${tone}`;
		let colour = made.get(key);
		if (!colour) {
			const coarse = level / Math.max(1, levels - 1);
			colour = (dark ? night : day)(coarse, old / STEPS, bed / STEPS, tone);
			made.set(key, colour);
		}
		return colour;
	};
	return { ...GROUNDS[dark ? 'dark' : 'light'], block };
}

const oklch = (l: number, c: number, h: number) =>
	`oklch(${l.toFixed(3)} ${c.toFixed(3)} ${h.toFixed(1)})`;
const hue = (coarse: number, old: number) => mix(142, 70, Math.min(1, coarse * 0.78 + old * 0.3));

function day(coarse: number, old: number, pale: number, tone: Tone) {
	if (tone === 'hit') return oklch(mix(0.58, 0.89, pale), mix(0.16, 0.045, pale), 258);
	let l = mix(mix(0.68, 0.53, coarse) + old * 0.06, mix(0.94, 0.89, coarse), pale);
	let c = mix(mix(0.125, 0.075, coarse) * (1 - old * 0.35), mix(0.038, 0.033, coarse), pale);
	if (tone === 'dim') [l, c] = [mix(l, 0.955, 0.66), c * 0.42];
	if (tone === 'core') [l, c] = [l - mix(0.13, 0.055, pale), c * 1.25];
	return oklch(l, c, hue(coarse, old));
}

function night(coarse: number, old: number, pale: number, tone: Tone) {
	if (tone === 'hit') return oklch(mix(0.66, 0.36, pale), mix(0.13, 0.06, pale), 252);
	let l = mix(mix(0.62, 0.44, coarse) - old * 0.08, mix(0.285, 0.255, coarse), pale);
	let c = mix(mix(0.115, 0.07, coarse) * (1 - old * 0.35), 0.026, pale);
	if (tone === 'dim') [l, c] = [mix(l, 0.2, 0.62), c * 0.45];
	if (tone === 'core') [l, c] = [l + mix(0.12, 0.065, pale), c * 1.2];
	return oklch(l, c, hue(coarse, old));
}
