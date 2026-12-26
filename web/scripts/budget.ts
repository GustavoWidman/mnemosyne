/**
 * Fails when the page loads more than perf-budget.json allows, in KiB: scripts and styles as gzip
 * sends them, fonts as they are.
 *
 *   bun scripts/budget.ts [build]            (after `bun run build`)
 */
import { readdirSync, readFileSync } from 'node:fs';
import { extname, join, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';

const ROOT = resolve(import.meta.dirname, '..');
const assets = join(resolve(process.argv[2] ?? join(ROOT, 'build')), '_app/immutable');
const budget: Record<string, number> = JSON.parse(
	readFileSync(join(ROOT, 'perf-budget.json'), 'utf8')
);

let over = false;
for (const [kind, limit] of Object.entries(budget)) {
	const files = readdirSync(assets).filter((name) => extname(name) === `.${kind}`);
	if (!files.length) throw new Error(`the build has no .${kind} file`);
	const sizes = files.map((name) => {
		const data = readFileSync(join(assets, name));
		return (kind === 'woff2' ? data : gzipSync(data, { level: 9 })).length / 1024;
	});
	const total = sizes.reduce((sum, size) => sum + size, 0);
	over ||= total > limit;
	console.log(
		`${kind.padEnd(6)} ${total.toFixed(1)} of ${limit} KiB${total > limit ? '  OVER' : ''}`
	);
}
if (over) process.exit(1);
