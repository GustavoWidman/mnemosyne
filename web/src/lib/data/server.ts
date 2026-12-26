import type { Asked, BankRow, Hello, PassRow, Rows } from './wire.ts';

/** The server turned a request down, and says why. */
export class Refused extends Error {
	constructor(
		readonly status: number,
		message: string
	) {
		super(message);
	}
}

async function ask(path: string, init: RequestInit = {}) {
	const response = await fetch(path, {
		...init,
		signal: init.signal ?? AbortSignal.timeout(30_000)
	});
	if (!response.ok) throw new Refused(response.status, await response.text());
	return response;
}

const post = (path: string, body: unknown) =>
	ask(path, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify(body)
	});

const at = (bank: string) => `/v1/banks/${encodeURIComponent(bank)}`;

export const hello = async (): Promise<Hello> => (await ask('/v1/hello')).json();
export const banks = async (): Promise<BankRow[]> => (await ask('/v1/banks')).json();
/** What `bank` gained since `mark`. */
export const rows = async (bank: string, mark: number): Promise<Rows> =>
	(await ask(`${at(bank)}/rows?after=${mark}`)).json();
export const live = (bank: string, mark: number) => `${at(bank)}/live?after=${mark}`;
/** Drops the summary of a block and what was built on it, for an agent to write again. */
export const forget = (bank: string, block: string) => post(`${at(bank)}/forget`, { block });

export const signIn = (password: string) => post('/auth/login', { password });
export const signOut = () => post('/auth/logout', {});

/** What an app asks for in `query`, the OAuth request it sent someone here with. */
export const asked = async (query: string): Promise<Asked> =>
	(await ask(`/auth/connect${query}`)).json();
/** Answers that app, and returns the address to take the answer to. */
export async function answer(query: string, allow: 'read' | 'write' | null): Promise<string> {
	const ask = Object.fromEntries(new URLSearchParams(query));
	return (await (await post('/auth/connect', { ask, allow })).json()).to;
}
export const passes = async (): Promise<PassRow[]> => (await ask('/auth/passes')).json();
export const endPass = (id: number) => ask(`/auth/passes/${id}`, { method: 'DELETE' });
