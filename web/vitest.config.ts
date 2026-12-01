import { defineConfig } from 'vitest/config';

// Unit tests for plain TypeScript modules; UI tests live in e2e/ (Playwright).
export default defineConfig({
	test: { include: ['src/**/*.test.ts'] }
});
