import type { Page } from '@playwright/test';
import { demo } from '../../scripts/demo.ts';
import { expect, test } from './server.ts';

const NEWEST = demo.memories.at(-1)!;
const sentence = (page: Page, ids: string) =>
	page.locator('.sentence[data-on]', { has: page.getByText(new RegExp(`^#${ids}(\\s|$)`)) });
const cap = (page: Page) => page.getByRole('button', { name: /^up to/ });
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

test('it opens on the newest memories, under the summary they are part of', async ({ open }) => {
	const page = await open();
	await expect(sentence(page, `${NEWEST[0]}`)).toContainText(NEWEST[4]);
	await expect(button(page, 'zoom in')).toBeDisabled();
	await expect(cap(page)).toBeVisible();
	const wide = await page.evaluate(() => document.documentElement.scrollWidth);
	expect(wide).toBe(390);
});

test('the summary at the top goes up a size, and a block opens the one under it', async ({
	open
}) => {
	const page = await open('/#512');
	await expect(sentence(page, '512')).toBeInViewport();
	const up = (await cap(page).getAttribute('aria-label'))!.match(/[\d-]+/)![0];
	await cap(page).tap();
	await expect(sentence(page, up)).toBeVisible();
	await sentence(page, up).tap();
	await expect(sentence(page, up.split('-')[0]!)).toBeVisible();
});

test('zooming out reaches the whole log', async ({ open }) => {
	const page = await open();
	for (let i = 0; i < 12 && (await button(page, 'zoom out').isEnabled()); i++) {
		await button(page, 'zoom out').tap();
		await page.waitForTimeout(260);
	}
	await expect(button(page, 'zoom out')).toBeDisabled();
	await expect(sentence(page, '0-1023')).toBeInViewport();
	await expect(sentence(page, '1024-2047')).toBeInViewport();
});

test('a hit in the list leads to its place in the picture', async ({ open }) => {
	const page = await open();
	const hits = demo.memories.filter((memory) => /postgres/i.test(memory[4]));
	await page.getByRole('textbox', { name: 'search' }).tap();
	await expect(page.getByRole('heading', { name: 'projects' })).toBeVisible();
	await page.keyboard.type('postgres');
	await page.getByRole('complementary').locator('li').nth(1).tap();
	await expect(page.getByRole('complementary')).toHaveCount(0);
	await expect(sentence(page, `${hits.at(-2)![0]}`)).toBeInViewport();
	await button(page, 'older hit').tap();
	await expect(sentence(page, `${hits.at(-3)![0]}`)).toBeInViewport();
});

test('what an agent reads now opens over the picture', async ({ open }) => {
	const page = await open();
	await button(page, 'now').tap();
	const lines = page.getByRole('complementary').locator('li');
	await expect(lines).toHaveCount(demo.knobs.wake_lines);
	await expect(lines.last()).toBeInViewport();
	await button(page, 'close').tap();
	await expect(lines).toHaveCount(0);
});

test('the words of a block end inside it, also while its top is out of view', async ({
	page,
	own
}) => {
	await own.fill('long');
	for (let i = 0; i < 8; i++)
		await own.note('long', `${i} ${'a memory with much to say '.repeat(10)}`);
	await page.goto(`${own.url}/long`);
	await expect(sentence(page, '7')).toBeInViewport();
	const boxes = await Promise.all(
		['4', '5', '6', '7'].map(async (id) => (await sentence(page, id).boundingBox())!)
	);
	expect(boxes[0]!.y).toBeLessThan(0);
	for (let i = 1; i < boxes.length; i++) {
		const above = boxes[i - 1]!;
		expect(boxes[i]!.y - above.y - above.height).toBeGreaterThan(10);
	}
});
