import { describe, expect, test } from 'vitest';
import { Bank } from './bank.ts';
import { facets, find, parse } from './search.ts';
import type { Rows } from './wire.ts';

const knobs = { wake_lines: 96, entry_bytes: 280, part_bytes: 20_000, part_lines: 500 };
const LAB = 1;
const PHONE = 2;

const start = (): Rows => ({
	bank: 'default',
	epoch: 7,
	mark: 7,
	knobs,
	origins: [
		[LAB, 'lab', 'claude-code', 'harbor', 's1'],
		[PHONE, 'phone', 'codex', 'lantern', 's2']
	],
	memories: [
		[0, '2026-12-01', 1000, LAB, 'The mail relay runs on lab'],
		[1, '2026-12-01', 2000, LAB, 'Refunds go out at nine'],
		[2, '2026-12-02', null, PHONE, 'The parser keeps the join live set'],
		[3, '2026-12-02', 4000, PHONE, 'The relay needs port 25'],
		[4, '2026-12-03', 5000, LAB, 'Deploys go to lab first']
	],
	summaries: [
		[0, 2, 2500, LAB, 'mail relay on lab; refunds at nine'],
		[2, 2, 4500, PHONE, 'parser live set']
	]
});

describe('a bank', () => {
	test('reads its lines and says which blocks nobody summarized', () => {
		const bank = new Bank(start());
		expect(bank.count).toBe(5);
		expect(bank.levels).toBe(3);
		expect(bank.line({ lo: 0, size: 2 })?.origin.node).toBe('lab');
		expect(bank.line({ lo: 0, size: 4 })).toBeUndefined();
		expect(bank.missing()).toEqual([{ lo: 0, size: 4 }]);
		expect(bank.readable([{ lo: 0, size: 4 }, bank.newest])).toEqual([
			{ lo: 0, size: 2 },
			{ lo: 2, size: 2 },
			{ lo: 4, size: 1 }
		]);
	});

	test('takes up what the server sends and gives back all of it', () => {
		const bank = new Bank(start());
		const change = bank.apply({
			...start(),
			mark: 10,
			origins: [[3, 'juno', 'cursor', '', 's3']],
			memories: [[5, '2026-12-03', 6000, 3, 'New']],
			summaries: [
				[2, 2, 6500, 3, null],
				[0, 4, 6600, 3, 'relay, refunds, parser']
			]
		});
		expect(change).toEqual({
			from: 5,
			blocks: [
				{ lo: 2, size: 2 },
				{ lo: 0, size: 4 }
			]
		});
		expect(bank.line({ lo: 2, size: 2 })).toBeUndefined();
		expect(bank.missing()).toEqual([
			{ lo: 2, size: 2 },
			{ lo: 4, size: 2 }
		]);
		expect(bank.carriers({ lo: 1, size: 1 })).toEqual([
			{ lo: 0, size: 2 },
			{ lo: 0, size: 4 }
		]);
		const copy = new Bank(bank.rows());
		expect(copy.rows()).toEqual(bank.rows());
	});

	test('starts over when the bank was made anew or lost rows', () => {
		const bank = new Bank(start());
		expect(bank.follows({ ...start(), mark: 9 })).toBe(true);
		expect(bank.follows({ ...start(), epoch: 8 })).toBe(false);
		expect(bank.follows({ ...start(), mark: 3 })).toBe(false);
	});
});

describe('a search', () => {
	const bank = new Bank(start());
	const hits = (query: string) => find(bank, parse(query));

	test('finds the words in any order and shows where the summaries dropped them', () => {
		expect(hits('relay the')).toEqual([[0, 3], [], []]);
		expect(hits('RELAY')).toEqual([[0, 3], [0], []]);
		expect(hits('nothing')).toEqual([[], [], []]);
	});

	test('narrows by writer and project, and a summary by whose memories it covers', () => {
		expect(hits('by:codex')).toEqual([[2, 3], [1], []]);
		expect(hits('by:phone relay')).toEqual([[3], [], []]);
		expect(hits('in:harbor')).toEqual([[0, 1, 4], [0], []]);
	});

	test('finds a memory by its id and its day', () => {
		expect(hits('#3')[0]).toEqual([3]);
		expect(hits('2026-12-02')[0]).toEqual([2, 3]);
	});

	test('a block with no summary is no hit, and an empty search has none', () => {
		expect(hits('by:lab')[2]).toEqual([]);
		expect(hits('by:')).toEqual([[], [], []]);
	});

	test('facets count each name, the busiest first', () => {
		const { projects, machines, agents } = facets(bank);
		expect(projects.map((f) => [f.term, f.count])).toEqual([
			['in:harbor', 3],
			['in:lantern', 2]
		]);
		expect(machines[0]).toEqual({ term: 'by:lab', name: 'lab', count: 3 });
		expect(agents.map((f) => f.name)).toEqual(['claude-code', 'codex']);
	});

	test('a summary written later is searched by its new words', () => {
		const live = new Bank(start());
		expect(find(live, parse('refunds'))[1]).toEqual([0]);
		live.apply({ ...start(), memories: [], summaries: [[0, 2, 9000, LAB, 'the relay']] });
		expect(find(live, parse('refunds'))[1]).toEqual([]);
	});
});
