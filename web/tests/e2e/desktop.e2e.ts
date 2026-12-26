import type { Page } from '@playwright/test';
import { demo } from '../../scripts/demo.ts';
import { PASSWORD, expect, test } from './server.ts';

const COUNT = demo.memories.length;
const NEWEST = demo.memories.at(-1)![4];
const holding = (word: string) =>
	demo.memories.filter((memory) => memory[4].toLowerCase().includes(word));

const picture = (page: Page) => page.getByRole('application', { name: 'all memories' });
const reader = (page: Page) => page.getByRole('region', { name: 'line' });
const pane = (page: Page) => page.getByRole('complementary');
const search = (page: Page) => page.getByRole('textbox', { name: 'search' });
/** The sentence of a block, as the picture shows it. */
const sentence = (page: Page, ids: string) =>
	page.locator('.sentence[data-on]', { has: page.getByText(new RegExp(`^#${ids}(\\s|$)`)) });

test('it opens on the whole log, beside what an agent reads now', async ({ open }) => {
	const page = await open();
	await expect(sentence(page, '0-2047')).toBeVisible();
	await expect(page.getByRole('button', { name: 'zoom out' })).toBeDisabled();
	await expect(reader(page)).toContainText(NEWEST);
	await expect(pane(page).locator('li')).toHaveCount(demo.knobs.wake_lines);
	await expect(pane(page).locator('li').last()).toBeInViewport();
});

