import type { Bank, Change } from '#lib/data/bank.ts';
import { end, halves, levelOf, name, parent, same, type Span } from '#lib/data/tree.ts';
import { Camera, type Place } from './camera.ts';
import { AXIS, BAR, BAR_GAP, topmost, type Frame, type Lit } from './frame.ts';
import { hands, type Held } from './hands.ts';
import { WORDS, bands, clamp, column, rests, smooth, upright, wide } from './layout.ts';
import { BORN, Painter } from './painter.ts';
import { Sentences } from './sentences.ts';

/** What the picture shows, for the controls around it. */
export type View = {
	/** The finest level whose sentences can be read. */
	level: number;
	/** The block of that level at the leading edge. */
	top: Span;
	upright: boolean;
	atWhole: boolean;
	atFinest: boolean;
};
export type Hooks = {
	/** The block under the pointer or, without one, the last one picked. */
	active: (span: Span) => void;
	view: (view: View) => void;
	/** A block was picked, by a click or tap or with the arrow keys. */
	pick: (span: Span, by: 'pointer' | 'key') => void;
};
export type Parts = {
	root: HTMLElement;
	canvas: HTMLCanvasElement;
	layer: HTMLElement;
	/** The names of the levels beside a wide picture, finest first. */
	marks: HTMLElement[];
};

/** How wide a block is when its level is the one being read. */
const READ = 230;

/** Whether a picture of this size has time run down rather than across. */
export const stands = (width: number, height: number) => width < 760 || height < 420;

/**
 * The tree as one picture. Time runs along it, every size of block has a row of its own, and one
 * camera looks at it: far off the largest summaries are what can be read, close by the memories.
 */
export class Strata implements Held {
	readonly camera = new Camera();
	upright = false;
	cross = 1;
	/** The last block picked. */
	cursor: Span;
	/** Collects how long each frame took to draw, when there is an array. */
	timings: number[] | undefined;

	private readonly painter: Painter;
	private readonly sentences: Sentences;
	private hovered: Span | undefined;
	private length = 0;
	/** Pixels a list covers at the far end, and how many it will once it is open. */
	private inset = 0;
	private insetTo = 0;
	private chars: number[] = [];
	private bands = bands(1);
	private present = new Float64Array(1);
	private lit: Lit | undefined;
	private words: string[] = [];
	private born = new Map<string, number>();
	private raf = 0;
	private last = 0;
	private reported = '';
	private readonly dark = matchMedia('(prefers-color-scheme: dark)');
	private readonly calm = matchMedia('(prefers-reduced-motion: reduce)');
	private readonly closed = new AbortController();
	private readonly feel: () => void;

	constructor(
		private readonly parts: Parts,
		private bank: Bank,
		private readonly hooks: Hooks
	) {
		const { signal } = this.closed;
		this.painter = new Painter(parts.canvas);
		this.sentences = new Sentences(parts.layer, this.painter.snap);
		this.cursor = bank.newest;
		this.camera.calm = this.calm.matches;
		this.take();
		this.dark.addEventListener('change', () => this.dress(), { signal });
		this.calm.addEventListener('change', () => (this.camera.calm = this.calm.matches), { signal });
		const watch = new ResizeObserver(() => this.resize());
		watch.observe(parts.root);
		signal.addEventListener('abort', () => watch.disconnect());
		this.resize();
		this.feel = hands(parts.root, this, signal);
	}
	destroy() {
		this.closed.abort();
		cancelAnimationFrame(this.raf);
	}

