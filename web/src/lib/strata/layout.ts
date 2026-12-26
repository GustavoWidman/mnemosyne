/**
 * Where each level of the tree lies across the picture at a given zoom. Index 0 is the finest
 * level and the coarsest comes first on screen. All of it is a continuous function of the zoom,
 * so a gesture that turns back retraces its way exactly.
 */
import { mix } from './ink.ts';

export type Bands = { start: Float64Array; size: Float64Array };
export const bands = (levels: number): Bands => ({
	start: new Float64Array(levels),
	size: new Float64Array(levels)
});

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
/** 0 at `lo`, 1 at `hi`, and smooth between. */
export const smooth = (v: number, lo: number, hi: number) => {
	const t = clamp((v - lo) / (hi - lo), 0, 1);
	return t * t * (3 - 2 * t);
};

/** Average width of a glyph of the text face in em, as it is and condensed. */
const EM = 0.445;
const EM_NARROW = 0.375;

/** Height of a level folded to one line. */
const LINE = 27;
/** A block narrower than this across time holds no words. */
export const WORDS = 98;

export type Type = { size: number; line: number; stretch: number };

/** The type a block's sentence is set in on a wide picture, by how wide the block is. */
export function type(level: number, width: number, roomy: boolean): Type {
	if (width < 180) return { size: 12, line: 16, stretch: 80 };
	if (width < 290) return { size: roomy ? 14 : 13, line: 18, stretch: 92 };
	if (level === 0) return { size: 16, line: 23, stretch: 100 };
	return { size: roomy ? 15 : 14, line: roomy ? 21 : 19, stretch: 100 };
}

/** The height a sentence of `chars` takes in a block: a column while narrow, one row when wide. */
function need(level: number, chars: number, width: number, view: number, roomy: boolean) {
	const wide = smooth(width, 130, 330);
	const size = mix(12, level === 0 ? 16 : roomy ? 15 : 14, wide);
	const line = size * mix(1.34, 1.4, wide);
	const inner = Math.min(width, view) - 20;
	const run = chars * size * mix(EM_NARROW, EM, wide);
	const facts = level ? 0 : 17 * smooth(width, 160, 200) * (1 - smooth(width, 380, 420));
	const column = ((run / inner) * 1.1 + 0.8) * line + 32 + facts;
	const row = Math.max(1, (run / Math.max(60, inner - 104)) * 1.06 + 0.45) * line + 14;
	return mix(column, row, smooth(width, 520, 760));
}

export type Wide = {
	/** Pixels one memory takes along time. */
	scale: number;
	/** Pixels of time in view, and pixels across it. */
	view: number;
	cross: number;
	/** The longest line of each level, in characters. */
	chars: number[];
	/** By level, how much of the picture has a full block of that size, 0 to 1. */
	present: Float64Array;
};

/**
 * The picture with time from left to right. A level's height follows how wide its blocks are:
 * coarse ones fold to a line above, the ones whose blocks fit a sentence are read, and finer ones
 * wait below as seams.
 */
export function wide({ scale, view, cross, chars, present }: Wide, out: Bands) {
	const n = chars.length;
	const roomy = cross > 900;
	const seam = clamp(cross / 58, 8, 20);
	const give = new Float64Array(n);
	const weight = new Float64Array(n);
	let [total, giving, weights] = [0, 0, 0];
	for (let level = 0; level < n; level++) {
		const width = scale * 2 ** level;
		const here = present[level]!;
		const grown = smooth(Math.log2(width), Math.log2(78), Math.log2(118));
		const tall = Math.max(LINE, need(level, chars[level]!, Math.max(width, 96), view, roomy));
		const size = mix(seam, tall, grown) * here;
		out.size[level] = size;
		total += size;
		give[level] = Math.max(0, (size - LINE) * smooth(width / view, 0.8, 1.7));
		giving += give[level]!;
		weight[level] = (grown * Math.min(1, 150 / width) ** 0.8 + 0.07) * here;
		weights += weight[level]!;
	}
	let over = total - cross;
	if (over > 0 && giving > 0) {
		// far ancestors fold to one line before anything being read is squeezed
		const share = Math.min(1, over / giving);
		for (let level = 0; level < n; level++) out.size[level]! -= give[level]! * share;
		over -= giving * share;
	}
	if (over > 0) {
		let soft = 0;
		for (const size of out.size) soft += Math.max(0, size - LINE);
		const share = soft ? Math.min(1, over / soft) : 0;
		for (let level = 0; level < n; level++) {
			out.size[level]! -= Math.max(0, out.size[level]! - LINE) * share;
		}
	} else {
		for (let level = 0; level < n; level++) out.size[level]! -= (over * weight[level]!) / weights;
	}
	stack(out);
}

/** Width of a level folded beside the one being read, by how many levels lie between. */
const spine = (distance: number) => (distance < 1.5 ? 13 : distance < 2.5 ? 9 : 6);
/** Width of every level coarser than `level`, folded. */
export function spines(level: number, levels: number) {
	let sum = 0;
	for (let i = level + 1; i < levels; i++) sum += spine(i - level);
	return sum;
}
/** Width of the level being read, at its narrowest. */
export const column = (cross: number, levels: number) =>
	cross - (spine(1) + spine(2)) * 2 - spine(3) * Math.max(0, levels - 5);

/**
 * The upright picture, with time from top to bottom: the level `reading` is a column wide enough
 * for words and the others are seams beside it. Between two levels the finer column slides over
 * the coarser one.
 */
export function upright(reading: number, cross: number, out: Bands) {
	const n = out.size.length;
	const from = Math.min(n - 1, Math.floor(reading));
	const to = Math.min(n - 1, from + 1);
	const past = reading - from;
	let room = cross;
	for (let level = 0; level < n; level++) {
		if (level === from || level === to) continue;
		out.size[level] = mix(spine(Math.abs(level - from)), spine(Math.abs(level - to)), past);
		room -= out.size[level]!;
	}
	if (to === from) out.size[from] = room;
	else {
		out.size[to] = mix(spine(1), room - spine(1), past);
		out.size[from] = room - out.size[to]!;
	}
	stack(out);
}

function stack({ start, size }: Bands) {
	let at = 0;
	for (let level = size.length - 1; level >= 0; level--) {
		start[level] = at;
		at += size[level]!;
	}
}

/** Text in the upright picture, one size at every level. */
export const COLUMN_TYPE: Type = { size: 15, line: 21, stretch: 100 };

/**
 * The zoom at which each level's longest sentence just fits its blocks in the upright picture,
 * finest first. The last one shows the whole log.
 */
export function rests(chars: number[], width: number, whole: number) {
	const zooms = chars.map((chars, level) => {
		const { size, line } = COLUMN_TYPE;
		const lines = Math.ceil(((chars * size * EM) / width) * 1.08 + 0.4);
		return Math.log2((lines * line + (level ? 40 : 57)) / 2 ** level);
	});
	const last = Math.max(
		0,
		zooms.findIndex((zoom) => zoom <= whole + 0.12)
	);
	return [...zooms.slice(0, last), whole];
}
