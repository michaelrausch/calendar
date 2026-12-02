// Task reminders, as minutes before the due time (negative: after). For a
// due *date* the anchor is midnight at the start of that day, so "on the day
// at 9 am" is -540 and "the day before at 9 am" is 900.

import { formatTime } from './dates.ts';

const DAY = 24 * 60;

/** The reminders the editor offers, for a timed or a date-only due. */
export function reminderPresets(dateOnly: boolean): number[] {
	return dateOnly ? [-9 * 60, DAY - 9 * 60, 7 * DAY - 9 * 60] : [0, 10, 30, 60, DAY];
}

function span(minutes: number): string {
	const m = Math.abs(minutes);
	if (m % (7 * DAY) === 0) return plural(m / (7 * DAY), 'week');
	if (m % DAY === 0) return plural(m / DAY, 'day');
	if (m % 60 === 0) return plural(m / 60, 'hour');
	if (m > 60) return `${Math.floor(m / 60)} h ${m % 60} min`;
	return `${m} min`;
}

const plural = (n: number, unit: string) => `${n} ${unit}${n === 1 ? '' : 's'}`;

/** "15 min before", "At due time", "Day before, 9:00 am", … */
export function reminderLabel(minutes: number, dateOnly: boolean): string {
	if (!dateOnly) {
		if (minutes === 0) return 'At due time';
		return `${span(minutes)} ${minutes > 0 ? 'before' : 'after'}`;
	}
	// Whole days before the due date, then a time of day on that day.
	const daysBefore = Math.max(0, Math.ceil(minutes / DAY));
	const ofDay = daysBefore * DAY - minutes;
	if (ofDay >= DAY) return `${span(minutes)} ${minutes > 0 ? 'before' : 'after'}`;
	const h = Math.floor(ofDay / 60);
	const mm = ofDay % 60;
	const time = formatTime(`2000-01-01T${String(h).padStart(2, '0')}:${String(mm).padStart(2, '0')}`);
	const day = daysBefore === 0 ? 'On the day' : daysBefore === 1 ? 'Day before' : `${daysBefore} days before`;
	return `${day}, ${time}`;
}
