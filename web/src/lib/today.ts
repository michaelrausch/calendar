// The Today overview's view of the day: what's on, what's next, and how to say it.
// All times are the API's wall-clock strings in the configured zone.

import { addDays, formatTime, parseLocal } from './dates.ts';
import type { Occurrence } from './types.ts';

export const title = (o: { title: string }) => o.title || 'Untitled';

export const minutesBetween = (a: string, b: string) =>
	Math.round((parseLocal(b).getTime() - parseLocal(a).getTime()) / 60_000);

/** "45 min", "2 h", "1 h 30 min". */
export function span(mins: number): string {
	if (mins < 60) return `${mins} min`;
	const h = Math.floor(mins / 60);
	const m = mins % 60;
	return m ? `${h} h ${m} min` : `${h} h`;
}

/** Does the occurrence fall on `day` (all-day ends are exclusive)? */
const on = (o: Occurrence, day: string) =>
	o.start.slice(0, 10) <= day && (o.all_day ? o.end > day : o.end > `${day}T00:00:00`);
const byStart = (a: Occurrence, b: Occurrence) => a.start.localeCompare(b.start);

/** "Now", "in 20 min", "in 2 h 5 m", or `''` when it's over or far off. */
export function relative(o: Occurrence, nowLocal: string): string {
	if (o.start <= nowLocal) return o.end > nowLocal ? 'Now' : '';
	const mins = minutesBetween(nowLocal, o.start);
	if (mins < 1) return 'Starting';
	if (mins < 60) return `in ${mins} min`;
	const h = Math.floor(mins / 60);
	return h < 6 ? `in ${h} h${mins % 60 ? ` ${mins % 60} m` : ''}` : '';
}

/** How far through a running event we are, 0–1. */
export const progress = (o: Occurrence, nowLocal: string) =>
	Math.min(1, Math.max(0, minutesBetween(o.start, nowLocal) / Math.max(1, minutesBetween(o.start, o.end))));

export type LedePart = { text: string; em?: boolean };

export interface Day {
	allDay: Occurrence[];
	/** Today's timed events, in order. */
	timed: Occurrence[];
	tomorrow: Occurrence[];
	/** Where the "now" line goes in `timed`: before the first event not yet over. */
	nowIndex: number;
	/** The headline: what's on now or next. */
	lede: LedePart[];
	/** "4 events today · 2 still to come", or `''`. */
	tally: string;
}

/** Today (and tomorrow) from occurrences covering both days. */
export function dayOf(events: Occurrence[], today: string, nowLocal: string): Day {
	const tomorrowDay = addDays(today, 1);
	const allDay = events.filter((e) => e.all_day && on(e, today));
	const timed = events.filter((e) => !e.all_day && on(e, today)).sort(byStart);
	const tomorrow = events.filter((e) => on(e, tomorrowDay)).sort(byStart);
	const current = timed.find((e) => e.start <= nowLocal && e.end > nowLocal);
	const next = timed.find((e) => e.start > nowLocal);
	const remaining = timed.filter((e) => e.end > nowLocal).length;
	const i = timed.findIndex((e) => e.end > nowLocal);
	return {
		allDay,
		timed,
		tomorrow,
		nowIndex: i === -1 ? timed.length : i,
		lede: lede(current, next, timed, allDay, nowLocal),
		tally: tally(timed, allDay, remaining)
	};
}

function lede(
	current: Occurrence | undefined,
	next: Occurrence | undefined,
	timed: Occurrence[],
	allDay: Occurrence[],
	nowLocal: string
): LedePart[] {
	if (current)
		return [{ text: 'You’re in ' }, { text: title(current), em: true }, { text: ` until ${formatTime(current.end)}.` }];
	if (next) {
		const rel = relative(next, nowLocal);
		return [
			{ text: 'Next up: ' },
			{ text: title(next), em: true },
			{ text: rel ? `, ${rel}.` : ` at ${formatTime(next.start)}.` }
		];
	}
	if (timed.length) return [{ text: 'That’s everything for today.' }];
	if (allDay.length) return [{ text: 'No meetings today, just ' }, { text: title(allDay[0]), em: true }, { text: '.' }];
	return [{ text: 'A clear day. Nothing on the calendar.' }];
}

function tally(timed: Occurrence[], allDay: Occurrence[], remaining: number): string {
	const n = timed.length + allDay.length;
	if (!n) return '';
	const parts = [`${n} ${n === 1 ? 'event' : 'events'} today`];
	if (remaining && remaining < timed.length) parts.push(`${remaining} still to come`);
	return parts.join(' · ');
}
