import { expect, test, type Page } from '@playwright/test';

// Tuesday 1 December 2026, 10:00 in Auckland; the mock data is around this week.
test.beforeEach(async ({ page, request }) => {
	await request.post('http://127.0.0.1:8099/__reset');
	await page.clock.setFixedTime(new Date('2026-12-01T10:00:00+13:00'));
	await page.goto('/');
	// The app opens on the Today overview; these tests also check chips in the week grid.
	await page.getByRole('tab', { name: 'Week' }).click();
	await expect(row(page, 'Pay rent')).toBeVisible();
});

const panel = (page: Page) => page.locator('aside.tasks');
const row = (page: Page, title: string) => panel(page).locator('li', { hasText: title });

test('quick-add reads dates and priorities, with a preview', async ({ page }) => {
	const input = panel(page).getByLabel('Add a task');
	await input.fill('Call the bank fri 3pm !high');
	await expect(panel(page).locator('.preview')).toContainText(/Fri,? 4 Dec, 3:00\s?pm/);
	await expect(panel(page).locator('.preview')).toContainText('high');
	await input.press('Enter');

	await expect(page.getByText(/Added “Call the bank”/)).toBeVisible();
	await expect(input).toHaveValue('');
	const added = row(page, 'Call the bank');
	await expect(added).toContainText('high');
	await expect(added).toContainText('3:00');
	// Due tasks also show on the calendar.
	await expect(page.locator('.ec-event.task-chip', { hasText: 'Call the bank' })).toBeVisible();
});

test('ticking a task off removes it, and Undo brings it back', async ({ page }) => {
	await row(page, 'Buy milk').getByRole('checkbox').click();
	await expect(page.getByText('Done: “Buy milk”')).toBeVisible();
	await expect(row(page, 'Buy milk')).toHaveCount(0);

	await page.getByRole('button', { name: 'Undo' }).click();
	await expect(row(page, 'Buy milk')).toBeVisible();
});

test('a repeating task moves to its next date instead of closing', async ({ page }) => {
	await row(page, 'Water the plants').getByRole('checkbox').click();
	await expect(page.getByText(/“Water the plants” is next due/)).toBeVisible();
	await expect(row(page, 'Water the plants')).toBeVisible();
});

test('edits a task in the editor', async ({ page }) => {
	await row(page, 'Renew passport').locator('.body').click();
	const dialog = page.getByRole('dialog', { name: 'Edit task' });
	await dialog.getByLabel('Title').fill('Renew passport (urgent)');
	await dialog.getByRole('radio', { name: 'High' }).click();
	await dialog.getByLabel('Due date', { exact: true }).fill('2026-12-03');
	await dialog.getByRole('button', { name: 'Save' }).click();

	await expect(page.getByText('Saved')).toBeVisible();
	const r = row(page, 'Renew passport (urgent)');
	await expect(r).toContainText('high');
	await expect(r).toContainText(/Thu,? 3 Dec/);
});

test('deletes a task from the editor', async ({ page }) => {
	await row(page, 'Read “The Overstory”').locator('.body').click();
	const dialog = page.getByRole('dialog', { name: 'Edit task' });
	await dialog.getByRole('button', { name: 'Delete' }).click();
	await dialog.getByRole('button', { name: 'Really delete?' }).click();
	await expect(page.getByText(/Deleted “Read/)).toBeVisible();
	await expect(row(page, 'Read “The Overstory”')).toHaveCount(0);
});

test('tasks can be hidden from the calendar', async ({ page }) => {
	const chip = page.locator('.ec-event.task-chip', { hasText: 'Pay rent' });
	await expect(chip).toBeVisible();
	await panel(page).getByText('On calendar').click();
	await expect(chip).toHaveCount(0);
});

test('the time-of-day slider previews the theme and greeting', async ({ page }) => {
	const root = page.locator('html');
	await expect(root).toHaveAttribute('data-theme', 'day');
	await expect(page.getByText('Good morning, Michael')).toBeVisible();

	await page.getByRole('button', { name: /Preview other times of day/ }).click();
	const slider = page.getByRole('slider', { name: 'Time of day' });
	await slider.fill('1380'); // 11pm
	await expect(root).toHaveAttribute('data-theme', 'night');
	await expect(page.getByText('Good evening, Michael')).toBeVisible();
	await expect(page.getByText('Preview', { exact: true })).toBeVisible();

	await page.getByRole('button', { name: 'Back to now' }).click();
	await expect(root).toHaveAttribute('data-theme', 'day');
});