	/** Shows another bank, from the start. */
	show(bank: Bank) {
		this.bank = bank;
		this.hovered = undefined;
		this.cursor = bank.newest;
		this.born.clear();
		this.sentences.clear();
		this.take();
		this.fit();
		this.open();
		this.hooks.active(this.cursor);
	}
	/** Takes in what `change` brought to the bank it shows. */
	arrive(change: Change) {
		const { camera, bank } = this;
		const [whole, follows, reading] = [camera.atWhole, camera.atEnd, camera.reading()];
		const onNewest = end(this.cursor) === change.from && this.cursor.size === 1;
		const now = performance.now();
		for (let lo = change.from; lo < bank.count; lo++) this.born.set(name({ lo, size: 1 }), now);
		for (const span of change.blocks) if (bank.line(span)) this.born.set(name(span), now);
		this.sentences.stale(change.blocks);
		this.take();
		this.fit();
		if (onNewest) this.cursor = bank.newest;
		if (!camera.moving) {
			const zoom = whole ? camera.least : this.upright ? camera.restAt(reading) : camera.zoom;
			camera.go({ zoom, t: whole ? 0 : follows ? bank.count : camera.t }, 320, now);
		}
		this.hooks.active(this.active);
		this.dirty();
	}
	/** Reads from the bank what drawing needs of all of it. */
	private take() {
		const { bank } = this;
		this.camera.count = bank.count;
		this.bands = bands(bank.levels);
		this.present = new Float64Array(bank.levels);
		this.chars = Array.from({ length: bank.levels }, (_, level) => {
			const size = 2 ** level;
			let longest = 0;
			for (let lo = 0; lo + size <= bank.count; lo += size) {
				longest = Math.max(longest, bank.line({ lo, size })?.text.length ?? 0);
			}
			return longest;
		});
		this.painter.read(bank);
		this.dress();
	}
	private dress() {
		this.painter.dress(this.dark.matches, this.bank);
		this.dirty();
	}

	private resize() {
		const { root } = this.parts;
		const { clientWidth: width, clientHeight: height } = root;
		if (!width || !height) return;
		const { camera } = this;
		const [first, whole, stood] = [!this.length, camera.atWhole, this.upright];
		const reading = this.level;
		const middle = camera.t + camera.view / camera.scale / 2;
		this.upright = stands(width, height);
		this.painter.size(width, height);
		[this.length, this.cross] = this.upright
			? [height, width - BAR - BAR_GAP]
			: [width, height - AXIS - BAR - BAR_GAP];
		this.fit();
		if (first) this.open();
		else {
			const turned = stood !== this.upright;
			let zoom = whole && !turned ? camera.least : camera.zoom;
			if (this.upright) zoom = camera.restAt(turned ? reading : Math.round(camera.reading()));
			camera.jump({ zoom, t: middle - camera.view / 2 ** zoom / 2 });
		}
		this.sentences.clear();
		this.draw(performance.now());
	}
	private fit() {
		const { camera, bank, cross } = this;
		if (this.upright) this.inset = this.insetTo = 0;
		camera.view = Math.max(1, this.length - this.inset);
		const whole = Math.log2(camera.view / bank.count);
		camera.rests = this.upright ? rests(this.chars, column(cross, bank.levels) - 26, whole) : [];
	}
	/** A wide picture opens on the whole log, an upright one on the newest memories. */
	private open() {
		const { camera, bank } = this;
		camera.jump({ zoom: this.upright ? camera.most : camera.least, t: bank.count });
		this.dirty();
	}
	/** Leaves `px` at the far end to a list. */
	setInset(px: number) {
		if (this.upright || px === this.insetTo) return;
		this.insetTo = px;
		this.dirty();
	}

