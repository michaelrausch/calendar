import { describe, expect, it } from 'vitest';
import { buildRepeat, describeRepeat, parseRepeat } from './repeat.ts';
import { reminderLabel, reminderPresets } from './reminders.ts';

describe('repeat rules', () => {
	it('reads simple rules and rebuilds them', () => {
		for (const rule of ['FREQ=DAILY', 'FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH', 'FREQ=MONTHLY', 'FREQ=YEARLY;INTERVAL=3']) {
			const r = parseRepeat(rule);
			expect(r).not.toBe('custom');
			expect(buildRepeat(r as Exclude<typeof r, 'custom' | null>)).toBe(rule);
		}
		expect(parseRepeat('freq=weekly;byday=th,mo;wkst=MO')).toEqual({ freq: 'WEEKLY', interval: 1, days: ['MO', 'TH'] });
		expect(parseRepeat('')).toBe(null);
	});

	it('treats richer rules as custom', () => {
		expect(parseRepeat('FREQ=MONTHLY;BYMONTHDAY=15')).toBe('custom');
		expect(parseRepeat('FREQ=DAILY;COUNT=3')).toBe('custom');
		expect(parseRepeat('FREQ=MONTHLY;BYDAY=1MO')).toBe('custom');
		expect(parseRepeat('FREQ=HOURLY')).toBe('custom');
	});

	it('describes rules', () => {
		expect(describeRepeat(null)).toBe('Never');
		expect(describeRepeat('FREQ=DAILY')).toBe('Daily');
		expect(describeRepeat('FREQ=DAILY;INTERVAL=2')).toBe('Every 2 days');
		expect(describeRepeat('FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR')).toBe('Every weekday');
		expect(describeRepeat('FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH')).toBe('Every 2 weeks on Mon, Thu');
		expect(describeRepeat('FREQ=MONTHLY;BYMONTHDAY=15')).toBe('Repeats (custom rule)');
	});
});

describe('reminders', () => {
	it('labels reminders for timed tasks', () => {
		expect(reminderPresets(false).map((m) => reminderLabel(m, false))).toEqual([
			'At due time',
			'10 min before',
			'30 min before',
			'1 hour before',
			'1 day before'
		]);
		expect(reminderLabel(-15, false)).toBe('15 min after');
		expect(reminderLabel(90, false)).toBe('1 h 30 min before');
	});

	it('labels reminders for tasks due on a date', () => {
		const [onDay, dayBefore, week] = reminderPresets(true).map((m) => reminderLabel(m, true));
		expect(onDay).toMatch(/^On the day, 9:00/i);
		expect(dayBefore).toMatch(/^Day before, 9:00/i);
		expect(week).toMatch(/^7 days before, 9:00/i);
		expect(reminderLabel(0, true)).toMatch(/^On the day, (12:00|0:00|00:00)/i);
	});
});
