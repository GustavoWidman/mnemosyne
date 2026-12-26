import { expect, test } from 'vitest';
import { bands, column, rests, spines, upright, wide } from './layout.ts';

const chars = Array<number>(12).fill(270);
const cross = 700;

function rows(zoom: number) {
	const out = bands(12);
	const present = new Float64Array(12).fill(1);
	wide({ scale: 2 ** zoom, view: 1400, cross, chars, present }, out);
	return out;
}
const sum = (sizes: Float64Array) => sizes.reduce((a, b) => a + b, 0);

test('the levels fill the picture at every zoom, coarsest first', () => {
	for (let zoom = -1; zoom < 8.6; zoom += 0.1) {
		const { start, size } = rows(zoom);
		expect(sum(size), `zoom ${zoom}`).toBeCloseTo(cross, 6);
		expect(Math.min(...size), `zoom ${zoom}`).toBeGreaterThan(0);
		expect(start[11]).toBe(0);
		expect(start[0]! + size[0]!).toBeCloseTo(cross, 6);
	}
});

test('nothing jumps while the picture zooms', () => {
	let before = rows(-1);
	for (let zoom = -0.99; zoom < 8.6; zoom += 0.01) {
		const now = rows(zoom);
		const jump = Math.max(...now.start.map((at, level) => Math.abs(at - before.start[level]!)));
		expect(jump, `zoom ${zoom}`).toBeLessThan(14);
		before = now;
	}
});

test('upright, the level being read has the room and the rest are seams', () => {
	const out = bands(12);
	upright(3, 350, out);
	expect(sum(out.size)).toBeCloseTo(350, 6);
	expect(out.size[3]).toBeGreaterThanOrEqual(column(350, 12));
	expect(out.start[3]).toBeCloseTo(spines(3, 12), 6);
	upright(3.5, 350, out);
	expect(sum(out.size)).toBeCloseTo(350, 6);
	expect(out.size[3]! + out.size[4]!).toBeGreaterThan(column(350, 12));
});

test('upright, every level finer than the whole log has a zoom of its own', () => {
	const whole = Math.log2(750 / 2417);
	const zooms = rests(chars, 260, whole);
	expect(zooms.at(-1)).toBe(whole);
	expect(zooms.length).toBeGreaterThan(5);
	expect([...zooms].sort((a, b) => b - a)).toEqual(zooms);
	expect(rests([80], 260, 9)).toEqual([9]);
});