test('a click opens a block, and going back returns to where one stood', async ({ open }) => {
	const page = await open();
	await sentence(page, '1024-2047').click();
	await expect(page).toHaveURL(/#1024-2047$/);
	await expect(sentence(page, '1024-1151')).toBeVisible();
	await expect(sentence(page, '0-255')).toHaveCount(0);
	await page.goBack();
	await expect(sentence(page, '0-255')).toBeVisible();
	await expect(page.getByRole('button', { name: 'zoom out' })).toBeDisabled();
});

test('the wheel zooms about the pointer down to the memories', async ({ open }) => {
	const page = await open();
	const box = (await picture(page).boundingBox())!;
	await page.mouse.move(box.x + 200, box.y + 300);
	while (await page.getByRole('button', { name: 'zoom in' }).isEnabled()) {
		await page.mouse.wheel(0, -160);
	}
	const memory = page.locator('.sentence[data-on] .ids', { hasText: /^#\d+ / }).first();
	await expect(memory).toBeVisible();
	const id = Number((await memory.textContent())!.match(/\d+/)![0]);
	// the pointer was about a third of the way into the first two thirds of the page
	expect(id).toBeGreaterThan(COUNT * 0.1);
	expect(id).toBeLessThan(COUNT * 0.4);
	await page.keyboard.press('0');
	await expect(sentence(page, '0-2047')).toBeVisible();
});

test('the arrows walk the tree from the newest memory', async ({ open }) => {
	const page = await open();
	await picture(page).focus();
	await page.keyboard.press('ArrowLeft');
	await expect(reader(page)).toContainText(`#${COUNT - 2}`);
	await page.keyboard.press('ArrowUp');
	await expect(reader(page)).toContainText(`#${COUNT - 3}-${COUNT - 2}`);
	await page.keyboard.press('ArrowDown');
	await expect(reader(page)).toContainText(`#${COUNT - 3}`);
});

test('a search lists every hit, newest first, and steps through them', async ({ open }) => {
	const page = await open();
	const hits = holding('postgres');
	await page.keyboard.press('/');
	await search(page).fill('postgres');
	await expect(page.getByRole('search')).toContainText(`${hits.length}`);
	await expect(pane(page).locator('li').first()).toContainText(hits.at(-1)![4]);
	await expect(pane(page).locator('mark').first()).toHaveText(/postgres/i);

	await page.keyboard.press('Enter');
	await expect(reader(page)).toContainText(hits.at(-1)![4]);
	await expect(page).toHaveURL(new RegExp(`#${hits.at(-1)![0]}/postgres$`));
	await page.keyboard.press('Enter');
	await expect(reader(page)).toContainText(hits.at(-2)![4]);
	await expect(page.getByRole('search')).toContainText(`2/${hits.length}`);

	await page.keyboard.press('Escape');
	await expect(search(page)).toHaveValue('');
	await expect(reader(page)).toContainText(hits.at(-2)![4]);
});

test('a search holds every word, whatever their order', async ({ open }) => {
	const page = await open('/#/disk%20postgres%20rotation');
	const hits = holding('postgres').filter((row) => /disk.*rotation/i.test(row[4]));
	await expect(page.getByRole('search')).toContainText(`${hits.length}`);
	await search(page).fill('postgres nowhere');
	await expect(pane(page)).toContainText('nothing found');
});

test('a writer is one click away, and narrows the search', async ({ open }) => {
	const page = await open();
	await search(page).focus();
	await page.getByRole('button', { name: /^tide/ }).click();
	await expect(search(page)).toHaveValue('in:tide ');
	await expect(search(page)).toBeFocused();
	const tide = demo.origins.filter((origin) => origin[3] === 'tide').map((origin) => origin[0]);
	const wrote = demo.memories.filter((memory) => tide.includes(memory[3]));
	await expect(page.getByRole('search')).toContainText(`${wrote.length}`);
	await page.keyboard.type('shop');
	const about = wrote.filter((memory) => memory[4].includes('shop'));
	await expect(page.getByRole('search')).toContainText(`${about.length}`);
});

test('an address opens the same block and search', async ({ open }) => {
	const page = await open('/#1280-1407/postgres');
	await expect(reader(page)).toContainText('#1280-1407');
	await expect(sentence(page, '1280-1407')).toBeVisible();
	await expect(search(page)).toHaveValue('postgres');
});

test('what agents save arrives without a reload', async ({ page, own }) => {
	await page.goto(own.url);
	await expect(reader(page)).toContainText(NEWEST);
	await own.note('default', 'The lighthouse has a new lamp.');
	await expect(reader(page)).toContainText('The lighthouse has a new lamp.');
	await expect(pane(page).locator('li').last()).toContainText('The lighthouse has a new lamp.');
	await expect(pane(page).locator('li').last()).toBeInViewport();
});

test('without its server the page still shows its copy, and catches up', async ({ page, own }) => {
	await page.goto(own.url);
	await expect(reader(page)).toContainText(NEWEST);
	await own.down();
	await expect(page.getByRole('status')).toHaveText('offline');
	await sentence(page, '0-1023').click();
	await expect(sentence(page, '0-127')).toBeVisible();
	await own.up();
	await expect(page.getByRole('status')).toHaveCount(0, { timeout: 15_000 });
	await own.note('default', 'The server came back.');
	await page.keyboard.press('End');
	await expect(reader(page)).toContainText('The server came back.');
});

test('signing in allows having a summary written again', async ({ page, own }) => {
	await page.goto(`${own.url}/#0-255`);
	await expect(reader(page)).toContainText('#0-255');
	await expect(page.getByRole('button', { name: 'rewrite' })).toHaveCount(0);
	await page.getByRole('button', { name: 'sign in' }).click();
	await page.getByLabel('password').fill('wrong');
	await page.keyboard.press('Enter');
	await expect(page.getByRole('alert')).toHaveText('Wrong password.');
	await page.getByLabel('password').fill(PASSWORD);
	await page.keyboard.press('Enter');

	await page.getByRole('button', { name: 'rewrite' }).click();
	// the block, and the three built on it
	await page.getByRole('button', { name: 'drop 4 summaries' }).click();
	await expect(reader(page)).toContainText('no summary yet');
	await expect(pane(page)).toContainText('#0-2047');
	await page.getByRole('button', { name: 'sign out' }).click();
	await expect(page.getByRole('button', { name: 'sign in' })).toBeVisible();
});

test('several memories are one choice apart', async ({ page, own }) => {
	await own.fill('lab');
	await own.note('lab', 'The first memory of the lab.');
	await page.goto(own.url);
	const switcher = page.getByRole('combobox', { name: 'memory' });
	// the one written to last
	await expect(switcher).toHaveValue('lab');
	await expect(reader(page)).toContainText('The first memory of the lab.');
	await switcher.selectOption('default');
	await expect(page).toHaveURL(/\/default$/);
	await expect(reader(page)).toContainText(NEWEST);
	await page.goBack();
	await expect(reader(page)).toContainText('The first memory of the lab.');
});

test('a memory with nothing in it says so', async ({ page, own }) => {
	await own.fill('empty');
	await page.goto(`${own.url}/empty`);
	await expect(page.getByText('nothing here yet')).toContainText('mnem note');
	await own.note('empty', 'Not empty any more.');
	await expect(reader(page)).toContainText('Not empty any more.');
});

test('a server without a memory says how to make one', async ({ page, server }) => {
	await page.route('**/v1/banks', (route) => route.fulfill({ json: [] }));
	await page.goto(server.url);
	await expect(page.getByText('nothing here yet')).toContainText('mnem init');
});
