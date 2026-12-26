/**
 * The arithmetic of the tree. Memories are numbered from 0, and a summary covers a block of 2, 4,
 * 8 … of them, so the blocks form a binary tree over the log.
 */

/** `size` memories from `lo` on. Size 1 is a single memory; any other size is a power of two
 * that divides `lo`. */
export type Span = { lo: number; size: number };

/** 0 for a memory, 1 for a block of two, 2 for four … */
export const levelOf = (span: Span) => Math.log2(span.size);
export const end = (span: Span) => span.lo + span.size;
export const same = (a: Span | null, b: Span | null) => a?.lo === b?.lo && a?.size === b?.size;
export const within = (a: Span, b: Span) => a.lo >= b.lo && end(a) <= end(b);

export const parent = ({ lo, size }: Span): Span => ({
	lo: lo - (lo % (size * 2)),
	size: size * 2
});
export const halves = ({ lo, size }: Span): [Span, Span] => [
	{ lo, size: size / 2 },
	{ lo: lo + size / 2, size: size / 2 }
];

/** `2341` or `2336-2343`. */
export const name = (span: Span) =>
	span.size === 1 ? `${span.lo}` : `${span.lo}-${end(span) - 1}`;

/** The span `text` names, if it names one inside the first `count` memories. */
export function parse(text: string, count: number): Span | null {
	const match = /^#?(\d+)(?:-(\d+))?$/.exec(text);
	if (!match) return null;
	const lo = Number(match[1]);
	const size = Number(match[2] ?? lo) - lo + 1;
	const block = size > 0 && Number.isInteger(Math.log2(size)) && lo % size === 0;
	return block && lo + size <= count ? { lo, size } : null;
}

/** How many sizes of block the first `count` memories fill, single memories included. */
export const levels = (count: number) => (count ? Math.floor(Math.log2(count)) + 1 : 0);

/**
 * What an agent reads when it wakes: at most `budget` spans that tile the first `count` memories,
 * single memories at the end and ever larger blocks towards the start. The server computes the
 * same in `src/core/tree.rs`, and one set of fixtures holds both to OptMem's answer.
 */
export function cover(count: number, budget: number): Span[] {
	if (count <= budget) return Array.from({ length: count }, (_, lo) => ({ lo, size: 1 }));
	let [lo, hi] = [0, 1];
	for (let i = 0; i < 60; i++) {
		const mid = (lo + hi) / 2;
		if (tile(count, mid).length > budget) lo = mid;
		else hi = mid;
	}
	const spans = tile(count, hi);
	while (spans.length < budget) {
		const i = spans.findLastIndex((span) => span.size > 1);
		if (i < 0) break;
		spans.splice(i, 1, ...halves(spans[i]!));
	}
	return spans;
}

/** A block stays whole while its size is at most `alpha` times its age. */
function tile(count: number, alpha: number): Span[] {
	const out: Span[] = [];
	const stack: Span[] = [{ lo: 0, size: 2 ** Math.ceil(Math.log2(count)) }];
	for (let span = stack.pop(); span; span = stack.pop()) {
		if (span.lo >= count) continue;
		if (span.size > 1 && (end(span) > count || span.size > alpha * (count - span.lo))) {
			const [older, newer] = halves(span);
			stack.push(newer, older);
		} else out.push(span);
	}
	return out;
}
