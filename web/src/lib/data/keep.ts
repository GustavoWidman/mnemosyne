import type { Rows } from './wire.ts';

/**
 * The last rows of each bank, kept by the browser, so a page shows the memory before the server
 * has answered. A browser that keeps nothing only waits a little longer.
 */
const NAME = 'banks';

let opened: Promise<IDBDatabase> | undefined;
const open = () =>
	(opened ??= new Promise((done, fail) => {
		const request = indexedDB.open(NAME, 1);
		request.onupgradeneeded = () => request.result.createObjectStore(NAME);
		request.onsuccess = () => done(request.result);
		request.onerror = () => fail(request.error);
	}));

async function run<T>(mode: IDBTransactionMode, act: (store: IDBObjectStore) => IDBRequest<T>) {
	const request = act((await open()).transaction(NAME, mode).objectStore(NAME));
	return new Promise<T>((done, fail) => {
		request.onsuccess = () => done(request.result);
		request.onerror = () => fail(request.error);
	});
}

const or =
	<T>(fallback: T) =>
	() =>
		fallback;

export const kept = (bank: string): Promise<Rows | undefined> =>
	run('readonly', (store) => store.get(bank)).catch(or(undefined));
export const keep = (rows: Rows): Promise<unknown> =>
	run('readwrite', (store) => store.put(rows, rows.bank)).catch(or(undefined));
/** Drops every copy, for a browser that may not hold on to one. */
export const discard = (): Promise<unknown> =>
	run('readwrite', (store) => store.clear()).catch(or(undefined));
