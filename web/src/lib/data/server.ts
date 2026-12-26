import type { BankRow, Hello, Rows } from './wire.ts';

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
