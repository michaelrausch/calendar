import { describe, expect, it } from 'vitest';
import { dayOf, progress, relative, span } from './today.ts';
import type { Occurrence } from './types.ts';

let n = 0;
const ev = (start: string, end: string, title = 'x', over: Partial<Occurrence> = {}): Occurrence => ({
	id: `c/${++n}.ics/k`,
	calendar: 'c',
	resource: `${n}.ics`,
	uid: `${n}`,
	recurrence_id: null,
	title,
	location: null,
	description: null,
	start,
	end,
	all_day: !start.includes('T'),
	recurring: false,
	repeat: null,
	busy: true,
	status: null,
	etag: null,
	share_url: null,
	...over
});

const text = (parts: { text: string }[]) => parts.map((p) => p.text).join('');

describe('dayOf', () => {
	const events = [
		ev('2026-12-01T14:00:00', '2026-12-01T15:00:00', 'Review'),
		ev('2026-12-01T09:00:00', '2026-12-01T09:30:00', 'Standup'),
		ev('2026-12-01', '2026-12-02', 'Holiday'),
		ev('2026-12-02T08:00:00', '2026-12-02T09:00:00', 'Gym')
	];

	it('splits the day and places the now line', () => {
		const d = dayOf(events, '2026-12-01', '2026-12-01T10:00:00');
		expect(d.timed.map((o) => o.title)).toEqual(['Standup', 'Review']);
		expect(d.allDay.map((o) => o.title)).toEqual(['Holiday']);
		expect(d.tomorrow.map((o) => o.title)).toEqual(['Gym']);
		expect(d.nowIndex).toBe(1);
		expect(d.tally).toBe('3 events today · 1 still to come');
		expect(text(d.lede)).toBe('Next up: Review, in 4 h.');
		// More than six hours ahead, it gives the time instead.
		expect(text(dayOf(events, '2026-12-01', '2026-12-01T07:00:00').lede)).toMatch(/^Next up: Standup, in 2 h\.$/);
		expect(text(dayOf(events.slice(0, 1), '2026-12-01', '2026-12-01T06:00:00').lede)).toMatch(/^Next up: Review at .+\.$/);
	});

	it('says what is on now, and when the day is done', () => {
		expect(text(dayOf(events, '2026-12-01', '2026-12-01T09:10:00').lede)).toMatch(/^You’re in Standup until /);
		const done = dayOf(events, '2026-12-01', '2026-12-01T20:00:00');
		expect(text(done.lede)).toBe('That’s everything for today.');
		expect(done.nowIndex).toBe(2);
		expect(done.tally).toBe('3 events today');
		expect(text(dayOf([], '2026-12-01', '2026-12-01T09:00:00').lede)).toBe('A clear day. Nothing on the calendar.');
		expect(text(dayOf([events[2]], '2026-12-01', '2026-12-01T09:00:00').lede)).toBe('No meetings today, just Holiday.');
	});
});

describe('helpers', () => {
	it('formats spans and relative times', () => {
		expect([span(45), span(120), span(90)]).toEqual(['45 min', '2 h', '1 h 30 min']);
		const o = ev('2026-12-01T12:00:00', '2026-12-01T13:00:00');
		expect(relative(o, '2026-12-01T11:40:00')).toBe('in 20 min');
		expect(relative(o, '2026-12-01T09:55:00')).toBe('in 2 h 5 m');
		expect(relative(o, '2026-12-01T05:00:00')).toBe('');
		expect(relative(o, '2026-12-01T12:30:00')).toBe('Now');
		expect(relative(o, '2026-12-01T11:59:40')).toBe('Starting');
		expect(progress(o, '2026-12-01T12:15:00')).toBe(0.25);
	});
});
