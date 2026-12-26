import type { Span } from '#lib/data/tree.ts';
import type { Camera } from './camera.ts';
import { clamp } from './layout.ts';

/** What hands take hold of. */
export type Held = {
	readonly camera: Camera;
	readonly upright: boolean;
	readonly cross: number;
	/** The block at a point of the picture. */
	hit(x: number, y: number): Span | undefined;
	/** Whether a point is on the bar rather than on the blocks. */
	onBar(x: number, y: number): boolean;
	hover(span: Span | undefined): void;
	pick(span: Span): void;
	/** Comes to rest at the level nearest to `reading`, with pixel `p` staying put. */
	settle(reading: number, p: number): void;
	dirty(): void;
};

type Point = { clientX: number; clientY: number };
type Grab = {
	/** `press` is not yet a drag; `depth` goes from size to size; `words` selects text. */
	kind: 'press' | 'pan' | 'depth' | 'pinch' | 'bar' | 'words';
	from: Point;
	/** The memory held, and the zoom, the level and the spread of the fingers when it was taken. */
	at: number;
	zoom: number;
	reading: number;
	spread: number;
	/** The last of its way, to tell its speed. */
	trail: { p: number; at: number }[];
	/** Whether it caught a picture that was moving. */
	caught: boolean;
};

/** Pixels a finger or a mouse may wander before a press is a drag. */
const slop = (event: PointerEvent) => (event.pointerType === 'mouse' ? 4 : 9);
/** A drag across this much of the upright picture goes one level up or down. */
const DEPTH = 0.46;

/**
 * Wires mouse, wheel, trackpad and fingers on `root` to the picture. `feel` looks again at what is
 * under a resting mouse, for when the picture has moved, and `forget` ignores the mouse until it
 * moves.
 */
