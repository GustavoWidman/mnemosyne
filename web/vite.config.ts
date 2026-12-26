import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

/** The server the dev page talks to, such as `mnemosyned --access public --database demo.sqlite`. */
const server = process.env.MNEMOSYNE_URL ?? 'http://127.0.0.1:45732';

export default defineConfig({
	publicDir: 'static',
	server: { proxy: { '/v1': server, '/auth': server } },
	build: {
		outDir: 'build',
		// Every name under this path carries a content hash, so the server caches it for a year.
		assetsDir: '_app/immutable',
		modulePreload: { polyfill: false }
	},
	plugins: [svelte({ compilerOptions: { runes: true } })],
	test: {
		include: ['src/**/*.test.ts'],
		environment: 'node',
		expect: { requireAssertions: true }
	}
});