	private get active() {
		return this.hovered ?? this.cursor;
	}
	/** The level being read: the one the upright picture is nearest to, or the finest with words. */
	private get level() {
		const { camera } = this;
		if (this.upright) return Math.round(camera.reading());
		return clamp(Math.ceil(Math.log2(WORDS / camera.scale)), 0, this.bank.levels - 1);
	}
	private go(place: Place, ms: number) {
		this.camera.go(place, ms, performance.now());
		this.dirty();
	}
	/** Goes to `zoom` while what is at pixel `p` stays there. */
	private about(p: number, zoom: number, ms: number) {
		const to = clamp(zoom, this.camera.least, this.camera.most);
		this.go({ t: this.camera.t + p / this.camera.scale - p / 2 ** to, zoom: to }, ms);
	}
	/** The pixel to zoom about: the cursor while it is in view, or else the end or the middle. */
	private get anchor() {
		const { camera, cursor } = this;
		const p = (cursor.lo + cursor.size / 2 - camera.t) * camera.scale;
		if (p > 0 && p < camera.view && !camera.atWhole) return p;
		return end(cursor) === camera.count ? camera.view : camera.view / 2;
	}
	/** One step in or out. */
	step(by: 1 | -1, ms = 220) {
		const { camera } = this;
		const next = this.upright
			? camera.restAt(Math.round(camera.reading(camera.bound)) - by)
			: camera.bound + by;
		this.about(this.anchor, next, ms);
	}
	whole(ms = 260) {
		this.go({ t: 0, zoom: this.camera.least }, ms);
	}
	/** Zooms to where the sentences of `level` are read. */
	read(level: number) {
		const zoom = this.upright ? this.camera.restAt(level) : Math.log2(READ / 2 ** level);
		this.about(this.anchor, zoom, 260);
	}
	settle(reading: number, p: number) {
		this.about(p, this.camera.restAt(Math.round(reading)), 240);
	}
	/** Opens `span`: it fills the picture, and what it was made from can be read under it. */
	frame(span: Span, ms = 280) {
		const { camera } = this;
		const fills = this.upright
			? camera.restAt(Math.max(0, levelOf(span) - 1))
			: Math.log2((camera.view * 0.94) / span.size);
		const zoom = clamp(fills, camera.least, camera.most);
		const [scale, view] = [2 ** zoom, camera.view];
		const tall = this.upright && span.size * scale > view;
		const t = tall ? span.lo - 12 / scale : span.lo + span.size / 2 - view / scale / 2;
		this.go({ t, zoom }, ms);
	}
	/** Moves as little as it takes for the sentence of `span` to be read. */
	reveal(span: Span, ms = 110) {
		const { camera } = this;
		const { view } = camera;
		const least = span.size === 1 ? 260 : 170;
		const wanted = this.upright
			? camera.restAt(levelOf(span))
			: clamp(
					camera.bound,
					Math.log2(least / span.size),
					Math.log2(Math.max(least, view * 0.6) / span.size)
				);
		const zoom = clamp(wanted, camera.least, camera.most);
		const scale = 2 ** zoom;
		const middle = camera.t + view / camera.scale / 2;
		let t = zoom === camera.zoom ? camera.t : middle - view / scale / 2;
		const [size, a] = [span.size * scale, (span.lo - t) * scale];
		const margin = Math.min(48, (view - size) / 2);
		if (a < margin || a + size > view - margin) t = span.lo + (span.size - view / scale) / 2;
		this.go({ t, zoom }, ms);
	}
	restore(place: Place) {
		this.go(place, 0);
	}
	/** Goes from the cursor to a block next to it in the tree, as an arrow key points. */
	walk(key: string) {
		const { cursor, bank } = this;
		const [back, on, up] = this.upright
			? ['ArrowUp', 'ArrowDown', 'ArrowLeft']
			: ['ArrowLeft', 'ArrowRight', 'ArrowUp'];
		let to: Span;
		if (key === back) to = { ...cursor, lo: cursor.lo - cursor.size };
		else if (key === on) {
			to = { ...cursor, lo: end(cursor) };
			// past the last full block of a size, the next one is smaller
			while (!bank.has(to) && to.size > 1 && to.lo < bank.count) to = halves(to)[0];
		} else if (key === up) to = parent(cursor);
		else to = cursor.size > 1 ? halves(cursor)[0] : cursor;
		if (bank.has(to) && !same(to, cursor)) this.hooks.pick(to, 'key');
	}

	/** Outlines a block from outside the picture, as a line of a list does. */
	hover(span: Span | undefined) {
		if (!this.upright) this.parts.root.style.cursor = span ? this.pointer(span) : '';
		if (same(span ?? null, this.hovered ?? null)) return;
		this.hovered = span;
		this.hooks.active(this.active);
		this.dirty();
	}
	private pointer(span: Span) {
		const { scale, view } = this.camera;
		return span.size * scale > view * 0.95 ? 'zoom-out' : 'zoom-in';
	}
	pick(span: Span) {
		this.hooks.pick(span, 'pointer');
	}
	setCursor(span: Span) {
		this.cursor = span;
		this.hovered = undefined;
		this.hooks.active(span);
		this.dirty();
	}
	setLit(lit: Lit | undefined, words: string[] = []) {
		this.lit = lit;
		this.words = words;
		this.dirty();
	}

