import { hashOf, placeOf } from './address.ts';
import type { Bank } from './data/bank.ts';
import type { Replica } from './data/replica.svelte.ts';
import { asks, find, parse } from './data/search.ts';
import { cover, levelOf, same, type Span } from './data/tree.ts';
import type { Place as Camera } from './strata/camera.ts';
import type { Lit } from './strata/frame.ts';
import { stands, type Strata, type View } from './strata/strata.ts';

/** What a history entry keeps besides its address: where the camera stood. */
type Stood = { camera: Camera } | null;

const LISTS = 'now';
/** A window at least this wide has the list of what an agent reads open to begin with. */
const ROOMY = 1100;

/** Everything one looks at on a bank: the picture, a search, a list, the line picked last. */
export class Desk {
	replica = $state.raw<Replica>();
	strata = $state.raw<Strata>();
	view = $state.raw<View>({
		...{ level: 0, top: { lo: 0, size: 1 }, atWhole: true, atFinest: false },
		upright: stands(innerWidth, innerHeight)
	});
	/** The block under the pointer or, without one, the last one picked. */
	active = $state.raw<Span>({ lo: 0, size: 1 });
	cursor = $state.raw<Span>({ lo: 0, size: 1 });

	query = $state('');
	/** Whether the search field has the keyboard. */
	typing = $state(false);
	/** The hit last gone to. */
	hit = $state.raw<Span>();
	/** Whether what an agent reads now is listed. */
	now = $state(false);
	/** Whether the hits cover the picture, where they cannot stand beside it. */
	covers = $state(false);

	readonly search = $derived(parse(this.query));
	readonly asks = $derived(asks(this.search));
	readonly found = $derived.by(() => (this.bank && this.asks ? find(this.bank, this.search) : []));
	/** The memories found, newest first: the latest decision is usually the one that holds. */
	readonly hits = $derived((this.found[0] ?? []).toReversed().map((lo) => ({ lo, size: 1 })));
	readonly at = $derived(this.hits.findIndex((span) => same(span, this.hit ?? null)));
	/** What an agent reads when it wakes. */
	readonly wake = $derived.by(() => {
		const { bank } = this;
		return bank ? bank.readable(cover(bank.count, bank.knobs.wake_lines)) : [];
	});
	readonly lit = $derived.by((): Lit | undefined => {
		if (this.asks) return { kind: 'hit', rows: this.found };
		if (!this.now || !this.bank) return undefined;
		const rows: number[][] = Array.from({ length: this.bank.levels }, () => []);
		for (const span of this.wake) rows[levelOf(span)]!.push(span.lo / span.size);
		return { kind: 'wake', rows };
	});
	readonly pane = $derived.by((): 'hits' | 'now' | 'facets' | undefined => {
		const { upright } = this.view;
		if (this.asks) return !upright || this.covers ? 'hits' : undefined;
		if (upright && this.typing) return 'facets';
		return this.now ? 'now' : undefined;
	});

	private saving = 0;

	constructor() {
		const kept = localStorage.getItem(LISTS);
		this.now = !this.view.upright && (kept ? kept === 'open' : innerWidth >= ROOMY);
	}

	/** The bank, for whatever has to be worked out again when a row comes. */
	get bank(): Bank | undefined {
		return this.replica && this.replica.mark >= 0 ? this.replica.bank : undefined;
	}

	/** Shows another bank. */
	take(replica: Replica | undefined) {
		this.replica?.close();
		this.replica = replica;
		if (!replica) return;
		replica.onchange = (change) => {
			if (change && this.strata) this.strata.arrive(change);
			else this.show();
			this.cursor = this.strata?.cursor ?? this.cursor;
		};
		this.show();
	}
	private show() {
		const { bank, strata } = this;
		if (!bank?.count || !strata) return;
		strata.show(bank);
		this.land();
	}
	/** Gives it the picture, once there is one. */
	hold(strata: Strata | undefined) {
		this.strata = strata;
		if (strata) this.land();
	}

	/** Goes where the address says. */
	land(state: Stood = history.state) {
		const { bank, strata } = this;
		if (!bank || !strata) return;
		const { span, query } = placeOf(location.hash, bank.count);
		this.query = query;
		this.covers = false;
		this.pointAt(span ?? bank.newest);
		this.hit = span?.size === 1 && query ? span : undefined;
		if (state?.camera) strata.restore(state.camera);
		else if (span) strata.reveal(span, 0);
	}
	private pointAt(span: Span) {
		this.cursor = span;
		this.strata?.setCursor(span);
	}
	/** Keeps where the camera stands with the entry, once it has come to rest. */
	stand() {
		clearTimeout(this.saving);
		this.saving = window.setTimeout(() => {
			if (this.strata) history.replaceState({ camera: this.strata.camera.place }, '');
		}, 250);
	}
	private address(span: Span) {
		return hashOf({ span, query: this.asks ? this.query : '' });
	}
	/** Picks `span` and moves to it. Going back returns to where one stood, unless it is a step. */
	visit(span: Span, move: (strata: Strata) => void, step = false) {
		const { strata } = this;
		if (!strata) return;
		clearTimeout(this.saving);
		if (step || same(span, this.cursor)) {
			history.replaceState(history.state, '', this.address(span));
		} else {
			history.replaceState({ camera: strata.camera.place }, '');
			history.pushState(null, '', this.address(span));
		}
		this.pointAt(span);
		move(strata);
		this.stand();
	}

	/** A block of the picture was picked. */
	pick(span: Span, by: 'pointer' | 'key') {
		if (by === 'key') this.visit(span, (strata) => strata.reveal(span), true);
		else if (this.view.upright && levelOf(span) !== this.view.level) {
			this.visit(span, (strata) => strata.reveal(span, 240));
		} else this.visit(span, (strata) => strata.frame(span));
	}
	/** A line of a list was picked. */
	pickLine(span: Span) {
		this.visit(span, (strata) => strata.reveal(span, 240));
		if (this.view.upright) this.now = this.covers = false;
		if (this.asks) this.hit = span;
	}
	/** Goes to a hit, counted from the newest and around the ends. */
	goTo(i: number, ms = 110) {
		const span = this.hits.at(i % this.hits.length);
		if (!span) return;
		this.hit = span;
		this.visit(span, (strata) => strata.reveal(span, ms), true);
	}
	older(ms?: number) {
		this.goTo(this.at + 1, ms);
	}
	newer(ms?: number) {
		this.goTo(Math.max(this.at, 0) - (this.at < 0 ? 0 : 1), ms);
	}

	/** The query was edited. */
	typed() {
		this.hit = undefined;
		this.covers = true;
	}
	clear() {
		this.query = '';
		this.hit = undefined;
		this.covers = false;
		history.replaceState(history.state, '', this.address(this.cursor));
	}
	/** Adds a term to the search, or takes it out again. */
	filter(term: string) {
		const query = this.query.trim();
		const has = ` ${query.toLowerCase()} `.includes(` ${term} `);
		const at = query.toLowerCase().indexOf(term);
		const without = `${query.slice(0, at)}${query.slice(at + term.length)}`;
		this.query = has ? without.replace(/\s+/g, ' ').trim() : `${query} ${term} `.trimStart();
		this.typed();
	}
	toggleNow() {
		const opens = this.pane !== 'now';
		if (this.asks) this.clear();
		this.now = opens;
		if (!this.view.upright) localStorage.setItem(LISTS, opens ? 'open' : 'closed');
	}
}
