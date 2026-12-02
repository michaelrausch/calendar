import { describe, expect, it } from 'vitest';
import { parseQuickAdd } from './quickadd.ts';

// Tuesday 1 December 2026, 10:00.
const now = { date: '2026-12-01', hour: 10, minute: 0 };
const p = (s: string) => parseQuickAdd(s, now);

describe('parseQuickAdd', () => {
	it('leaves plain text alone', () => {
		expect(p('Buy milk')).toEqual({ title: 'Buy milk', due: null, priority: null, repeat: null, tags: [] });
	});

	it('understands relative days', () => {
		expect(p('Pay rent tomorrow')).toMatchObject({ title: 'Pay rent', due: '2026-12-02', priority: null });
		expect(p('today: call bank').due).toBe(null); // "today:" isn't a whole word
		expect(p('call bank today').due).toBe('2026-12-01');
		expect(p('Renew passport in 2 weeks').due).toBe('2026-12-15');
		expect(p('stretch in 3 days').due).toBe('2026-12-04');
		expect(p('plan next month').due).toBe('2027-01-01');
	});

	it('understands weekdays', () => {
		expect(p('Call mum fri').due).toBe('2026-12-04');
		expect(p('Gym tuesday').due).toBe('2026-12-01'); // today is Tuesday
		expect(p('Gym next tue').due).toBe('2026-12-08');
		expect(p('Review due thursday').title).toBe('Review');
		expect(p('Plan next week').due).toBe('2026-12-07');
	});

	it('understands calendar dates', () => {
		expect(p('Book flights 25 dec').due).toBe('2026-12-25');
		expect(p('Taxes march 31').due).toBe('2027-03-31');
		expect(p('Dentist 2026-12-09').due).toBe('2026-12-09');
		expect(p('Party 24/12').due).toBe('2026-12-24');
		expect(p('nonsense 31 feb').due).toBe(null); // no such date
	});

	it('understands times', () => {
		expect(p('Call mum fri 5pm').due).toBe('2026-12-04T17:00');
		expect(p('Standup tomorrow at 9').due).toBe('2026-12-02T09:00');
		expect(p('Meds 21:30').due).toBe('2026-12-01T21:30');
		expect(p('Coffee 8am').due).toBe('2026-12-02T08:00'); // already past today
		expect(p('Dinner tonight').due).toBe('2026-12-01T19:00');
		expect(p('Call 12:15pm wed').due).toBe('2026-12-02T12:15');
	});

	it('understands priorities', () => {
		expect(p('Pay rent !high')).toMatchObject({ title: 'Pay rent', due: null, priority: 1 });
		expect(p('x !!!').priority).toBe(1);
		expect(p('x !med').priority).toBe(5);
		expect(p('x !!').priority).toBe(5);
		expect(p('x !low').priority).toBe(9);
		expect(p('x !3').priority).toBe(3);
		expect(p('Wow!').priority).toBe(null);
	});

	it('combines everything in any order', () => {
		expect(p('!h tomorrow 3pm Pay the plumber')).toMatchObject({
			title: 'Pay the plumber',
			due: '2026-12-02T15:00',
			priority: 1
		});
	});

	it('reads tags', () => {
		expect(p('Pay rent #bills #Home #bills')).toMatchObject({ title: 'Pay rent', tags: ['bills', 'Home'] });
		expect(p('Issue #12 on github').tags).toEqual(['12']);
		expect(p('C# homework').tags).toEqual([]); // not a whole word
	});

	it('reads repeats and gives them a first date', () => {
		expect(p('Pay rent monthly')).toMatchObject({ title: 'Pay rent', repeat: 'FREQ=MONTHLY', due: '2026-12-01' });
		expect(p('Pay rent monthly on 5 dec')).toMatchObject({ repeat: 'FREQ=MONTHLY', due: '2026-12-05' });
		expect(p('Bins every thu')).toMatchObject({ title: 'Bins', repeat: 'FREQ=WEEKLY;BYDAY=TH', due: '2026-12-03' });
		expect(p('Gym every mon, wed and fri 6pm')).toMatchObject({
			title: 'Gym',
			repeat: 'FREQ=WEEKLY;BYDAY=MO,WE,FR',
			due: '2026-12-07T18:00'
		});
		expect(p('Standup every weekday 9am').repeat).toBe('FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR');
		expect(p('Water plants every 3 days').repeat).toBe('FREQ=DAILY;INTERVAL=3');
		expect(p('Payslip fortnightly').repeat).toBe('FREQ=WEEKLY;INTERVAL=2');
		expect(p('Meds daily 8pm')).toMatchObject({ repeat: 'FREQ=DAILY', due: '2026-12-01T20:00' });
		expect(p('Pay rent monthly #bills !')).toMatchObject({ repeat: 'FREQ=MONTHLY', tags: ['bills'] });
	});

	it('leaves repeat words inside the title alone', () => {
		expect(p('Submit monthly report')).toMatchObject({ title: 'Submit monthly report', repeat: null, due: null });
		expect(p('Weekly review')).toMatchObject({ title: 'Weekly review', repeat: null });
		expect(p('Daily standup notes tomorrow')).toMatchObject({ title: 'Daily standup notes', repeat: null });
	});
});
