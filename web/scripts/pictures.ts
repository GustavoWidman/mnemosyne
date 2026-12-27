/**
 * Takes the readme's pictures: a search on a desktop, and three screens of a phone, in light
 * and in dark, and the card a link to the repository unfolds to. They show the made-up memory
 * `demo` serves, and never a real one.
 *
 *   bun scripts/pictures.ts [url]           (writes ../docs)
 */
import { readFile, writeFile } from 'node:fs/promises';
import { chromium, type Page } from '@playwright/test';

const url = process.argv[2] ?? 'http://127.0.0.1:45732/';
const docs = new URL('../../docs/', import.meta.url).pathname;
const web = new URL('../', import.meta.url).pathname;
const place = { timezoneId: 'America/Sao_Paulo', locale: 'en-US' };

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });

/** Waits until the picture holds still and its sentences are in. */
async function settled(page: Page) {
	await page.locator('.sentence').first().waitFor();
	await page.waitForTimeout(1000);
}

/** The screens beside each other, with round corners, as `docs/<name>.webp`. */
async function save(name: string, screens: Buffer[], width: number, radius: number, line: string) {
	const gap = 28;
	const total = screens.length * width + (screens.length - 1) * gap;
	const page = await browser.newPage({
		viewport: { width: total, height: 100 },
		deviceScaleFactor: 1.5
	});
	const style = `width:${width}px;box-sizing:border-box;border:1px solid ${line};border-radius:${radius}px`;
	const images = screens.map(
		(png) => `<img style="${style}" src="data:image/png;base64,${png.toString('base64')}">`
	);
	await page.setContent(
		`<body style="margin:0;background:none;display:flex;align-items:start;gap:${gap}px">${images.join('')}`
	);
	await page.evaluate(() => Promise.all([...document.images].map((image) => image.decode())));
	const png = await page.screenshot({ fullPage: true, omitBackground: true });
	const webp = await page.evaluate(
		async (data) => {
			const image = new Image();
			image.src = data;
			await image.decode();
			const canvas = document.createElement('canvas');
			canvas.width = image.width;
			canvas.height = image.height;
			canvas.getContext('2d')!.drawImage(image, 0, 0);
			return canvas.toDataURL('image/webp', 0.92).split(',')[1]!;
		},
		`data:image/png;base64,${png.toString('base64')}`
	);
	await writeFile(`${docs}${name}.webp`, Buffer.from(webp, 'base64'));
	await page.close();
}

/** The mark, the name and what it is, over the summaries from edge to edge, as the png GitHub takes. */
async function card() {
	const width = 1280;
	// where the log begins in the window, right of the sizes and below the dates
	const [left, top] = [44, 76];
	const wide = await browser.newPage({
		...place,
		colorScheme: 'dark',
		viewport: { width, height: 620 },
		deviceScaleFactor: 3
	});
	await wide.goto(url);
	await settled(wide);
	// the list of what agents read now would take a third of the picture
	await wide.getByRole('button', { name: 'now', exact: true }).click();
	await settled(wide);
	const shot = (await wide.screenshot()).toString('base64');
	await wide.close();

	const files = `${web}node_modules/@fontsource-variable/instrument-sans/files/`;
	const font = await readFile(`${files}instrument-sans-latin-wght-normal.woff2`, 'base64');
	const icon = await readFile(`${web}static/favicon.svg`, 'utf8');
	const mark = icon
		.replace('viewBox="0 0 512 512"', 'viewBox="87 87 338 338"')
		.replace(/<rect width="512"[^>]*>/, '');
	const scale = width / (width - left);
	const page = await browser.newPage({ viewport: { width, height: 640 } });
	await page.setContent(`<style>
		@font-face { font-family: sans; font-weight: 400 700; src: url(data:font/woff2;base64,${font}) }
		body { margin: 0; height: 640px; overflow: hidden; background: #0e0f0c; color: #f0f1ea; font: 38px sans }
		header { display: flex; align-items: center; gap: 30px; padding: 44px 56px 0 }
		svg { width: 84px } b { font-size: 92px; line-height: 92px; letter-spacing: -.035em }
		p { margin: 18px 56px 0; line-height: 46px; color: #a9aa9f }
		div { position: absolute; inset: 222px 0 0; overflow: hidden }
		img { position: absolute; left: ${-left * scale}px; top: ${-top * scale}px; width: ${width * scale}px }
		</style>
		<header>${mark}<b>mnemosyne</b></header>
		<p>one memory for every agent on every machine.</p>
		<div><img src="data:image/png;base64,${shot}"></div>`);
	await page.evaluate(async () => {
		await Promise.all([...document.images].map((image) => image.decode()));
		await document.fonts.ready;
	});
	await page.screenshot({ path: `${docs}social.png` });
	await page.close();
}

await card();
for (const colorScheme of ['light', 'dark'] as const) {
	const line = colorScheme === 'light' ? '#0002' : '#fff3';

	const desktop = await browser.newContext({
		...place,
		colorScheme,
		viewport: { width: 1360, height: 850 },
		deviceScaleFactor: 2
	});
	const wide = await desktop.newPage();
	await wide.goto(url);
	await settled(wide);
	await wide.keyboard.press('/');
	await wide.keyboard.type('deploy');
	await settled(wide);
	await save(`dashboard-${colorScheme}`, [await wide.screenshot()], 1360, 12, line);
	await desktop.close();

	const phone = await browser.newContext({
		...place,
		colorScheme,
		viewport: { width: 390, height: 780 },
		deviceScaleFactor: 3,
		isMobile: true,
		hasTouch: true
	});
	const page = await phone.newPage();
	await page.goto(url);
	await settled(page);
	const screens = [await page.screenshot()];
	await page.goto(new URL('default#2304-2319', url).href);
	await page.reload();
	await settled(page);
	screens.push(await page.screenshot());
	await page.getByPlaceholder('search').tap();
	await page.keyboard.type('postgres');
	await settled(page);
	screens.push(await page.screenshot());
	await save(`phone-${colorScheme}`, screens, 390, 28, line);
	await phone.close();
}
await browser.close();
