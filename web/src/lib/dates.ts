// Helpers for the API's wall-clock strings. All values are in the configured
// zone, which the calendar also displays in, so no conversion happens here.

const pad = (n: number) => String(n).padStart(2, '0');

/** A Date's local fields as `YYYY-MM-DDTHH:MM:SS` (how event-calendar hands us wall-clock times). */
export function toLocal(d: Date): string {
	return `${toDate(d)}T${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function toDate(d: Date): string {
	return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** Parse an API value into a Date whose local fields are that wall-clock time. */
export function parseLocal(s: string): Date {
	const [date, time = '00:00:00'] = s.split('T');
	const [y, m, d] = date.split('-').map(Number);
	const [hh, mm, ss = 0] = time.split(':').map(Number);
	return new Date(y, m - 1, d, hh, mm, ss);
}

export const isDateOnly = (s: string) => !s.includes('T');

/** Today in the configured zone, as `YYYY-MM-DD`. */
export function todayIn(timeZone: string): string {
	return wallClock(timeZone).date;
}

export interface WallClock {
	/** `YYYY-MM-DDTHH:MM:SS`, comparable with the API's strings. */
	local: string;
	/** `YYYY-MM-DD` */
	date: string;
	hour: number;
	minute: number;
}

/** What the wall clock in `timeZone` (default: the browser's) shows at instant `at`. */
export function wallClock(timeZone: string | undefined, at: number | Date = Date.now()): WallClock {
	const parts = new Intl.DateTimeFormat('en-CA', {
		timeZone,
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		second: '2-digit',
		hourCycle: 'h23'
	}).formatToParts(new Date(at));
	const get = (t: string) => parts.find((p) => p.type === t)?.value ?? '00';
	const date = `${get('year')}-${get('month')}-${get('day')}`;
	return {
		local: `${date}T${get('hour')}:${get('minute')}:${get('second')}`,
		date,
		hour: Number(get('hour')),
		minute: Number(get('minute'))
	};
}

/** The instant when the wall clock in `timeZone` shows `minutes` past midnight on `date`. */
export function zonedTime(date: string, minutes: number, timeZone: string): Date {
	const [y, m, d] = date.split('-').map(Number);
	const wall = Date.UTC(y, m - 1, d, Math.floor(minutes / 60), minutes % 60);
	const fmt = new Intl.DateTimeFormat('en-US', {
		timeZone,
		hourCycle: 'h23',
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		second: '2-digit'
	});
	/** The zone's offset from UTC at instant `t`, in ms. */
	const offset = (t: number) => {
		const parts = fmt.formatToParts(new Date(t));
		const get = (k: string) => Number(parts.find((p) => p.type === k)?.value);
		return Date.UTC(get('year'), get('month') - 1, get('day'), get('hour'), get('minute'), get('second')) - t;
	};
	// Two passes settle the offset even right next to a DST change.
	return new Date(wall - offset(wall - offset(wall)));
}

export function addDays(date: string, days: number): string {
	const d = parseLocal(date);
	d.setDate(d.getDate() + days);
	return toDate(d);
}

const dateFmt = new Intl.DateTimeFormat(undefined, { weekday: 'short', day: 'numeric', month: 'short' });
const dateYearFmt = new Intl.DateTimeFormat(undefined, {
	weekday: 'short',
	day: 'numeric',
	month: 'short',
	year: 'numeric'
});
const timeFmt = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });

export function formatDate(s: string): string {
	const d = parseLocal(s);
	return (d.getFullYear() === new Date().getFullYear() ? dateFmt : dateYearFmt).format(d);
}

export function formatTime(s: string): string {
	return timeFmt.format(parseLocal(s));
}

/** Human-readable span, e.g. "Tue 1 Dec, 9:00 – 10:00" or "Sat 19 Dec – Sun 27 Dec". */
export function formatSpan(start: string, end: string, allDay: boolean): string {
	if (allDay) {
		const last = addDays(end.slice(0, 10), -1); // the API's all-day end is exclusive
		return last <= start ? formatDate(start) : `${formatDate(start)} – ${formatDate(last)}`;
	}
	if (start.slice(0, 10) === end.slice(0, 10)) {
		return `${formatDate(start)}, ${formatTime(start)} – ${formatTime(end)}`;
	}
	return `${formatDate(start)}, ${formatTime(start)} – ${formatDate(end)}, ${formatTime(end)}`;
}
