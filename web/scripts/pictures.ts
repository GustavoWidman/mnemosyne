/**
 * Takes the readme's pictures: a search on a desktop, and three screens of a phone, in light
 * and in dark. They show the made-up memory `demo` serves, and never a real one.
 *
 *   bun scripts/pictures.ts [url]           (writes ../docs)
 */
import { writeFile } from 'node:fs/promises';
import { chromium, type Page } from '@playwright/test';

const url = process.argv[2] ?? 'http://127.0.0.1:45732/';
const docs = new URL('../../docs/', import.meta.url).pathname;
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
