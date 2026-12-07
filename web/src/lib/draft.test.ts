import { describe, expect, it } from 'vitest';
import { draftBody, draftError, draftForRange, draftFromOccurrence, draftTimes, shiftEnd } from './draft.ts';
import type { Occurrence } from './types.ts';

const occ = (over: Partial<Occurrence> = {}): Occurrence => ({
	id: 'work/a.ics/x',
	calendar: 'work',
	resource: 'a.ics',
	uid: 'u',
	recurrence_id: null,
	title: 'Standup',
	location: null,
	description: null,
	start: '2026-12-01T09:00:00',
	end: '2026-12-01T09:30:00',
	all_day: false,
	recurring: false,
	repeat: null,
	busy: true,
	status: null,
	etag: '"e"',
	share_url: null,
	...over
});

describe('drafts', () => {
	it('turns an occurrence into editor fields', () => {
		const d = draftFromOccurrence(occ({ location: 'Room 1' }));
		expect(d).toMatchObject({
			mode: 'edit',
			calendar: 'work',
			title: 'Standup',
			location: 'Room 1',
			description: '',
			allDay: false,
			startDate: '2026-12-01',
			startTime: '09:00',
			endDate: '2026-12-01',
			endTime: '09:30'
		});
		expect(d.original).toEqual({
			calendar: 'work',
			resource: 'a.ics',
			etag: '"e"',
			start: '2026-12-01T09:00:00',
			end: '2026-12-01T09:30:00',
			allDay: false,
			repeat: '',
			busy: true
		});
	});

	it('shows all-day ends inclusively and sends them exclusively', () => {
		const d = draftFromOccurrence(occ({ all_day: true, start: '2026-12-19', end: '2026-12-22' }));
		expect([d.startDate, d.endDate, d.startTime, d.endTime]).toEqual(['2026-12-19', '2026-12-21', '09:00', '10:00']);
		expect(draftTimes(d)).toEqual({ start: '2026-12-19', end: '2026-12-22' });
		const one = draftForRange('home', '2026-12-05', '2026-12-05', true);
		expect([one.startDate, one.endDate]).toEqual(['2026-12-05', '2026-12-05']);
	});

	it('creates send everything', () => {
		const d = draftForRange('home', '2026-12-05T10:00:00', '2026-12-05T11:00:00', false);
		d.title = '  Lunch  ';
		d.location = ' Cafe ';
		expect(draftBody(d)).toEqual({
			title: 'Lunch',
			location: 'Cafe',
			description: '',
			start: '2026-12-05T10:00',
			end: '2026-12-05T11:00'
		});
	});

	it('edits send times and calendar only when they changed', () => {
		const d = draftFromOccurrence(occ());
		expect(draftBody(d)).toEqual({ title: 'Standup', location: '', description: '' });
		d.endTime = '10:00';
		d.calendar = 'home';
		expect(draftBody(d)).toEqual({
			title: 'Standup',
			location: '',
			description: '',
			start: '2026-12-01T09:00',
			end: '2026-12-01T10:00',
			calendar: 'home'
		});
		const series = draftFromOccurrence(occ({ recurring: true }));
		series.endTime = '10:00';
		// A series is retimed through the occurrence that was edited.
		expect(draftBody(series)).toMatchObject({
			start: '2026-12-01T09:00',
			end: '2026-12-01T10:00',
			occurrence: '2026-12-01T09:00:00'
		});
		const untouched = draftFromOccurrence(occ({ recurring: true }));
		expect(draftBody(untouched)).not.toHaveProperty('occurrence');
	});

	it('reports bad times', () => {
		const d = draftFromOccurrence(occ());
		expect(draftError(d)).toBeNull();
		d.endTime = '08:00';
		expect(draftError(d)).toBe('The end is before the start.');
		d.endTime = '';
		expect(draftError(d)).toBe('Pick a start and an end.');
		const a = draftForRange('c', '2026-12-05', '2026-12-06', true);
		a.endDate = '2026-12-04';
		expect(draftError(a)).toBe('The end is before the start.');
	});

	it('moves the end with the start', () => {
		const d = draftFromOccurrence(occ());
		const old = { date: d.startDate, time: d.startTime };
		d.startTime = '23:45';
		shiftEnd(d, old);
		expect([d.endDate, d.endTime]).toEqual(['2026-12-02', '00:15']);
	});
});
