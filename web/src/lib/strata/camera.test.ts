import { expect, test } from 'vitest';
import { Camera } from './camera.ts';

function camera(count = 2000, view = 1000) {
	const c = new Camera();
	Object.assign(c, { count, view });
	c.jump({ t: 0, zoom: -Infinity });
	return c;
}
/** Runs it to rest, a frame at a time. */
function run(c: Camera, each: () => void = () => {}) {
	for (let now = 0; now < 5000 && c.tick(now, 16); now += 16) each();
}
const under = (c: Camera, p: number) => c.t + p / c.scale;

test('it opens on the whole log and stays inside it', () => {
	const c = camera();
	expect(c.atWhole).toBe(true);
	expect(c.scale).toBeCloseTo(0.5);
	c.pan(-500);
	expect(c.t).toBe(0);
	c.jump({ t: 1e9, zoom: 3 });
	expect(c.atEnd).toBe(true);
	expect(under(c, 1000)).toBeCloseTo(2000);
});

test('the memory under the pointer stays there through a zoom and back', () => {
	const c = camera();
	const at = under(c, 620);
	c.zoomTo(5, 620);
	run(c, () => expect(under(c, 620)).toBeCloseTo(at, 6));
	expect(c.zoom).toBe(5);
	c.zoomTo(1, 620);
	run(c, () => expect(under(c, 620)).toBeCloseTo(at, 6));
	expect(c.zoom).toBe(1);
});

test('a move to a place is one zoom about a still point', () => {
	const c = camera();
	const to = { t: 700, zoom: 3 };
	const [a, b] = [1 / c.scale, 1 / 2 ** to.zoom];
	const still = to.t / (a - b);
	c.go(to, 200, 0);
	run(c, () => expect(c.t + still / c.scale).toBeCloseTo(still * a, 6));
	expect(c.place).toEqual(to);
});

test('a drag past an end gives less and less, and comes back', () => {
	const c = camera();
	c.jump({ t: 0, zoom: 3 });
	c.pin(0, 100);
	const first = -c.t * c.scale;
	c.pin(0, 200);
	const second = -c.t * c.scale;
	expect(first).toBeGreaterThan(20);
	expect(first).toBeLessThan(100);
	expect(second - first).toBeLessThan(first);
	c.release(0, 400, 0);
	run(c);
	expect(c.t).toBe(0);
});

test('a log shorter than the picture starts at its edge', () => {
	const c = camera(1, 1000);
	expect(c.scale).toBeCloseTo(400);
	c.pan(300);
	expect(c.t).toBe(0);
	expect(c.atEnd).toBe(true);
});

test('upright, each rest reads its level', () => {
	const c = camera(2000, 800);
	c.rests = [6, 5, 3.5, c.least];
	for (const [level, zoom] of c.rests.entries()) {
		expect(c.reading(zoom)).toBeCloseTo(level);
		expect(c.restAt(level)).toBeCloseTo(zoom);
	}
	expect(c.reading(5.5)).toBeCloseTo(0.5);
	expect(c.restAt(9)).toBeCloseTo(c.least);
});
