import { expect, test } from '@playwright/test';

// Signed in, but no calendar server connected yet: the app asks for one before showing anything.
test.beforeEach(async ({ page, request }) => {
	await request.post('http://127.0.0.1:8099/__reset');
	await request.post('http://127.0.0.1:8099/__unconnect');
	await page.clock.setFixedTime(new Date('2026-12-01T10:00:00+13:00'));
	await page.goto('/');
});

test('connecting a calendar server opens the app', async ({ page }) => {
	await expect(page.getByRole('heading', { name: /Michael|Good|\./ }).first()).toBeVisible();
	await expect(page.getByText('Any CalDAV service works')).toBeVisible();

	await page.getByLabel('Server address').fill('caldav.example.com');
	await page.getByLabel('Username').fill('ann');
	await page.getByLabel('Password').fill('wrong');
	await page.getByRole('button', { name: 'Connect' }).click();
	// Says what went wrong, and keeps what was typed.
	await expect(page.getByRole('alert')).toContainText('app-specific password');
	await expect(page.getByLabel('Server address')).toHaveValue('caldav.example.com');

	await page.getByLabel('Password').fill('good');
	await page.getByRole('button', { name: 'Connect' }).click();
	await expect(page.getByRole('heading', { name: 'Connected.' })).toBeVisible();
	await expect(page.getByText('Personal, Work')).toBeVisible();

	await page.getByRole('button', { name: 'Continue' }).click();
	// Now the calendar itself.
	await expect(page.getByRole('tab', { name: 'Week' })).toBeVisible();
});
