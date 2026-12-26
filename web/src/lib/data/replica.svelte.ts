import { Bank, type Change } from './bank.ts';
import { keep, kept } from './keep.ts';
import { Refused, live, rows } from './server.ts';
import type { Rows } from './wire.ts';

/** How long the stream may be down before the page says so. Most breaks heal sooner. */
const PATIENCE = 4000;
/** A phone or a laptop asleep this long has likely lost its stream without hearing of it. */
const ASLEEP = 20_000;
/** How long after a change the browser's copy is written. */
const SETTLED = 2000;

/** One bank as the server has it, kept up to date for as long as it is open. */
export class Replica {
	/** The copy. It changes in place: `mark` says when. */
	bank = $state.raw<Bank>();
	mark = $state(-1);
	/** Whether the server cannot be reached, so the copy may be behind. */
	away = $state(false);
	/** Why the server would not show the bank. */
	refused = $state.raw<Refused>();

	private stream: EventSource | undefined;
	private overdue: number | undefined;
	private retry: number | undefined;
	private saving: number | undefined;
	private beat = Date.now();
	private closed = new AbortController();
	/** Told what a delivery changed, or nothing when the whole bank is another. */
	onchange: ((change?: Change) => void) | undefined;

	/** `keeps` says whether this browser may hold on to a copy of the bank. */
	constructor(
		readonly name: string,
		private keeps: () => boolean
	) {}

	/** Starts, and resolves once there is a bank to show or a reason there is none. */
	async open() {
		const copy = await kept(this.name);
		if (this.closed.signal.aborted) return;
		if (copy) this.replace(copy);
		const followed = this.follow();

		const signal = this.closed.signal;
		addEventListener('online', () => void this.follow(), { signal });
		// a page that was asleep missed its own timers
		const tick = setInterval(() => {
			const slept = Date.now() - this.beat > ASLEEP;
			this.beat = Date.now();
			if (slept) void this.follow();
		}, 5000);
		signal.addEventListener('abort', () => clearInterval(tick));
		if (!copy) await followed;
	}

	close() {
		this.closed.abort();
		this.stream?.close();
		for (const timer of [this.overdue, this.retry, this.saving]) clearTimeout(timer);
	}

	/** Fetches what is missing, compressed, then listens for what comes. */
	private async follow() {
		clearTimeout(this.retry);
		this.stream?.close();
		this.late();
		try {
			const news = await rows(this.name, this.bank?.mark ?? 0);
			const anew = this.bank && !this.bank.follows(news);
			const all = anew ? await rows(this.name, 0) : news;
			if (this.closed.signal.aborted) return;
			if (anew) this.replace(all);
			this.take(all);
		} catch (error) {
			if (this.closed.signal.aborted) return;
			if (error instanceof Refused && error.status < 500) this.refused = error;
			else this.retry = window.setTimeout(() => void this.follow(), 3000);
			return;
		}
		this.listen();
	}

	private listen() {
		this.stream?.close();
		const stream = (this.stream = new EventSource(live(this.name, this.bank!.mark)));
		stream.onopen = () => this.here();
		stream.onmessage = (event) => {
			const news: Rows = JSON.parse(event.data);
			if (this.bank!.follows(news)) this.take(news);
			else void this.follow();
		};
		stream.onerror = () => {
			this.late();
			// the browser gives up for good on an answer that is no stream
			if (stream.readyState === EventSource.CLOSED) {
				clearTimeout(this.retry);
				this.retry = window.setTimeout(() => void this.follow(), 1000);
			}
		};
	}

	private here() {
		clearTimeout(this.overdue);
		this.overdue = undefined;
		this.away = false;
	}
	private late() {
		this.overdue ??= window.setTimeout(() => (this.away = true), PATIENCE);
	}

	private replace(all: Rows) {
		this.bank = new Bank(all);
		this.mark = all.mark;
		this.onchange?.();
	}
	private take(news: Rows) {
		this.here();
		if (!this.bank) this.replace(news);
		else if (news.mark > this.bank.mark) {
			const change = this.bank.apply(news);
			this.mark = news.mark;
			this.onchange?.(change);
		} else return;
		clearTimeout(this.saving);
		this.saving = window.setTimeout(() => {
			if (this.keeps()) void keep(this.bank!.rows());
		}, SETTLED);
	}
}
