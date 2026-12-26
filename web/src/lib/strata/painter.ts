import type { Bank } from '#lib/data/bank.ts';
import { end, levelOf, within, type Span } from '#lib/data/tree.ts';
import { clock, day } from '#lib/ui/text.ts';
import { AXIS, BAR, BAR_GAP, topmost, type Frame } from './frame.ts';
import { ink, type Ink, type Tone } from './ink.ts';
import { clamp, smooth } from './layout.ts';

/** How long a block that just came stays marked. */
export const BORN = 1800;
/** Blocks narrower than this are drawn as one seam. */
const SEAM = 7;
const FONT = "500 11px 'Geist Mono', monospace";

/** A block and where it is drawn: `a` to `b` along time, `c` to `d` across it. */
type Bed = { span: Span; level: number; a: number; b: number; c: number; d: number };

/** Draws the blocks, the days and the bar. The sentences are elements above the canvas. */
export class Painter {
	private readonly ctx: CanvasRenderingContext2D;
	private ink: Ink = ink(false, 1);
	private ratio = 1;
	/** The first memory of every day. */
	private days: { id: number; name: string }[] = [];

	constructor(private readonly canvas: HTMLCanvasElement) {
		this.ctx = canvas.getContext('2d', { alpha: false })!;
	}
	size(width: number, height: number) {
		this.ratio = Math.min(3, devicePixelRatio || 1);
		this.canvas.width = Math.round(width * this.ratio);
		this.canvas.height = Math.round(height * this.ratio);
	}
	dress(dark: boolean, bank: Bank) {
		this.ink = ink(dark, bank.levels);
	}
	read(bank: Bank) {
		this.days = [];
		for (let id = 0; id < bank.count; id++) {
			const date = day(bank.date(id));
			if (date !== this.days.at(-1)?.name) this.days.push({ id, name: date });
		}
	}
	/** `v` on the nearest device pixel. */
	snap = (v: number) => Math.round(v * this.ratio) / this.ratio;

	paint(frame: Frame) {
		const { ctx, ratio } = this;
		ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
		ctx.fillStyle = this.ink.ground;
		ctx.fillRect(0, 0, this.canvas.width / ratio, this.canvas.height / ratio);
		for (let level = frame.bank.levels - 1; level >= 0; level--) this.level(frame, level);
		this.births(frame);
		this.outline(frame);
		if (!frame.upright) this.axis(frame);
		this.bar(frame);
	}

	/** Fills from `a` to `b` along time and `c` to `d` across it. */
	private fill(frame: Frame, a: number, b: number, c: number, d: number, round = 0) {
		const { ctx } = this;
		const [x, y, w, h] = place(frame, a, b, c, d);
		if (round < 1) ctx.fillRect(x, y, w, h);
		else {
			ctx.beginPath();
			ctx.roundRect(x, y, w, h, round);
			ctx.fill();
		}
	}

	private level(frame: Frame, level: number) {
		const { bank, scale, t, lit, bands, upright } = frame;
		const size = 2 ** level;
		const width = scale * size;
		const count = Math.floor(bank.count / size);
		const c = this.snap(bands.start[level]!);
		const d = this.snap(bands.start[level]! + bands.size[level]!) - gap(frame);
		if (!count || d - c < 0.5) return;
		const pale = upright ? smooth(bands.size[level]!, 20, 90) : smooth(width, 74, 108);
		const first = Math.max(0, Math.floor(t / size));
		const last = Math.min(count - 1, Math.floor((t + frame.length / scale) / size));
		const tone: Tone = lit ? 'dim' : 'plain';
		const bed = (i: number): Bed => {
			const at = (i * size - t) * scale;
			const a = Math.max(-8, this.snap(at));
			const b = Math.min(frame.length + 8, this.snap(at + width) - gap(frame));
			return { span: { lo: i * size, size }, level, a, b: Math.max(b, this.snap(at) + 1), c, d };
		};
		if (width < SEAM) this.seam(frame, level, c, d, pale, tone);
		else for (let i = first; i <= last; i++) this.block(frame, bed(i), pale, tone);
		// the last block of an odd count has none above it and reaches up, even as a seam
		if (width < SEAM && count % 2 && last === count - 1) this.block(frame, bed(last), pale, tone);

		for (const i of lit?.rows[level] ?? []) {
			if (i < first) continue;
			if (i > last) break;
			const { a, b, span } = bed(i);
			const old = age(span, bank.count);
			// a hit wide enough to read shows by its marked words, a seam only by its colour
			this.ctx.fillStyle =
				lit!.kind === 'wake'
					? this.ink.block(level, old, pale, 'core')
					: pale < 0.5
						? this.ink.block(level, 0, pale, 'hit')
						: this.ink.block(level, old, pale);
			if (width < SEAM) this.fill(frame, a, Math.max(b, a + 1.5), c, d);
			else {
				const reaches = pale > 0.5 && topmost(span, bank.count);
				this.fill(frame, a, b, reaches ? 0 : c, d, Math.min(3, width / 5));
			}
		}
	}

