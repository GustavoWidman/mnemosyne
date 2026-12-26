import type { Bank, Origin } from './bank.ts';

/**
 * A search as it is typed: words, `by:` a machine or an agent, `in:` a project, with quotes around
 * a name that has spaces. A line matches when it has all of them, in any order, whatever their
 * case.
 */
export type Search = { words: string[]; by: string[]; in: string[] };

const TERM = /(?:by|in):"[^"]*"?|\S+/g;

export function parse(query: string): Search {
	const search: Search = { words: [], by: [], in: [] };
	for (const term of query.toLowerCase().match(TERM) ?? []) {
		const [, kind, value] = /^(by|in):"?([^"]*)/.exec(term) ?? [];
		if (kind === undefined) search.words.push(term);
		else if (value) search[kind as 'by' | 'in'].push(value);
	}
	return search;
}

export const asks = (search: Search) =>
	search.words.length + search.by.length + search.in.length > 0;

const wrote = (origin: Origin, search: Search) =>
	search.by.every(
		(who) => origin.node.toLowerCase().includes(who) || origin.agent.toLowerCase().includes(who)
	) && search.in.every((project) => origin.project.toLowerCase().includes(project));

/**
 * What matches, by level: the positions of the memories, then of the summaries that still hold
 * the words. A level that lacks a hit the one below has is where the summaries dropped it. A
 * filter by writer asks a summary for a memory of theirs in its block.
 */
export function find(bank: Bank, search: Search): number[][] {
	const out: number[][] = Array.from({ length: bank.levels }, () => []);
	if (!asks(search)) return out;
	const filtered = search.by.length + search.in.length > 0;
	let theirs = new Set<number>();
	for (let level = 0; level < bank.levels; level++) {
		const above = new Set<number>();
		for (let i = 0; i < Math.floor(bank.count / 2 ** level); i++) {
			if (filtered && !(level ? theirs.has(i) : wrote(bank.writer(i), search))) continue;
			above.add(i >> 1);
			const text = bank.fold(level, i);
			if (text && search.words.every((word) => text.includes(word))) out[level]!.push(i);
		}
		theirs = above;
	}
	return out;
}

export const term = (kind: 'by' | 'in', name: string) =>
	`${kind}:${/\s/.test(name) ? `"${name}"` : name}`.toLowerCase();

/** One name, the term that searches for it, and how many memories carry it. */
export type Facet = { term: string; name: string; count: number };

/** Every project, machine and agent, the busiest first. */
export function facets(bank: Bank): Record<'projects' | 'machines' | 'agents', Facet[]> {
	const count = (kind: 'in' | 'by', of: (origin: Origin) => string) => {
		const names = new Map<string, number>();
		for (let id = 0; id < bank.count; id++) {
			const name = of(bank.writer(id));
			if (name) names.set(name, (names.get(name) ?? 0) + 1);
		}
		return [...names]
			.map(([name, count]) => ({ term: term(kind, name), name, count }))
			.sort((a, b) => b.count - a.count);
	};
	return {
		projects: count('in', (origin) => origin.project),
		machines: count('by', (origin) => origin.node),
		agents: count('by', (origin) => origin.agent)
	};
}