export function hands(root: HTMLElement, held: Held, signal: AbortSignal) {
	const { camera } = held;
	const fingers = new Map<number, Point>();
	let mouse: Point | undefined;
	let grab: Grab | undefined;

	const local = (point: Point) => {
		const box = root.getBoundingClientRect();
		return [point.clientX - box.left, point.clientY - box.top] as const;
	};
	/** Pixels along time. */
	const along = (point: Point) => {
		const [x, y] = local(point);
		return clamp(held.upright ? y : x, 0, camera.view);
	};
	const pair = () => [...fingers.values()] as [Point, Point];
	const spread = ([a, b] = pair()) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
	const middle = ([a, b] = pair()) => ({
		clientX: (a.clientX + b.clientX) / 2,
		clientY: (a.clientY + b.clientY) / 2
	});
	const memory = (p: number) => camera.t + p / camera.scale;

	function on<K extends keyof HTMLElementEventMap>(
		kind: K,
		react: (event: HTMLElementEventMap[K]) => void,
		passive = true
	) {
		root.addEventListener(kind, react, { signal, passive });
	}

	const feel = () => {
		if (mouse && !grab && !camera.moving) held.hover(held.hit(...local(mouse)));
	};

	const wheel = (event: WheelEvent) => {
		event.preventDefault();
		const unit = [1, 18, 400][event.deltaMode]!;
		const sideways = event.shiftKey && !event.deltaX;
		const dx = (sideways ? event.deltaY : event.deltaX) * unit;
		const dy = sideways ? 0 : event.deltaY * unit;
		const p = along(event);
		// a trackpad's pinch comes as a wheel with ctrl held
		if (event.ctrlKey) camera.zoomTo(camera.bound - dy * 0.014, p);
		else if (Math.abs(dx) > Math.abs(dy)) camera.pan(dx);
		else camera.zoomTo(camera.bound - clamp(dy, -160, 160) * 0.0045, p);
		held.dirty();
	};

	const down = (event: PointerEvent) => {
		const [x, y] = local(event);
		if (event.button || (!held.upright && x > camera.view)) return;
		fingers.set(event.pointerId, event);
		const p = along(event);
		grab = {
			kind: 'press',
			from: event,
			at: memory(p),
			zoom: camera.zoom,
			reading: camera.reading(),
			spread: 0,
			trail: [],
			caught: camera.coasting
		};
		camera.stop();
		if (fingers.size === 2) {
			Object.assign(grab, { kind: 'pinch', at: memory(along(middle())), spread: spread() });
		} else if (held.onBar(x, y)) {
			grab.kind = 'bar';
			root.setPointerCapture(event.pointerId);
			scrub(p);
		} else if (event.pointerType === 'mouse') {
			if ((event.target as HTMLElement).closest('.sentence')) grab.kind = 'words';
			else event.preventDefault();
		}
		root.focus({ preventScroll: true });
	};

	const move = (event: PointerEvent) => {
		if (event.pointerType === 'mouse') mouse = event;
		if (!grab) return feel();
		if (!fingers.has(event.pointerId)) return;
		fingers.set(event.pointerId, event);
		if (grab.kind === 'bar') scrub(along(event));
		else if (grab.kind === 'pinch') {
			if (fingers.size < 2) return;
			camera.pin(grab.at, along(middle()), grab.zoom + Math.log2(spread() / grab.spread));
			held.dirty();
		} else if (grab.kind !== 'words') drag(grab, event);
	};

	function drag(grab: Grab, event: PointerEvent) {
		const dx = event.clientX - grab.from.clientX;
		const dy = event.clientY - grab.from.clientY;
		if (grab.kind === 'press') {
			if (Math.hypot(dx, dy) < slop(event)) return;
			grab.kind = held.upright && Math.abs(dx) > Math.abs(dy) * 1.15 ? 'depth' : 'pan';
			// it starts from here, so the picture does not leap by what it took to decide
			grab.from = event;
			grab.at = memory(along(event));
			root.setPointerCapture(event.pointerId);
			held.hover(undefined);
			if (!held.upright) root.style.cursor = 'grabbing';
		}
		const deep = grab.kind === 'depth';
		grab.trail.push({ p: deep ? event.clientX : along(event), at: event.timeStamp });
		while (grab.trail.length > 2 && event.timeStamp - grab.trail[0]!.at > 90) grab.trail.shift();
		if (deep) {
			const across = (event.clientX - grab.from.clientX) / (held.cross * DEPTH);
			camera.pin(grab.at, along(grab.from), camera.restAt(grab.reading + across));
		} else camera.pin(grab.at, along(event));
		held.dirty();
	}

	const up = (event: PointerEvent) => {
		if (!fingers.delete(event.pointerId) || !grab) return;
		// a pinch ends with its last finger
		if (grab.kind === 'pinch' && fingers.size) return;
		const { kind, from, trail, caught } = grab;
		grab = undefined;
		root.style.cursor = '';
		if (kind === 'depth') {
			const thrown = (speed(trail, event) * 150) / (held.cross * DEPTH);
			held.settle(camera.reading() + thrown, along(from));
		} else if (kind === 'pinch' && held.upright) held.settle(camera.reading(), camera.view / 2);
		else if (kind === 'pinch' || kind === 'pan') {
			const fade = event.pointerType === 'mouse' ? 260 : 480;
			camera.release(-speed(trail, event), fade, performance.now());
			held.dirty();
		}
		// to catch a moving picture is not to tap what happens to be under the finger
		if (event.type === 'pointercancel' || caught) return;
		const selects = kind === 'words' && (away(from, event) > 4 || !getSelection()?.isCollapsed);
		if (selects || (kind !== 'press' && kind !== 'words')) return;
		const span = held.hit(...local(event));
		if (span) held.pick(span);
	};

	function scrub(p: number) {
		camera.stop();
		const middle = (p / camera.view) * camera.count;
		camera.jump({ zoom: camera.zoom, t: middle - camera.view / camera.scale / 2 });
		held.dirty();
	}

	on('wheel', wheel, false);
	on('pointerdown', down, false);
	on('pointermove', move);
	on('pointerup', up);
	on('pointercancel', up);
	on('pointerleave', () => {
		mouse = undefined;
		if (!grab) held.hover(undefined);
	});

	// Safari has events of its own for a pinch on a trackpad
	let start = 0;
	const gesture = (kind: string, react: (event: Point & { scale: number }) => void) =>
		root.addEventListener(
			kind,
			(event) => {
				event.preventDefault();
				if (!fingers.size) react(event as unknown as Point & { scale: number });
			},
			{ signal, passive: false }
		);
	gesture('gesturestart', () => (start = camera.zoom));
	gesture('gesturechange', (event) => {
		camera.zoomTo(start + Math.log2(event.scale), along(event));
		held.dirty();
	});
	gesture('gestureend', () => {});
	return { feel, forget: () => (mouse = undefined) };
}

const away = (a: Point, b: Point) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);

/** Pixels per millisecond at the end of a drag, or none when it had come to a stop. */
function speed(trail: Grab['trail'], event: PointerEvent) {
	const [first, last] = [trail[0], trail.at(-1)];
	if (!first || !last || last.at === first.at || event.timeStamp - last.at > 60) return 0;
	return (last.p - first.p) / (last.at - first.at);
}