	/** A level with too many blocks in view to draw each: its ages, then the joints between them. */
	private seam(frame: Frame, level: number, c: number, d: number, pale: number, tone: Tone) {
		const { bank, scale, t, active, lit } = frame;
		const { ctx } = this;
		const size = 2 ** level;
		const width = scale * size;
		const count = Math.floor(bank.count / size);
		const until = Math.min(frame.length, ((count - (count % 2)) * size - t) * scale);
		const stride = 24;
		for (let a = Math.max(0, -t * scale); a < until; a += stride) {
			const old = clamp(1 - (t + (a + stride / 2) / scale) / bank.count, 0, 1);
			ctx.fillStyle = this.ink.block(level, old, pale, tone);
			this.fill(frame, a, Math.min(until, a + stride + 0.5), c, d);
		}
		const joints = smooth(width, 2.2, 6);
		if (joints > 0) {
			ctx.fillStyle = this.ink.ground;
			ctx.globalAlpha = joints;
			for (let i = Math.max(1, Math.ceil(t / size)); (i * size - t) * scale <= until; i++) {
				const a = (i * size - t) * scale;
				this.fill(frame, a - 1, a, c, d);
			}
			ctx.globalAlpha = 1;
		}
		if (lit) return;
		// the part of this level that the active block covers, or the block that covers it
		const core = active.size >= size ? active : { lo: active.lo - (active.lo % size), size };
		if (end(core) > bank.count) return;
		const a = Math.max(0, (core.lo - t) * scale);
		const b = Math.min(until, Math.max((end(core) - t) * scale, a + 1.5));
		if (b <= a) return;
		ctx.fillStyle = this.ink.block(level, age(core, bank.count), pale, 'core');
		this.fill(frame, a, b, c, d);
	}

	private block(frame: Frame, bed: Bed, pale: number, tone: Tone) {
		const { bank, active, upright } = frame;
		const { span, level, a, b, c, d } = bed;
		if (level && !bank.line(span)) return this.hole(frame, bed);
		const core = tone === 'plain' && (within(active, span) || within(span, active));
		const old = age(span, bank.count);
		const round = Math.min(3, (frame.scale * span.size) / 5);
		if (topmost(span, bank.count)) {
			// nothing above it yet, so it reaches up through the sizes still to come
			const reach = upright ? smooth(d, 20, 90) : 1;
			this.ctx.fillStyle = this.ink.block(level, old, Math.max(pale, reach), core ? 'core' : tone);
			this.fill(frame, a, b, 0, d, round);
			if (pale > 0.9 || reach < 1 || upright) return;
		}
		this.ctx.fillStyle = this.ink.block(level, old, pale, core ? 'core' : tone);
		this.fill(frame, a, b, c, d, round);
	}

	/** A block nobody has summarized: an empty bed. */
	private hole(frame: Frame, { span, a, b, c, d }: Bed) {
		const { ctx } = this;
		const [x, y, w, h] = place(frame, a, b, topmost(span, frame.bank.count) ? 0 : c, d);
		ctx.fillStyle = ctx.strokeStyle = this.ink.accent;
		ctx.globalAlpha = w < 8 || h < 8 ? 0.4 : 0.12;
		ctx.fillRect(x, y, w, h);
		ctx.globalAlpha = 1;
		if (w < 8 || h < 8) return;
		ctx.lineWidth = 1;
		ctx.setLineDash([3, 3]);
		ctx.strokeRect(x + 0.5, y + 0.5, w - 1, h - 1);
		ctx.setLineDash([]);
	}

	/** Blocks that just came glow for a moment. */
	private births(frame: Frame) {
		const { ctx } = this;
		for (const [key, at] of frame.born) {
			const left = 1 - (frame.now - at) / BORN;
			if (left <= 0) continue;
			const [lo, last] = key.split('-').map(Number) as [number, number?];
			const span = { lo, size: (last ?? lo) - lo + 1 };
			const level = levelOf(span);
			const a = (lo - frame.t) * frame.scale;
			const b = Math.max(a + 2, a + span.size * frame.scale - gap(frame));
			const { start, size } = frame.bands;
			ctx.fillStyle = this.ink.accent;
			ctx.globalAlpha = 0.55 * left ** 1.5;
			this.fill(frame, a, b, start[level]!, start[level]! + size[level]! - gap(frame), 2);
			ctx.globalAlpha = 1;
		}
	}

