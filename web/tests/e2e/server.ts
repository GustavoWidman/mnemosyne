/**
 * A mnemosyned of each worker's own over the built page, holding the bank of `scripts/demo.ts`.
 * Anyone may read it, and a token or the password `demo` lets one write.
 */
import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test as base, type Page } from '@playwright/test';
import { demo } from '../../scripts/demo.ts';

const WEB = resolve(import.meta.dirname, '../..');
const MNEMOSYNED = process.env.MNEMOSYNED ?? resolve(WEB, '../target/release/mnemosyned');
const BUILD = process.env.MNEMOSYNE_WEB ?? resolve(WEB, 'build');
export const PASSWORD = 'demo';

const freePort = () =>
	new Promise<number>((done) => {
		const probe = createServer().listen(0, '127.0.0.1', () => {
			const { port } = probe.address() as { port: number };
			probe.close(() => done(port));
		});
	});

export class Server {
	private process: ChildProcess | undefined;

	private constructor(
		private dir: string,
		private port: number,
		private token: string
	) {}

	static async start() {
		const dir = mkdtempSync(join(tmpdir(), 'mnemosyne-e2e-'));
		const lines = execFileSync(MNEMOSYNED, ['token', 'e2e'], { encoding: 'utf8' }).split('\n');
		const [token, entry] = lines.filter((line) => line && !line.endsWith(':'));
		writeFileSync(join(dir, 'tokens'), `${entry}\n`);
		const hash = execFileSync(MNEMOSYNED, ['password-hash'], { input: PASSWORD });
		writeFileSync(join(dir, 'password'), hash);
		const server = new Server(dir, await freePort(), token!);
		await server.up();
		await server.fill('default', demo);
		return server;
	}
	get url() {
		return `http://127.0.0.1:${this.port}`;
	}
	async up() {
		const files = {
			database: 'memory.sqlite',
			'tokens-file': 'tokens',
			'password-hash-file': 'password'
		};
		const args = Object.entries(files).flatMap(([flag, file]) => [
			`--${flag}`,
			join(this.dir, file)
		]);
		const listen = ['--listen', `127.0.0.1:${this.port}`];
		this.process = spawn(MNEMOSYNED, [...listen, '--access', 'public', '--web', BUILD, ...args], {
			stdio: ['ignore', 'ignore', 'inherit']
		});
		for (let tries = 0; ; tries++) {
			const answers = await fetch(`${this.url}/healthz`).then(
				(response) => response.ok,
				() => false
			);
			if (answers) return;
			if (tries > 200) throw new Error(`${MNEMOSYNED} did not start`);
			await new Promise((wake) => setTimeout(wake, 25));
		}
	}
	async down() {
		const stopped = new Promise((done) => this.process?.once('exit', done));
		this.process?.kill();
		await stopped;
	}
	async remove() {
		await this.down();
		rmSync(this.dir, { recursive: true });
	}

	private async send(method: string, path: string, body?: unknown) {
		const response = await fetch(`${this.url}/v1/banks/${path}`, {
			method,
			headers: { authorization: `Bearer ${this.token}`, 'content-type': 'application/json' },
			body: body === undefined ? undefined : JSON.stringify(body)
		});
		if (!response.ok) throw new Error(`${path}: ${await response.text()}`);
	}
	/** Makes the bank `name`, holding `rows` if there are any. */
	async fill(name: string, rows?: unknown) {
		await this.send('PUT', name);
		if (rows) await this.send('POST', `${name}/import`, rows);
	}
	async note(bank: string, text: string) {
		await this.send('POST', `${bank}/notes`, { texts: [text], request: randomUUID() });
	}
}

type Fixtures = {
	/** Opens `path` and waits until there is something to read. */
	open: (path?: string) => Promise<Page>;
	/** A server for this test alone, which it may stop or write to. */
	own: Server;
};
export const test = base.extend<Fixtures, { server: Server }>({
	server: [
		async ({}, use) => {
			const server = await Server.start();
			await use(server);
			await server.remove();
		},
		{ scope: 'worker' }
	],
	own: async ({}, use) => {
		const server = await Server.start();
		await use(server);
		await server.remove();
	},
	open: async ({ page, server }, use) => {
		const errors: string[] = [];
		page.on('pageerror', (error) => errors.push(error.message));
		await use(async (path = '/') => {
			await page.goto(new URL(path, server.url).href);
			await page.locator('.sentence[data-on]').first().waitFor();
			return page;
		});
		if (errors.length) throw new Error(errors.join('\n'));
	}
});
export { expect } from '@playwright/test';
