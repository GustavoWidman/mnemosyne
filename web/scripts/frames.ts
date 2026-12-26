/**
 * Prints how long frames take while the picture zooms all the way in and out again, on the
 * layouts of a desktop and a phone, and on a phone a quarter as fast.
 *
 *   bun scripts/frames.ts [url]            (a server with a bank to show, 127.0.0.1:45732)
 */
import { chromium } from '@playwright/test';

const url = process.argv[2] ?? 'http://127.0.0.1:45732/';
const LAYOUTS = [
	{ name: 'desktop', viewport: { width: 1440, height: 900 }, slower: 1 },
	{ name: 'phone', viewport: { width: 390, height: 844 }, slower: 1 },
	{ name: 'phone, 4x slower', viewport: { width: 390, height: 844 }, slower: 4 }
];

const at = (sorted: number[], share: number) =>
	sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * share))]!;
function describe(times: number[]) {
	const sorted = times.toSorted((a, b) => a - b);
	const [median, p99, worst] = [at(sorted, 0.5), at(sorted, 0.99), sorted.at(-1)!];
	return `median ${median.toFixed(1)}  p99 ${p99.toFixed(1)}  worst ${worst.toFixed(1)} ms`;
}

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
for (const { name, viewport, slower } of LAYOUTS) {
	const page = await browser.newPage({ viewport, deviceScaleFactor: 2 });
	const devtools = await page.context().newCDPSession(page);
	await devtools.send('Emulation.setCPUThrottlingRate', { rate: slower });
	await page.goto(url);
	await page.locator('.sentence').first().waitFor();
	const { gaps, long } = await page.evaluate(async () => {
		const picture = document.querySelector('.picture')!;
		const box = picture.getBoundingClientRect();
		const place = { clientX: box.x + box.width * 0.62, clientY: box.y + box.height * 0.6 };
		const frame = () => new Promise<number>(requestAnimationFrame);
		const gaps: number[] = [];
		let long = 0;
		new PerformanceObserver((list) => (long += list.getEntries().length)).observe({
			type: 'longtask'
		});
		let last = await frame();
		for (const deltaY of [-16, 16]) {
			for (let i = 0; i < 150; i++) {
				const event = { ...place, deltaY, bubbles: true, cancelable: true };
				picture.dispatchEvent(new WheelEvent('wheel', event));
				const now = await frame();
				gaps.push(now - last);
				last = now;
			}
		}
		return { gaps, long };
	});
	console.log(`${name.padEnd(18)}${describe(gaps)}, ${long} long tasks`);
	await page.close();
}
await browser.close();
