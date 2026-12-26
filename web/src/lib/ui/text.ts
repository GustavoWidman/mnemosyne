import type { Bank, Origin } from '#lib/data/bank.ts';
import { end, name, type Span } from '#lib/data/tree.ts';

const MONTHS = 'jan feb mar apr may jun jul aug sep oct nov dec'.split(' ');
const THIS_YEAR = String(new Date().getFullYear());

/** `2026-12-01` as `1 dec`, with the year when it is another one. */
export function day(date: string) {
	const [year, month, day] = date.split('-');
	const short = `${Number(day)} ${MONTHS[Number(month) - 1]}`;
	return year === THIS_YEAR ? short : `${short} ${year}`;
}
/** A time in unix milliseconds as `14:05`, here. */
export function clock(at: number) {
	const time = new Date(at);
	return [time.getHours(), time.getMinutes()].map((n) => String(n).padStart(2, '0')).join(':');
}
/** The same with its day before it: `1 dec 14:05`. */
export function moment(at: number) {
	const time = new Date(at);
	const date = [time.getFullYear(), time.getMonth() + 1, time.getDate()].join('-');
	return `${day(date)} ${clock(at)}`;
}

/** When the memories of `span` were written: `1 dec 14:05`, `1 dec 14:05–16:20`, `1–4 dec`. */
export function when(bank: Bank, span: Span) {
	const [first, last] = [span.lo, Math.min(bank.count, end(span)) - 1];
	const [from, to] = [day(bank.date(first)), day(bank.date(last))];
	const [a, b] = [bank.at(first), bank.at(last)];
	if (from !== to) {
		const [start, month] = from.split(' ');
		return `${to.endsWith(` ${month}`) ? start : from}–${to}`;
	}
	if (a === null || b === null) return from;
	const [start, stop] = [clock(a), clock(b)];
	return start === stop ? `${from} ${start}` : `${from} ${start}–${stop}`;
}

/** Who wrote a line, by the parts that are known. */
export const writer = (origin: Origin) =>
	[origin.node, origin.agent, origin.project].filter(Boolean).join(' · ');

export const label = (span: Span) => `#${name(span)}`;
export const count = (n: number) => n.toLocaleString('en');

/** What stands in for a summary nobody has written. */
export const PENDING = 'no summary yet';

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** Sets the content of `el` to `text`, with every occurrence of a word marked. */
export function write(el: HTMLElement, text: string, words: string[]) {
	if (!words.length) {
		el.textContent = text;
		return;
	}
	const pattern = new RegExp(`(${words.map(escape).join('|')})`, 'gi');
	const parts = text.split(pattern).map((part, i) => {
		if (i % 2 === 0) return part;
		const mark = document.createElement('mark');
		mark.textContent = part;
		return mark;
	});
	el.replaceChildren(...parts);
}
/** {@link write} for a Svelte `{@attach}`. */
export const marked = (text: string, words: string[]) => (el: HTMLElement) =>
	write(el, text, words);
