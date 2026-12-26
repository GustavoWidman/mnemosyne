import { end, halves, levelOf, levels, type Span } from './tree.ts';
import type { Knobs, MemoryRow, OriginRow, Rows, SummaryRow } from './wire.ts';

/** Who wrote a row: a machine, and what the agent there said of itself. */
export type Origin = { node: string; agent: string; project: string; session: string };
/** A memory or a summary. */
export type Line = { text: string; origin: Origin; at: number | null };

/** What a delivery of rows changed. */
export type Change = {
	/** The first memory that is new. */
	from: number;
	/** The blocks whose summary was written or forgotten. */
	blocks: Span[];
};

const NOBODY: Origin = { node: '', agent: '', project: '', session: '' };

/** A copy of one bank, which the server's rows keep up to date. */
export class Bank {
	readonly name: string;
	readonly epoch: number;
	mark = 0;
	knobs: Knobs;
	private origins = new Map<number, Origin>();
	private memories: MemoryRow[] = [];
	/** By level, then by position. Level 0 stays empty. */
	private summaries: (SummaryRow | undefined)[][] = [];
	/** Lower-cased lines by level and position, filled as a search asks for them. */
	private folded: string[][] = [];

	constructor(rows: Rows) {
		this.name = rows.bank;
		this.epoch = rows.epoch;
		this.knobs = rows.knobs;
		this.apply(rows);
	}

	/** Whether `rows` go on from this copy. They do not when the bank was made anew. */
	follows(rows: Rows) {
		return rows.epoch === this.epoch && rows.mark >= this.mark;
	}

	apply(rows: Rows): Change {
		const from = this.count;
		for (const [id, node, agent, project, session] of rows.origins) {
			this.origins.set(id, { node, agent, project, session });
		}
		for (const row of rows.memories) this.memories[row[0]] = row;
		const blocks = rows.summaries.map((row) => {
			const span = { lo: row[0], size: row[1] };
			const level = levelOf(span);
			(this.summaries[level] ??= [])[span.lo / span.size] = row;
			delete this.folded[level]?.[span.lo / span.size];
			return span;
		});
		this.mark = rows.mark;
		this.knobs = rows.knobs;
		return { from, blocks };
	}

	/** Everything, as the server would send it. */
	rows(): Rows {
		const origins = [...this.origins].map(([id, o]): OriginRow => [
			id,
			o.node,
			o.agent,
			o.project,
			o.session
		]);
		return {
			bank: this.name,
			epoch: this.epoch,
			mark: this.mark,
			knobs: this.knobs,
			origins,
			memories: this.memories,
			summaries: this.summaries.flat().filter((row) => row !== undefined)
		};
	}

	/** How many memories there are. */
	get count() {
		return this.memories.length;
	}
	get levels() {
		return levels(this.count);
	}
	get newest(): Span {
		return { lo: this.count - 1, size: 1 };
	}
	has(span: Span) {
		return span.lo >= 0 && end(span) <= this.count;
	}

	/** The memory or summary of `span`, or nothing where nobody has written the summary. */
	line(span: Span): Line | undefined {
		const row =
			span.size === 1
				? this.memories[span.lo]
				: this.summaries[levelOf(span)]?.[span.lo / span.size];
		const text = row?.[4];
		if (!row || text == null) return undefined;
		return { text, at: row[2], origin: this.origins.get(row[3]) ?? NOBODY };
	}
	/** The day a memory was written, as `2026-12-01`, by the server's clock. */
	date(id: number) {
		return this.memories[id]?.[1] ?? '';
	}
	at(id: number) {
		return this.memories[id]?.[2] ?? null;
	}
	writer(id: number) {
		return this.origins.get(this.memories[id]?.[3] ?? -1) ?? NOBODY;
	}

	/** Full blocks with no summary, the largest first. */
	missing(): Span[] {
		const out: Span[] = [];
		for (let level = this.levels - 1; level > 0; level--) {
			const size = 2 ** level;
			for (let lo = 0; lo + size <= this.count; lo += size) {
				if (this.summaries[level]?.[lo / size]?.[4] == null) out.push({ lo, size });
			}
		}
		return out;
	}

	/** `span` and the blocks above it that have a summary: what forgetting it would drop. */
	carriers(span: Span): Span[] {
		const out: Span[] = [];
		for (let size = span.size; size <= this.count; size *= 2) {
			const block = { lo: span.lo - (span.lo % size), size };
			if (size > 1 && this.line(block)) out.push(block);
		}
		return out;
	}

	/** `spans` as they can be read: a block with no summary gives way to its halves. */
	readable(spans: Span[]): Span[] {
		return spans.flatMap((span) =>
			span.size === 1 || this.line(span) ? [span] : this.readable(halves(span))
		);
	}

	/** The line at a position of a level, lower-cased, with a memory's id before it. */
	fold(level: number, position: number) {
		const lines = (this.folded[level] ??= []);
		const known = lines[position];
		if (known !== undefined) return known;
		const span = { lo: position * 2 ** level, size: 2 ** level };
		const text = this.line(span)?.text.toLowerCase() ?? '';
		return (lines[position] = level ? text : `#${position} ${this.date(position)} ${text}`);
	}
}
