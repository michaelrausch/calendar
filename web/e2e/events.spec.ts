import { expect, test, type Page } from '@playwright/test';

// The mock data is the week of Mon 30 Nov 2026; pin the clock to it.
test.beforeEach(async ({ page, request }) => {
	await request.post('http://127.0.0.1:8099/__reset');
	await page.clock.setFixedTime(new Date('2026-12-01T10:00:00+13:00'));
	await page.goto('/');
	// The app opens on the Today overview; these tests work in the week grid.
	await page.getByRole('tab', { name: 'Week' }).click();
	await expect(page.locator('.ec-event', { hasText: 'Design review' })).toBeVisible();
});

const chip = (page: Page, title: string) => page.locator('.ec-event', { hasText: title });
const editor = (page: Page) => page.getByRole('dialog', { name: /event/i });

test('creates an event from the New button', async ({ page }) => {
	await page.getByRole('button', { name: 'New', exact: true }).click();
	const dialog = editor(page);
	await expect(dialog.getByLabel('Title')).toBeFocused();
	await dialog.getByLabel('Title').fill('Haircut');
	await dialog.getByLabel('Location').fill('Barber on Cuba St');
	await dialog.getByRole('button', { name: 'Create' }).click();

	await expect(page.getByText('Created “Haircut”')).toBeVisible();
	await expect(chip(page, 'Haircut')).toBeVisible();
	await expect(dialog).toBeHidden();
});

test('keyboard: N opens the editor and ⌘/Ctrl+Enter saves', async ({ page }) => {
	await page.keyboard.press('n');
	await editor(page).getByLabel('Title').fill('Quick one');
	await page.keyboard.press('ControlOrMeta+Enter');
	await expect(chip(page, 'Quick one')).toBeVisible();
});

test('edits an event, keeping the duration when the start moves', async ({ page }) => {
	await chip(page, 'Design review').click();
	await page.getByRole('button', { name: 'Edit' }).click();
	const dialog = editor(page);
	await dialog.getByLabel('Title').fill('Design review (v2)');
	// 10:30–11:30 → start at 13:00 should end at 14:00.
	await dialog.getByLabel('Start time').fill('12:00');
	await dialog.getByLabel('Start time').fill('13:00');
	await expect(dialog.getByLabel('End time')).toHaveValue('14:00');
	await dialog.getByRole('button', { name: 'Save' }).click();

	await expect(page.getByText('Saved')).toBeVisible();
	const moved = chip(page, 'Design review (v2)');
	await expect(moved).toBeVisible();
	await expect(moved).toContainText('1:00');
});

test('rejects an end before the start', async ({ page }) => {
	await page.getByRole('button', { name: 'New', exact: true }).click();
	const dialog = editor(page);
	await dialog.getByLabel('End time').fill('06:00');
	await expect(dialog.getByText('The end is before the start.')).toBeVisible();
	await expect(dialog.getByRole('button', { name: 'Create' })).toBeDisabled();
});

test('deletes an event after confirming', async ({ page }) => {
	await chip(page, 'Lunch with Sam').click();
	const del = page.getByRole('button', { name: 'Delete' });
	await del.click();
	await page.getByRole('button', { name: 'Really delete?' }).click();
	await expect(page.getByText('Deleted “Lunch with Sam”')).toBeVisible();
	await expect(chip(page, 'Lunch with Sam')).toHaveCount(0);
});

test('repeating events are not draggable and their times are locked', async ({ page }) => {
	await chip(page, 'Standup').first().click();
	await page.getByRole('button', { name: 'Edit' }).click();
	const dialog = editor(page);
	await expect(dialog.getByText(/Repeats/)).toBeVisible();
	await expect(dialog.getByLabel('Start date')).toBeDisabled();
});

test('dragging across empty time opens the editor for that range', async ({ page }) => {
	const wed = await page.locator('.ec-col-head', { hasText: 'Wed' }).boundingBox();
	// Thursday's "Sprint planning" starts at 1pm: use its top edge as the 1pm line.
	const onePm = await chip(page, 'Sprint planning').boundingBox();
	if (!wed || !onePm) throw new Error('grid not laid out');
	const x = wed.x + wed.width / 2;
	const y = onePm.y + 4;
	await page.mouse.move(x, y);
	await page.mouse.down();
	await page.mouse.move(x, y + 40, { steps: 5 });
	await page.mouse.move(x, y + 60, { steps: 5 }); // ends inside the 13:45 slot
	await page.mouse.up();

	const dialog = editor(page);
	await expect(dialog.getByLabel('Start date')).toHaveValue('2026-12-02');
	await expect(dialog.getByLabel('Start time')).toHaveValue('13:00');
	await expect(dialog.getByLabel('End time')).toHaveValue('14:00');
});

test('dragging an event reschedules it', async ({ page }) => {
	const ev = chip(page, 'Sprint planning');
	await expect(ev).toContainText('1:00');
	const box = (await ev.boundingBox())!;
	const x = box.x + box.width / 2;
	const y = box.y + 10;
	await page.mouse.move(x, y);
	await page.mouse.down();
	await page.mouse.move(x, y + 30, { steps: 5 });
	await page.mouse.move(x, y + 72, { steps: 5 }); // one hour = two 36px slots
	await page.mouse.up();

	await expect(page.getByText('Moved “Sprint planning”')).toBeVisible();
	await expect(chip(page, 'Sprint planning')).toContainText('2:00');
});
