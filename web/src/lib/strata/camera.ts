import { clamp } from './layout.ts';

/** Where the camera stands: the memory at the leading edge, and log2 of the pixels each takes. */
export type Place = { t: number; zoom: number };

type Motion =
	/** Follows a zoom that input sets, about the memory `at`, which stays at pixel `p`. */
	| { kind: 'zoom'; zoom: number; at: number; p: number }
	| { kind: 'tween'; from: Place; to: Place; start: number; ms: number }
	/** Coasts on, in pixels per millisecond. */
	| { kind: 'glide'; speed: number; fade: number };

/** The most pixels one memory takes. */
const FINEST = 400;
const out = (x: number) => 1 - (1 - x) ** 4;

/**
 * Looks at a stretch of the log at some zoom, and moves between places. It knows the log's length
 * and the room there is, and nothing of what is drawn.
 */
export class Camera implements Place {
	t = 0;
	zoom = 0;
	/** Pixels of time in view. */
	view = 1;
	/** How many memories there are. */
	count = 1;
	/** The zooms the upright picture comes to rest at, finest first; none in the wide one. */
	rests: number[] = [];
	/** Whether to jump where it would glide. */
	calm = false;
	private motion: Motion | undefined;

	get scale() {
		return 2 ** this.zoom;
	}
	/** Pixels per memory with the whole log in view, or as many as fit a log of a few lines. */
	get least() {
		return Math.min(Math.log2(this.view / this.count), Math.log2(FINEST));
	}
	get most() {
		const wide = Math.log2(Math.min(FINEST, this.view * 0.8));
		return Math.max(this.least, this.rests[0] ?? wide);
	}
	get atWhole() {
		return this.zoom <= this.least + 0.01;
	}
	get atFinest() {
		return this.zoom >= this.most - 0.01;
	}
	/** Whether the newest memory is in view. */
	get atEnd() {
		return this.t + this.view / this.scale >= this.count - 0.5;
	}
	get moving() {
		return this.motion !== undefined;
	}
	/** Whether it moves on its own, rather than to a place it was sent. */
	get coasting() {
		return this.motion !== undefined && this.motion.kind !== 'tween';
	}
	get place(): Place {
		return { t: this.t, zoom: this.zoom };
	}
	/** Where it will stand once it stops. */
	get bound() {
		if (this.motion?.kind === 'tween') return this.motion.to.zoom;
		return this.motion?.kind === 'zoom' ? this.motion.zoom : this.zoom;
	}

	private last(zoom = this.zoom) {
		return Math.max(0, this.count - this.view / 2 ** zoom);
	}
	private settle(place: Place): Place {
		const zoom = clamp(place.zoom, this.least, this.most);
		return { zoom, t: clamp(place.t, 0, this.last(zoom)) };
	}

	stop() {
		this.motion = undefined;
	}
	jump(place: Place) {
		this.stop();
		Object.assign(this, this.settle(place));
	}
	/** Goes to `place` in `ms`, or at once when that is a long way at one zoom. */
	go(place: Place, ms: number, now: number) {
		const to = this.settle(place);
		const flat = Math.abs(to.zoom - this.zoom) < 0.5;
		const far = flat && Math.abs(to.t - this.t) * this.scale > this.view * 2.5;
		if (ms <= 0 || this.calm || far) this.jump(to);
		else this.motion = { kind: 'tween', from: this.place, to, start: now, ms };
	}
	/** Zooms about pixel `p` as far as input asks, a little behind it. */
	zoomTo(zoom: number, p: number) {
		const at = this.t + p / this.scale;
		this.motion = { kind: 'zoom', zoom: clamp(zoom, this.least, this.most), at, p };
	}
	/** Puts memory `at` under pixel `p` at `zoom`, as a pinch holds it. */
	pin(at: number, p: number, zoom = this.zoom) {
		this.stop();
		this.zoom = clamp(zoom, this.least, this.most);
		this.t = at - p / this.scale;
		this.stretch();
	}
	pan(px: number) {
		if (this.motion?.kind === 'zoom') this.motion.at += px / this.scale;
		else this.stop();
		this.t = clamp(this.t + px / this.scale, 0, this.last());
	}
	/** Lets go of a drag: coasts on, or comes back from past an end. */
	release(speed: number, fade: number, now: number) {
		const t = clamp(this.t, 0, this.last());
		if (t !== this.t) this.motion = this.back(t, now);
		else if (Math.abs(speed) > 0.08 && !this.calm) this.motion = { kind: 'glide', speed, fade };
	}
	private back(t: number, start: number): Motion {
		return { kind: 'tween', from: this.place, to: { t, zoom: this.zoom }, start, ms: 320 };
	}
	/** Past either end the picture gives less and less. */
	private stretch() {
		const inside = clamp(this.t, 0, this.last());
		const past = (this.t - inside) * this.scale;
		const give = this.calm ? 0 : 1 - 1 / ((Math.abs(past) * 0.5) / this.view + 1);
		this.t = inside + (Math.sign(past) * give * this.view) / this.scale;
	}

	/** Moves on by `ms`, and says whether there is further to go. */
	tick(now: number, ms: number) {
		const { motion } = this;
		if (motion?.kind === 'zoom') {
			const left = motion.zoom - this.zoom;
			const near = Math.abs(left) < 0.0015;
			const share = this.calm || near ? 1 : 1 - Math.exp(-ms / 42);
			this.zoom = near ? motion.zoom : this.zoom + left * share;
			this.t = clamp(motion.at - motion.p / this.scale, 0, this.last());
			if (near) this.stop();
		} else if (motion?.kind === 'tween') {
			const { from, to } = motion;
			const done = clamp((now - motion.start) / motion.ms, 0, 1);
			const eased = out(done);
			this.zoom = from.zoom + (to.zoom - from.zoom) * eased;
			// one point stays still on screen: a pure zoom about it, not a drift and a zoom
			const [a, b, c] = [2 ** -from.zoom, 2 ** -to.zoom, 1 / this.scale];
			const zooms = Math.abs(to.zoom - from.zoom) > 0.01;
			this.t = from.t + (to.t - from.t) * (zooms ? (a - c) / (a - b) : eased);
			if (done === 1) this.jump(to);
		} else if (motion?.kind === 'glide') {
			const before = this.t;
			this.t = clamp(this.t + (motion.speed * ms) / this.scale, 0, this.last());
			motion.speed *= Math.exp(-ms / motion.fade);
			if (Math.abs(motion.speed) < 0.02 || this.t === before) this.stop();
		}
		return this.moving;
	}

	/** The level read at `zoom` in the upright picture, with a fraction between two. */
	reading(zoom = this.zoom) {
		const { rests } = this;
		for (let level = 0; level < rests.length - 1; level++) {
			const [fine, coarse] = [rests[level]!, rests[level + 1]!];
			if (zoom > coarse) return level + clamp((fine - zoom) / (fine - coarse), 0, 1);
		}
		return rests.length - 1;
	}
	/** The zoom that reads `level` in the upright picture. */
	restAt(level: number) {
		const { rests } = this;
		const at = clamp(level, 0, rests.length - 1);
		const [fine, coarse] = [rests[Math.floor(at)]!, rests[Math.ceil(at)]!];
		return fine + (coarse - fine) * (at % 1);
	}
}
