import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';
import { cover, halves, levels, name, parent, parse } from './tree.ts';

const golden = readFileSync(new URL('../../../../tests/golden/cover.txt', import.meta.url), 'utf8');

test('cover matches OptMem on every fixture the server is held to', () => {
	const wrong: string[] = [];
	const cases = golden.trimEnd().split('\n');
	for (const line of cases) {
		const [budget, count, ...runs] = line.split(' ');
		const sizes = runs.flatMap((run) => {
			const [size, times] = run.split('x').map(Number);
			return Array<number>(times!).fill(size!);
		});
		let lo = 0;
		const expected = sizes.map((size) => ({ lo: (lo += size) - size, size }));
		const actual = cover(Number(count), Number(budget));
		if (JSON.stringify(actual) !== JSON.stringify(expected)) wrong.push(`${count} in ${budget}`);
	}
	expect(cases.length).toBeGreaterThan(1500);
	expect(wrong).toEqual([]);
});

test('a block and its halves name each other', () => {
	const block = { lo: 2336, size: 8 };
	expect(halves(block).map(parent)).toEqual([block, block]);
	expect(name(block)).toBe('2336-2343');
	expect(name({ lo: 7, size: 1 })).toBe('7');
});

test('only aligned blocks inside the log parse', () => {
	expect(parse('#2336-2343', 2400)).toEqual({ lo: 2336, size: 8 });
	expect(parse('7', 8)).toEqual({ lo: 7, size: 1 });
	for (const text of ['2336-2344', '2337-2344', '8', '6-9', '9-8', 'x', '']) {
		expect(parse(text, 8), text).toBeNull();
	}
});

test('a level counts once one block of its size is full', () => {
	expect([0, 1, 2, 3, 4, 2417].map(levels)).toEqual([0, 1, 2, 2, 3, 12]);
});