	/** The block at a point of the picture. */
	hit(x: number, y: number): Span | undefined {
		const { camera, bank, bands, cross } = this;
		const [a, c] = this.upright ? [y, x] : [x, y - AXIS];
		if (c < 0 || c > cross || a < 0 || a > camera.view) return undefined;
		const id = Math.floor(camera.t + a / camera.scale);
		if (id < 0 || id >= bank.count) return undefined;
		for (let level = 0; level < bank.levels; level++) {
			const size = 2 ** level;
			const span = { lo: id - (id % size), size };
			// a block with none above it reaches to the edge
			if (c >= bands.start[level]! || topmost(span, bank.count)) return span;
		}
		return undefined;
	}
	onBar(x: number, y: number) {
		return (this.upright ? x : y - AXIS) > this.cross;
	}

	dirty() {
		if (this.raf || !this.length || this.closed.signal.aborted) return;
		this.last = performance.now();
		this.raf = requestAnimationFrame(this.tick);
	}
	private readonly tick = (now: number) => {
		this.raf = 0;
		const ms = clamp(now - this.last, 1, 50);
		this.last = now;
		const slides = this.slide(ms);
		const moves = this.camera.tick(now, ms);
		const fades = this.draw(now);
		if (slides || moves || fades) this.raf ||= requestAnimationFrame(this.tick);
		if (!moves) this.feel();
	};
	/** Makes room for a list, or takes it back. */
	private slide(ms: number) {
		const left = this.insetTo - this.inset;
		if (!left) return false;
		const { camera } = this;
		const whole = camera.atWhole;
		const done = Math.abs(left) < 0.5 || camera.calm;
		this.inset = done ? this.insetTo : this.inset + left * (1 - Math.exp(-ms / 45));
		camera.view = Math.max(1, this.length - this.inset);
		if (!camera.moving) camera.jump({ t: camera.t, zoom: whole ? camera.least : camera.zoom });
		return !done;
	}

	/** Draws one frame, and says whether something is still fading. */
	private draw(now: number) {
		const began = performance.now();
		const { camera, bank, cross, chars, present } = this;
		const { t, scale, view } = camera;
		const reading = this.upright ? camera.reading() : 0;
		if (this.upright) upright(reading, cross, this.bands);
		else {
			// near the end the largest blocks have none in view, and their rows give way
			for (let level = 0; level < bank.levels; level++) {
				const full = Math.floor(bank.count / 2 ** level) * 2 ** level;
				present[level] = smooth((full - t) * scale, 0, 140);
			}
			wide({ scale, view, cross, chars, present }, this.bands);
		}
		for (const [key, at] of this.born) if (now - at > BORN) this.born.delete(key);
		const frame: Frame = {
			...{ bank, upright: this.upright, t, scale, length: this.length, view, cross },
			...{ bands: this.bands, reading, active: this.active },
			...{ lit: this.lit, words: this.words, born: this.born, now }
		};
		this.painter.paint(frame);
		const fades = this.sentences.lay(frame);
		if (!this.upright) this.mark();
		this.report();
		this.timings?.push(performance.now() - began);
		return fades || this.born.size > 0;
	}
	/** Puts the name of each level beside its row. */
	private mark() {
		const { start, size } = this.bands;
		for (const [level, mark] of this.parts.marks.entries()) {
			if (!mark || level >= size.length) continue;
			const y = Math.round(start[level]! + AXIS + Math.min(size[level]! / 2 - 1, 15));
			mark.style.transform = `translateY(${y}px) translateY(-50%)`;
			mark.style.visibility = size[level]! < 10 ? 'hidden' : '';
			mark.toggleAttribute('data-read', this.camera.scale * 2 ** level >= WORDS);
		}
	}
	private report() {
		const { camera, bank, level } = this;
		const size = 2 ** level;
		const edge = Math.min(Math.max(0, camera.t + 30 / camera.scale), bank.count - 1);
		const view: View = {
			...{ level, top: { lo: Math.floor(edge / size) * size, size }, upright: this.upright },
			...{ atWhole: camera.atWhole, atFinest: camera.atFinest }
		};
		const seen = JSON.stringify(view);
		if (seen === this.reported) return;
		this.reported = seen;
		this.hooks.view(view);
	}
}
