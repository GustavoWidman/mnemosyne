/**
 * A mnemosyned of each worker's own over the built page, holding the bank of `scripts/demo.ts`.
 * Anyone may read it, and a token or the password `demo` lets one write. A {@link Tailnet} is
 * one that a laptop's word lets others in to.
 */
import { execFileSync, spawn, type ChildProcess } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer as createWeb, request, type Server as Web } from 'node:http';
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
		readonly dir: string,
		readonly port: number,
		private token: string,
		private access: string[]
	) {}

	static async start(access = ['--access', 'public']) {
		const dir = mkdtempSync(join(tmpdir(), 'mnemosyne-e2e-'));
		const lines = execFileSync(MNEMOSYNED, ['token', 'e2e'], { encoding: 'utf8' }).split('\n');
		const [token, entry] = lines.filter((line) => line && !line.endsWith(':'));
		writeFileSync(join(dir, 'tokens'), `${entry}\n`);
		const hash = execFileSync(MNEMOSYNED, ['password-hash'], { input: PASSWORD });
		writeFileSync(join(dir, 'password'), hash);
		const server = new Server(dir, await freePort(), token!, access);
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
		this.process = spawn(MNEMOSYNED, [...listen, ...this.access, '--web', BUILD, ...args], {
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

/**
 * A server on a tailnet, by two addresses. Whoever comes by `site` is anyone, and whoever comes by
 * `tailnet` is the laptop.
 */
export class Tailnet {
	private constructor(
		readonly site: string,
		readonly tailnet: string,
		private server: Server,
		private others: { close(): void }[],
		private dir: string
	) {}

	static async start() {
		const ports = [await freePort(), await freePort()];
		const [site, tailnet] = ports.map((port) => `http://127.0.0.1:${port}`) as [string, string];
		const dir = mkdtempSync(join(tmpdir(), 'mnemosyne-tailnet-'));
		const socket = join(dir, 'tailscaled.sock');
		const node = JSON.stringify({ Node: { Name: 'laptop.tail0000.ts.net.' } });
		const tailscaled = createWeb((_, response) => response.end(node)).listen(socket);
		const server = await Server.start([
			...['--access', 'tailnet-or-password', '--tailscale-socket', socket],
			...['--proxy', '127.0.0.1', '--public-url', site, '--tailnet-url', tailnet]
		]);
		const proxies = ['203.0.113.7', '100.64.0.1'].map((caller, i) =>
			proxy(caller, server.port).listen(ports[i], '127.0.0.1')
		);
		return new Tailnet(site, tailnet, server, [tailscaled, ...proxies], dir);
	}
	async remove() {
		await this.server.remove();
		for (const other of this.others) other.close();
		rmSync(this.dir, { recursive: true });
	}
}
/** What stands in front of the server at `port` and says that `caller` calls. */
const proxy = (caller: string, port: number): Web =>
	createWeb((incoming, outgoing) => {
		const { method, url: path } = incoming;
		const headers = { ...incoming.headers, 'x-forwarded-for': caller };
		const passed = request({ host: '127.0.0.1', port, method, path, headers }, (answer) => {
			outgoing.writeHead(answer.statusCode!, answer.headers);
			answer.pipe(outgoing);
		});
		passed.on('error', () => outgoing.destroy());
		outgoing.on('close', () => passed.destroy());
		incoming.pipe(passed);
	});

type Fixtures = {
	/** Opens `path` and waits until there is something to read. */
	open: (path?: string) => Promise<Page>;
	/** A server for this test alone, which it may stop or write to. */
	own: Server;
	tailnet: Tailnet;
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
	tailnet: async ({}, use) => {
		const tailnet = await Tailnet.start();
		await use(tailnet);
		await tailnet.remove();
	},
	open: async ({ page, server }, use) => {
		const errors: string[] = [];
		page.on('pageerror', (error) => errors.push(error.message));
		page.on('console', (said) => {
			if (said.type() === 'error' && said.text().includes('Content Security Policy'))
				errors.push(said.text());
		});
		await use(async (path = '/') => {
			await page.goto(new URL(path, server.url).href);
			await page.locator('.sentence[data-on]').first().waitFor();
			return page;
		});
		if (errors.length) throw new Error(errors.join('\n'));
	}
});
export { expect } from '@playwright/test';
