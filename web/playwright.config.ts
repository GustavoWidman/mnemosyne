import { defineConfig, type Project } from '@playwright/test';

/**
 * End-to-end tests of the built dashboard on a real mnemosyned, one per worker. `nix develop -c
 * e2e` builds both and runs this.
 */
const executablePath = process.env.CHROMIUM || undefined;
const desktop: Project['use'] = { viewport: { width: 1440, height: 900 } };
const phone: Project['use'] = {
	viewport: { width: 390, height: 844 },
	deviceScaleFactor: 3,
	isMobile: true,
	hasTouch: true
};

export default defineConfig({
	testDir: 'tests/e2e',
	testMatch: '**/*.e2e.ts',
	fullyParallel: true,
	timeout: 30_000,
	expect: { timeout: 7_000 },
	reporter: [['list']],
	use: { timezoneId: 'America/Sao_Paulo', locale: 'en-US', trace: 'retain-on-failure' },
	projects: [
		{
			name: 'desktop',
			testIgnore: '**/phone.e2e.ts',
			use: { browserName: 'chromium', launchOptions: { executablePath }, ...desktop }
		},
		{
			name: 'phone',
			testMatch: '**/{phone,doors}.e2e.ts',
			use: { browserName: 'webkit', ...phone }
		}
	]
});
