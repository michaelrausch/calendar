import { defineConfig } from '@playwright/test';

// UI tests run against Vite and the in-memory mock API (e2e/mock-api.mjs).
// The Rust backend has its own tests, including a live Radicale run.
export default defineConfig({
	testDir: 'e2e',
	fullyParallel: false,
	workers: 1,
	use: {
		baseURL: 'http://localhost:5173',
		// The locally installed Chrome; no browser download needed.
		channel: 'chrome',
		viewport: { width: 1440, height: 900 },
		timezoneId: 'Pacific/Auckland',
		locale: 'en-NZ',
		trace: 'retain-on-failure'
	},
	webServer: [
		{
			command: 'node e2e/mock-api.mjs',
			url: 'http://127.0.0.1:8099/api/me',
			reuseExistingServer: true
		},
		{
			command: 'npx vite dev --port 5173 --strictPort',
			url: 'http://localhost:5173',
			env: { BACKEND_URL: 'http://127.0.0.1:8099' },
			reuseExistingServer: true
		}
	]
});