	private outline(frame: Frame) {
		const { active, bands, bank, t, scale } = frame;
		const { snap, ctx } = this;
		const a = Math.max(-6, snap((active.lo - t) * scale));
		const b = Math.min(frame.length + 6, snap((end(active) - t) * scale) - gap(frame));
		const level = levelOf(active);
		const c = topmost(active, bank.count) ? 0 : snap(bands.start[level]!);
		const d = snap(bands.start[level]! + bands.size[level]!) - gap(frame);
		if (b < 0 || a > frame.length || b - a < 3 || d - c < (frame.upright ? 40 : 3)) return;
		const [x, y, w, h] = place(frame, a, b, c, d);
		ctx.strokeStyle = this.ink.accent;
		ctx.lineWidth = 1.5;
		ctx.beginPath();
		ctx.roundRect(x + 0.75, y + 0.75, w - 1.5, h - 1.5, Math.min(3, w / 4));
		ctx.stroke();
	}

	private axis({ bank, t, scale, length, view }: Frame) {
		const { ctx, days } = this;
		const middle = AXIS / 2 - 1;
		ctx.font = FONT;
		ctx.textBaseline = 'middle';
		ctx.fillStyle = this.ink.soft;
		const at = (id: number) => (id - t) * scale;
		const first = Math.max(
			0,
			days.findLastIndex((day) => day.id <= Math.max(0, t))
		);
		// the day at the leading edge stays until the next one pushes it out
		const pinned = days[first]!.name;
		const wide = ctx.measureText(pinned).width;
		let free = 0;
		if (first + 1 === days.length || at(days[first + 1]!.id) > wide + 14) {
			ctx.fillText(pinned, 4, middle);
			free = wide + 18;
		}
		for (const { id, name } of days.slice(first + 1)) {
			const x = at(id);
			if (x > length) break;
			ctx.globalAlpha = 0.35;
			ctx.fillRect(Math.round(x) - 1, AXIS - 6, 1, 4);
			ctx.globalAlpha = 1;
			const width = ctx.measureText(name).width;
			if (x < free || x + width + 8 > view) continue;
			ctx.fillText(name, x + 4, middle);
			free = x + width + 26;
		}
		if (scale <= 24) return;
		// hours, once a day is wider than the picture
		ctx.globalAlpha = 0.7;
		for (let id = Math.max(0, Math.ceil(t)); id < bank.count && at(id) + 40 < view; id++) {
			const time = bank.at(id);
			const near = days.some((day) => Math.abs((day.id - id) * scale) < 90);
			if (time === null || at(id) < free || near) continue;
			ctx.fillText(clock(time), at(id) + 4, middle);
			free = at(id) + 90;
		}
		ctx.globalAlpha = 1;
	}

	/** The whole log beside the picture: a scroll bar that also carries every hit. */
	private bar(frame: Frame) {
		const { bank, t, scale, view, lit, active, cross } = frame;
		const { ctx } = this;
		const [c, unit] = [cross + BAR_GAP, view / bank.count];
		const parts = 48;
		for (let i = 0; i < parts; i++) {
			const old = 1 - i / (parts - 1);
			ctx.fillStyle = this.ink.block(Math.min(3, bank.levels - 1), old, 0, 'dim');
			this.fill(frame, (i * view) / parts, ((i + 1) * view) / parts + 0.3, c + 4, c + 8);
		}
		const [a, b] = [Math.max(0, t * unit), Math.min(view, (t + view / scale) * unit)];
		const grow = Math.max(0, 14 - (b - a)) / 2;
		ctx.fillStyle = this.ink.text;
		ctx.globalAlpha = 0.8 - 0.6 * smooth((b - a) / view, 0.9, 1);
		this.fill(frame, clamp(a - grow, 0, view - 14), clamp(b + grow, 14, view), c + 4, c + 8, 2);
		ctx.globalAlpha = 1;
		if (lit?.kind !== 'hit') return;
		ctx.fillStyle = this.ink.accent;
		const hits = lit.rows[0] ?? [];
		for (const id of hits) this.fill(frame, id * unit, id * unit + 1.5, c, c + BAR);
		if (active.size === 1 && hits.includes(active.lo)) {
			const here = clamp(active.lo * unit - 1.5, 0, view - 4);
			ctx.fillStyle = this.ink.text;
			this.fill(frame, here, here + 4, c - 3, c + BAR);
		}
	}
}

/** Pixels between blocks. */
const gap = (frame: Frame) => (frame.upright ? 1.5 : 2);
/** 1 for the first memories, 0 for the newest. */
const age = (span: Span, count: number) => clamp(1 - (span.lo + span.size / 2) / count, 0, 1);

/** The rectangle on the canvas from `a` to `b` along time and `c` to `d` across it. */
const place = (frame: Frame, a: number, b: number, c: number, d: number) =>
	(frame.upright ? [c, a, d - c, b - a] : [a, c + AXIS, b - a, d - c]) as [
		number,
		number,
		number,
		number
	];
