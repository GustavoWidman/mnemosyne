/** What the server sends, as `src/api.rs` declares it. */

/** `[id, node, agent, project, session]` */
export type OriginRow = [number, string, string, string, string];
/** `[id, date, at, origin, text]`, with `at` in unix milliseconds where it is known. */
export type MemoryRow = [number, string, number | null, number, string];
/** `[first memory, size, at, origin, text]`. One with no text was forgotten. */
export type SummaryRow = [number, number, number | null, number, string | null];

export type Knobs = {
	wake_lines: number;
	entry_bytes: number;
	part_bytes: number;
	part_lines: number;
};

/** What a bank gained past a mark, or all of it. */
export type Rows = {
	bank: string;
	epoch: number;
	mark: number;
	knobs: Knobs;
	origins: OriginRow[];
	memories: MemoryRow[];
	summaries: SummaryRow[];
};

export type BankRow = {
	name: string;
	memories: number;
	summaries: number;
	waiting: number;
	last: number | null;
};

export type Hello = {
	version: string;
	reads: boolean;
	writes: boolean;
	password: boolean;
	session: boolean;
	refusal: string | null;
};
