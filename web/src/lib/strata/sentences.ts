import type { Span } from '#lib/data/tree.ts';
import { name } from '#lib/data/tree.ts';
import { PENDING, label, when, write, writer } from '#lib/ui/text.ts';
import { AXIS, topmost, type Frame } from './frame.ts';
import { mix } from './ink.ts';
import { COLUMN_TYPE, WORDS, clamp, column, spines, type, type Type } from './layout.ts';

/** How long a sentence takes to fade, as the stylesheet has it, and a little more. */
const FADE = 130;
/** Space between the edge of a block in the upright picture and its text. */
const PAD = 13;

/** `column`: the ids under the text. `row`: beside it. `bare`: no room for them. */
type Mode = 'column' | 'row' | 'bare';
/** Where a sentence goes and how it is set. */
type Spot = { left: number; top: number; width: number; lines: number; mode: Mode; type: Type };

type Sentence = {
	el: HTMLElement;
	ids: HTMLElement;
	body: HTMLElement;
	/** Whether its block has room for it, and when it last lost it. */
	on: boolean;
	lost: number;
	/** The frame that last had its block in view. */
	seen: number;
	/** What the element shows, so that it is only touched when that changes. */
	shape: string;
	words: string | undefined;
	height: number;
	cut: number;
};

/**
 * The words in the picture. They are elements so that they are crisp, can be selected and are
 * there for a screen reader, and a frame only moves them.
 */
export class Sentences {
	private open = new Map<string, Sentence>();

	constructor(
		private readonly layer: HTMLElement,
		private readonly snap: (v: number) => number
	) {}

	clear() {
		this.layer.replaceChildren();
		this.open.clear();
	}
	/** Has the sentence of each of `spans` read anew. */
	stale(spans: Span[]) {
		for (const span of spans) {
			const sentence = this.open.get(name(span));
			if (sentence) sentence.words = undefined;
		}
	}

	/** Puts every sentence where `frame` has its block. True while one is still fading. */
	lay(frame: Frame) {
		const { bank, scale, t, bands, upright, now } = frame;
		const words = frame.words.join(' ');
		const fresh: Sentence[] = [];
		const laid: { sentence: Sentence; spot: Spot; end: number }[] = [];
		for (let level = 0; level < bank.levels; level++) {
			const size = 2 ** level;
			const width = scale * size;
			if (width < (upright ? 22 : WORDS - 8)) continue;
			const first = Math.max(0, Math.floor(t / size));
			const last = Math.min(
				Math.floor(bank.count / size) - 1,
				Math.floor((t + frame.length / scale) / size)
			);
			for (let i = first; i <= last; i++) {
				const span = { lo: i * size, size };
				const a = (span.lo - t) * scale;
				const c = topmost(span, bank.count) ? reach(frame) : bands.start[level]!;
				const d = bands.start[level]! + bands.size[level]!;
				let sentence = this.open.get(name(span));
				// it takes a little more room to appear than to stay, so an edge does not blink
				const slack = sentence?.on ? 1 : 0;
				const room = upright ? d - c > 96 - slack * 12 : width > WORDS - slack * 6 && d - c > 20;
				if (!room && !sentence) continue;
				if (!sentence) {
					sentence = this.make(name(span));
					fresh.push(sentence);
				}
				if (room !== sentence.on) {
					sentence.on = room;
					sentence.lost = now;
				}
				sentence.seen = now;
				if (sentence.words !== words) this.write(sentence, frame, span, words);
				const spot = upright
					? this.under(frame, level, a, a + width, c)
					: this.along(frame, level, a, width, c, d);
				this.set(sentence, frame, span, spot);
				if (upright) this.cut(sentence, spot.width, d - c);
				laid.push({ sentence, spot, end: a + width });
			}
		}
		if (upright) this.measure();
		for (const { sentence, spot, end } of laid) {
			const top = upright ? stay(spot.top, end, sentence.height) : spot.top;
			sentence.el.style.transform = `translate(${this.snap(spot.left)}px, ${this.snap(top)}px)`;
		}
		return this.fade(fresh, now);
	}

	/** The spot in the upright picture: one column. {@link stay} says how far down its text is. */
	private under(frame: Frame, level: number, a: number, b: number, c: number) {
		const { line } = COLUMN_TYPE;
		const full = Math.floor((b - a - 12 - (level ? 17 : 34)) / line);
		return {
			left: c + PAD,
			top: a,
			width: column(frame.cross, frame.bank.levels) - PAD * 2,
			lines: Math.max(1, full),
			mode: full < 1 ? 'bare' : 'column',
			type: COLUMN_TYPE
		} satisfies Spot;
	}

