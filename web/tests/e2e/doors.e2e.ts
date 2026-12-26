import type { Page } from '@playwright/test';
import { expect, test } from './server.ts';

const CALLBACK = 'https://claude.ai/api/mcp/auth_callback';

/** The address claude sends someone to, to be let in to `default`. */
const request = (site: string) =>
	`${site}/oauth/authorize?${new URLSearchParams({
		response_type: 'code',
		client_id: 'https://claude.ai/oauth/mcp-oauth-client-metadata',
		redirect_uri: CALLBACK,
		code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
		code_challenge_method: 'S256',
		resource: `${site}/mcp/default`,
		scope: 'read write',
		state: 'some-state'
	})}`;

test('off the tailnet one signs in through it, reads, and signs out', async ({ page, tailnet }) => {
	await page.goto(tailnet.site);
	await expect(page.getByRole('heading', { name: 'mnemosyne' })).toBeVisible();
	await page.getByRole('link', { name: 'sign in with it' }).click();
	await expect(page).toHaveURL(`${tailnet.site}/`);
	await expect(page.locator('.sentence[data-on]').first()).toBeVisible();
	await expect(page.getByRole('link', { name: 'access' })).toHaveCount(0);
	await page.reload();
	await expect(page.locator('.sentence[data-on]').first()).toBeVisible();
	const upright = await page.getByRole('button', { name: 'sign out' }).isHidden();
	if (upright) await page.getByRole('button', { name: 'now', exact: true }).click();
	await page.getByRole('button', { name: 'sign out' }).click();
	await expect(page.getByRole('link', { name: 'sign in with it' })).toBeVisible();
});

/** How many memories the browser holds a copy of. */
const copies = (page: Page) =>
	page.evaluate(
		() =>
			new Promise<number>((done) => {
				const request = indexedDB.open('banks', 1);
				request.onupgradeneeded = () => request.result.createObjectStore('banks');
				request.onsuccess = () => {
					const store = request.result.transaction('banks').objectStore('banks');
					const count = store.count();
					count.onsuccess = () => done(count.result);
				};
			})
	);

test('a browser keeps a copy on the tailnet, and none when it had to sign in', async ({
	page,
	tailnet
}) => {
	await page.goto(tailnet.tailnet);
	await expect(page.locator('.sentence[data-on]').first()).toBeVisible();
	await expect.poll(() => copies(page)).toBe(1);

	await page.goto(tailnet.site);
	await page.getByRole('link', { name: 'sign in with it' }).click();
	await expect(page.locator('.sentence[data-on]').first()).toBeVisible();
	// longer than it takes one to be written
	await page.waitForTimeout(2500);
	expect(await copies(page)).toBe(0);
});

test('someone on the tailnet lets an app in, and shows it out', async ({ page, tailnet }) => {
	const answers: URL[] = [];
	await page.route(`${CALLBACK}*`, (route) => {
		answers.push(new URL(route.request().url()));
		return route.fulfill({ body: 'connected' });
	});

	await page.goto(request(tailnet.site));
	await expect(page.getByRole('heading', { name: 'let claude in?' })).toBeVisible();
	await expect(page.getByRole('button')).toHaveCount(0);
	await page.getByRole('link', { name: 'go on' }).click();
	await expect(page.getByText('claude.ai asks for the memory default')).toBeVisible();
	await expect(page.getByRole('button', { name: 'to read', exact: true })).toBeDisabled();
	expect(page.url()).toContain(tailnet.tailnet);
	await page.getByRole('button', { name: 'no', exact: true }).click();
	await expect(page.getByText('connected')).toBeVisible();
	expect(answers.at(-1)!.searchParams.get('error')).toBe('access_denied');

	await page.goto(request(tailnet.site));
	await page.getByRole('link', { name: 'go on' }).click();
	await page.getByRole('button', { name: 'to read', exact: true }).click();
	await expect(page.getByText('connected')).toBeVisible();
	const { searchParams: answer } = answers.at(-1)!;
	expect(answer.get('state')).toBe('some-state');

	const form = {
		grant_type: 'authorization_code',
		client_id: 'https://claude.ai/oauth/mcp-oauth-client-metadata',
		code: answer.get('code')!,
		code_verifier: 'dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk'
	};
	const traded = await page.request.post(`${tailnet.site}/oauth/token`, { form });
	expect(await traded.json()).toMatchObject({ scope: 'read', token_type: 'Bearer' });

	await page.goto(`${tailnet.tailnet}/-/access`);
	const row = page.getByRole('listitem').filter({ hasText: 'claude' });
	await expect(row).toContainText('reads default');
	await expect(row).toContainText('let in by laptop');
	await row.getByRole('button', { name: 'remove' }).click();
	await expect(page.getByText('nobody but the tailnet.')).toBeVisible();
	await page.getByRole('link', { name: 'back to the memory' }).click();
	await expect(page.locator('.sentence[data-on]').first()).toBeVisible();
});

test('a question that does not hold up is not asked', async ({ page, tailnet }) => {
	const evil = request(tailnet.site).replace('claude.ai%2Fapi', 'evil.example.org%2Fapi');
	await page.goto(`${tailnet.tailnet}/-/connect?${evil.split('?')[1]}`);
	await expect(page.getByRole('alert')).toContainText('evil.example.org');
	await expect(page.getByRole('button')).toHaveCount(0);
});
