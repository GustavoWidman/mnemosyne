import type { Bank } from '#lib/data/bank.ts';
import type { Span } from '#lib/data/tree.ts';
import type { Bands } from './layout.ts';

/** Blocks lit in the picture, by level and position: what a search found, or what an agent
 * reads. The rest dims. */
export type Lit = { kind: 'hit' | 'wake'; rows: number[][] };

/** Everything one frame shows. */
export type Frame = {
	bank: Bank;
	/** Time runs down and sizes run across, rather than the other way around. */
	upright: boolean;
	/** The memory at the leading edge, and the pixels each takes. */
	t: number;
	scale: number;
	/** Pixels along time: all there are, and those no list covers. */
	length: number;
	view: number;
	/** Pixels across time that the levels share. */
	cross: number;
	bands: Bands;
	/** The level being read in the upright picture, with a fraction between two. */
	reading: number;
	/** The block under the pointer, or the last one picked. */
	active: Span;
	lit: Lit | undefined;
	/** The words a search marks. */
	words: string[];
	/** When blocks that just came appeared, by name. */
	born: Map<string, number>;
	now: number;
};

/** Pixels above a wide picture for the days. */
export const AXIS = 24;
/** The bar that shows the whole log beside the picture, and the gap before it. */
export const BAR = 12;
export const BAR_GAP = 8;

/** Whether the block above `span` would reach past the log, so there is none. */
export const topmost = (span: Span, count: number) =>
	span.lo - (span.lo % (span.size * 2)) + span.size * 2 > count;
