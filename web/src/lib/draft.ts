import { addDays, parseLocal, toDate } from './dates.ts';
import type { EventBody, Occurrence } from './types.ts';

/** The editor's working copy of an event. Dates are inclusive for all-day events. */
export interface Draft {
	mode: 'create' | 'edit';
	calendar: string;
	/** Where the event lives now (edit mode). */
	original?: {
		calendar: string;
		resource: string;
		etag: string | null;
		start: string;
		end: string;
		allDay: boolean;
		repeat: string;
		busy: boolean;
	};
	recurring: boolean;
	/** The repeat rule (an RRULE); empty for none. */
	repeat: string;
	busy: boolean;
	title: string;
	location: string;
	description: string;
	allDay: boolean;
	startDate: string;
	startTime: string;
	endDate: string;
	endTime: string;
}

const hm = (local: string) => local.slice(11, 16) || '09:00';

export function draftFromOccurrence(o: Occurrence): Draft {
	const t = apiTimesToFields(o.start, o.end, o.all_day);
	return {
		mode: 'edit',
		calendar: o.calendar,
		original: {
			calendar: o.calendar,
			resource: o.resource,
			etag: o.etag,
			start: o.start,
			end: o.end,
			allDay: o.all_day,
			repeat: o.repeat ?? '',
			busy: o.busy
		},
		recurring: o.recurring,
		repeat: o.repeat ?? '',
		busy: o.busy,
		title: o.title,
		location: o.location ?? '',
		description: o.description ?? '',
		...t
	};
}

/** A new event over a selected range (`end` exclusive, as the calendar reports it). */
export function draftForRange(calendar: string, start: string, end: string, allDay: boolean): Draft {
	return {
		mode: 'create',
		calendar,
		recurring: false,
		repeat: '',
		busy: true,
		title: '',
		location: '',
		description: '',
		...apiTimesToFields(start, end, allDay)
	};
}

function apiTimesToFields(start: string, end: string, allDay: boolean) {
	if (allDay) {
		const s = start.slice(0, 10);
		const last = addDays(end.slice(0, 10), -1);
		return { allDay, startDate: s, startTime: '09:00', endDate: last < s ? s : last, endTime: '10:00' };
	}
	return { allDay, startDate: start.slice(0, 10), startTime: hm(start), endDate: end.slice(0, 10), endTime: hm(end) };
}

/** Start/end in the API's format. */
export function draftTimes(d: Draft): { start: string; end: string } {
	return d.allDay
		? { start: d.startDate, end: addDays(d.endDate, 1) }
		: { start: `${d.startDate}T${d.startTime}`, end: `${d.endDate}T${d.endTime}` };
}

/** A problem with the draft's times, if any. */
export function draftError(d: Draft): string | null {
	if (!d.startDate || !d.endDate || (!d.allDay && (!d.startTime || !d.endTime))) return 'Pick a start and an end.';
	const { start, end } = draftTimes(d);
	if (d.allDay ? end <= start : end < start) return 'The end is before the start.';
	return null;
}

/** The request body: everything for a new event, only what changed for an edit. */
export function draftBody(d: Draft): EventBody {
	const times = draftTimes(d);
	const body: EventBody = { title: d.title.trim(), location: d.location.trim(), description: d.description };
	if (d.mode === 'create') {
		const created: EventBody = { ...body, ...times };
		if (!d.busy) created.busy = false;
		if (d.repeat) created.repeat = d.repeat;
		return created;
	}
	const o = d.original!;
	// The API sends seconds (`…T09:00:00`); the editor works in minutes.
	const sameTimes =
		d.allDay === o.allDay &&
		times.start === o.start.slice(0, times.start.length) &&
		times.end === o.end.slice(0, times.end.length);
	if (!sameTimes) {
		Object.assign(body, times);
		// A series moves with the occurrence being edited: say where that one started.
		if (d.recurring) body.occurrence = o.start;
	}
	if (d.calendar !== o.calendar) body.calendar = d.calendar;
	if (d.busy !== o.busy) body.busy = d.busy;
	if (d.repeat !== o.repeat) body.repeat = d.repeat;
	return body;
}

/** Move the end along with the start, keeping the duration. */
export function shiftEnd(d: Draft, oldStart: { date: string; time: string }): void {
	const before = parseLocal(`${oldStart.date}T${oldStart.time}`).getTime();
	const after = parseLocal(`${d.startDate}T${d.startTime}`).getTime();
	const end = new Date(parseLocal(`${d.endDate}T${d.endTime}`).getTime() + (after - before));
	d.endDate = toDate(end);
	d.endTime = `${String(end.getHours()).padStart(2, '0')}:${String(end.getMinutes()).padStart(2, '0')}`;
}
