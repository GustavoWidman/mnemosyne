/**
 * Draws the mnemosyne mark and renders every icon file from it.
 *
 *   bun scripts/icons.ts            (from web/)
 *
 * The mark is the tree as the dashboard draws it: one block over two over four, in the colours their
 * sizes have there. Rasterizing goes through Chromium; set CHROMIUM to a browser binary when the
 * one Playwright manages is not installed.
 */
import { mkdir, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { chromium } from '@playwright/test';

const root = resolve(import.meta.dirname, '..');
const GROUND = '#14150f';

/** The colour of each row, from the one large block down. */
const ROWS = ['#b98d4b', '#a3a243', '#62b45c'];

/** The tile, with the mark across `size` of it. */
function icon({ corner, size }: { corner: number; size: number }) {
	const side = 512 * size;
	const start = (512 - side) / 2;
	const gap = side * 0.07;
	const height = (side - gap * (ROWS.length - 1)) / ROWS.length;
	const n = (v: number) => +v.toFixed(1);
	const blocks = ROWS.flatMap((colour, row) => {
		const count = 2 ** row;
		const width = (side - gap * (count - 1)) / count;
		return Array.from({ length: count }, (_, i) => {
			const [x, y] = [start + i * (width + gap), start + row * (height + gap)];
			return `<rect x="${n(x)}" y="${n(y)}" width="${n(width)}" height="${n(height)}" rx="${n(side * 0.035)}" fill="${colour}"/>`;
		});
	});
	return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><rect width="512" height="512" rx="${corner}" fill="${GROUND}"/>${blocks.join('')}</svg>\n`;
}

const ROUNDED = 112;
const svgs = {
	'static/favicon.svg': icon({ corner: ROUNDED, size: 0.66 })
};
const pngs: Record<string, { px: number; svg: string }> = {
	'static/icons/icon-192.png': { px: 192, svg: icon({ corner: ROUNDED, size: 0.54 }) },
	'static/icons/icon-512.png': { px: 512, svg: icon({ corner: ROUNDED, size: 0.54 }) },
	// full bleed, the mark inside the central circle that every mask keeps
	'static/icons/icon-maskable-512.png': { px: 512, svg: icon({ corner: 0, size: 0.46 }) },
	// iOS rounds the corners itself and fills transparency with black
	'static/apple-touch-icon.png': { px: 180, svg: icon({ corner: 0, size: 0.52 }) }
};

for (const [path, svg] of Object.entries(svgs)) await writeFile(resolve(root, path), svg);

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
const page = await browser.newPage({ deviceScaleFactor: 1 });
for (const [path, { px, svg }] of Object.entries(pngs)) {
	await page.setViewportSize({ width: px, height: px });
	await page.setContent(
		`<style>*{margin:0}body{background:transparent}svg{display:block;width:${px}px;height:${px}px}</style>${svg}`
	);
	const out = resolve(root, path);
	await mkdir(dirname(out), { recursive: true });
	await page.screenshot({ path: out, omitBackground: true });
	console.log(`${path} ${px}px`);
}
await browser.close();
