import { expect, test } from '@playwright/test';

const mock = 'http://127.0.0.1:8099';

test.beforeEach(async ({ page, request }) => {
	await request.post(`${mock}/__reset`);
	await page.clock.setFixedTime(new Date('2026-12-01T10:00:00+13:00'));
});

test('a new person is asked for their time zone before the calendar opens', async ({ page, request }) => {
	await request.post(`${mock}/__state`, { data: { onboarded: false } });
	await page.goto('/');

	await expect(page.getByText('Two quick things')).toBeVisible();
	// Starts from the browser's own zone and can be changed.
	await expect(page.getByLabel('Your time zone')).not.toHaveValue('');
	await page.getByLabel('Your time zone').fill('Pacific/Auckland');
	await page.getByRole('button', { name: 'Continue' }).click();

	await expect(page.getByRole('tab', { name: 'Week' })).toBeVisible();
});

test('someone whose trial has ended sees the paywall, and Subscribe goes to checkout', async ({ page, request }) => {
	await request.post(`${mock}/__state`, { data: { access: 'locked' } });
	await page.goto('/');

	await expect(page.getByText('Your free trial has ended')).toBeVisible();
	await expect(page.getByRole('tab', { name: 'Week' })).toHaveCount(0);
	await page.getByRole('button', { name: 'Subscribe' }).click();
	await expect(page).toHaveURL(/_ptxn=txn_test/);
});

test('the trial shows the days left, and paying customers get a billing link', async ({ page, request }) => {
	await request.post(`${mock}/__state`, { data: { access: 'trial' } });
	await page.goto('/');
	await expect(page.getByRole('button', { name: /9 days left · Subscribe/ })).toBeVisible();

	await request.post(`${mock}/__state`, { data: { access: 'subscribed' } });
	await page.reload();
	await expect(page.getByRole('button', { name: 'Billing' })).toBeVisible();
});

test('deleting your account asks first, then signs you out', async ({ page }) => {
	await page.goto('/');
	await expect(page.getByRole('tab', { name: 'Week' })).toBeVisible();
	await page.getByText('Account', { exact: true }).click();
	await expect(page.getByRole('link', { name: 'Download my data' })).toHaveAttribute('href', '/api/export');

	page.once('dialog', (d) => d.dismiss());
	await page.getByRole('button', { name: 'Delete account' }).click();
	await expect(page.getByRole('tab', { name: 'Week' })).toBeVisible(); // declined: nothing happened

	page.once('dialog', (d) => d.accept());
	await page.getByRole('button', { name: 'Delete account' }).click();
	await expect(page.getByRole('heading', { name: 'See you soon.' })).toBeVisible();
});