	/** The spot in the wide picture: in what is in view of the block, as one row once that fits. */
	private along(frame: Frame, level: number, a: number, width: number, c: number, d: number): Spot {
		const face = type(level, width, frame.cross > 900);
		const seen = Math.min(a + width, frame.view) - Math.max(a, 0);
		const outer = Math.min(width, Math.max(seen, clamp(width * 0.62, Math.min(width, 150), 300)));
		const inner = outer - 20;
		const height = d - c - 2;
		const left = Math.max(a, Math.min(0, a + width - outer)) + 9;
		if (outer >= 620) {
			const top = c + AXIS + clamp((height - face.line) / 2, 3, 6);
			const lines = clamp(Math.floor((height - 5) / face.line), 1, 40);
			return { left, top, width: Math.floor(inner / 8) * 8, lines, mode: 'row', type: face };
		}
		// widths go in steps, so words do not crawl from line to line while the picture zooms
		const stepped = Math.floor(1.07 ** Math.floor(Math.log(inner) / Math.log(1.07)));
		const ids = level === 0 && stepped > 150 && stepped < 400 ? 34 : 17;
		const lines = Math.floor((height - 10 - ids) / face.line);
		return {
			left,
			top: c + AXIS + 6,
			width: stepped,
			lines: clamp(lines < 1 ? Math.floor((height - 6) / face.line) : lines, 1, 40),
			mode: lines < 1 ? 'bare' : 'column',
			type: face
		};
	}

	private make(key: string): Sentence {
		const el = document.createElement('div');
		const body = document.createElement('p');
		const ids = document.createElement('span');
		el.className = 'sentence';
		ids.className = 'ids';
		el.append(body, ids);
		this.layer.append(el);
		const sentence: Sentence = {
			...{ el, ids, body, on: false, lost: 0, seen: 0 },
			...{ shape: '', words: undefined, height: 0, cut: 0 }
		};
		this.open.set(key, sentence);
		return sentence;
	}

	private write(sentence: Sentence, { bank, words }: Frame, span: Span, joined: string) {
		const line = bank.line(span);
		sentence.words = joined;
		sentence.shape = '';
		sentence.el.toggleAttribute('data-pending', !line);
		write(sentence.body, line?.text ?? PENDING, words);
	}

	private set(sentence: Sentence, frame: Frame, span: Span, { width, lines, mode, type }: Spot) {
		const shape = `${mode} ${width} ${lines} ${type.size} ${type.line} ${type.stretch}`;
		if (shape === sentence.shape) return;
		sentence.shape = shape;
		sentence.height = 0;
		const { el, body, ids } = sentence;
		el.dataset.mode = mode;
		el.style.width = `${width}px`;
		el.style.fontSize = `${type.size}px`;
		el.style.lineHeight = `${type.line}px`;
		el.style.fontStretch = `${type.stretch}%`;
		body.style.webkitLineClamp = String(lines);
		ids.textContent = facts(frame, span, mode === 'row' ? 0 : width);
	}

	/** The finer column slides over this one: its text ends at the edge that one has reached. */
	private cut(sentence: Sentence, width: number, room: number) {
		const cut = Math.max(0, Math.ceil(width + PAD - (room - 2)));
		if (cut === sentence.cut) return;
		sentence.cut = cut;
		sentence.el.style.clipPath = cut ? `inset(0 ${cut}px 0 0)` : '';
	}
	/** Reads the heights the new shapes came to, all in one pass. */
	private measure() {
		for (const sentence of this.open.values()) sentence.height ||= sentence.el.offsetHeight + 8;
	}

	private fade(fresh: Sentence[], now: number) {
		// the browser takes in that the new ones start unseen, once, and then they fade in together
		if (fresh.length) void this.layer.offsetWidth;
		let fading = false;
		for (const [key, sentence] of this.open) {
			const { el, on, lost, seen } = sentence;
			if (el.hasAttribute('data-on') !== on) el.toggleAttribute('data-on', on);
			if (seen === now && (on || now - lost <= FADE)) {
				fading ||= !on;
				continue;
			}
			el.remove();
			this.open.delete(key);
		}
		return fading;
	}
}

/**
 * Where text of `height` goes in an upright block from `a` to `b`: at its top, or as far down as it
 * takes to stay in view. It needs the height the text came to, or it ends outside its block.
 */
const stay = (a: number, b: number, height: number) => Math.max(a, Math.min(0, b - height - 4)) + 6;

/** Where a block with none above it starts: at the edge, or beside the seams when upright. */
function reach({ upright, reading, bank }: Frame) {
	if (!upright) return 0;
	const fine = Math.floor(reading);
	const coarse = Math.min(bank.levels - 1, fine + 1);
	return mix(spines(fine, bank.levels), spines(coarse, bank.levels), reading - fine);
}

/** The ids of a block, then as much of when and by whom as `width` has room for. */
function facts({ bank }: Frame, span: Span, width: number) {
	const id = label(span);
	if (width < (span.size === 1 ? 150 : 230)) return id;
	const dated = `${id}  ${when(bank, span)}`;
	if (span.size > 1) return dated;
	const by = writer(bank.writer(span.lo));
	return by ? `${dated}${width < 400 ? '\n' : '  '}${by}` : dated;
}
