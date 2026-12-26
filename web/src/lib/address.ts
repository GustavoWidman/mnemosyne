import { name, parse, type Span } from './data/tree.ts';

/** A place in a bank as the address bar holds it: `/default#2336-2343/tcp%20timeout`. */
export type Place = { span: Span | null; query: string };

/** The pages beside the memory, under a path that is no bank's. */
export const ACCESS = '/-/access';
export const CONNECT = '/-/connect';

/** The bank a path names, or none for the page's own choice. */
export const bankOf = (path: string) => decodeURIComponent(path.split('/')[1] ?? '');
export const pathOf = (bank: string) => `/${encodeURIComponent(bank)}`;

export function hashOf({ span, query }: Place) {
	const words = query.trim();
	return `#${span ? name(span) : ''}${words ? `/${encodeURIComponent(words)}` : ''}`;
}
/** Reads what {@link hashOf} wrote. A block past the first `count` memories is none. */
export function placeOf(hash: string, count: number): Place {
	const [ids = '', words = ''] = hash.slice(1).split('/');
	return { span: parse(ids, count), query: decodeURIComponent(words) };
}
