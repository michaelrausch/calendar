// Settings for @event-calendar/core: how our events, tasks and working hours
// appear in the day, week, month and agenda views.

import { untrack } from 'svelte';
import type { Calendar } from '@event-calendar/core';

import { addDays, toDate, toLocal } from './dates.ts';
import { isOpen } from './todos.ts';
import type { Occurrence, Todo } from './types.ts';

export type View = 'today' | 'timeGridDay' | 'timeGridWeek' | 'dayGridMonth' | 'listWeek';
/** The views event-calendar renders (everything but the Today overview). */
export type CalView = Exclude<View, 'today'>;
export type DayOfWeek = 0 | 1 | 2 | 3 | 4 | 5 | 6;

/** Working hours; the rest of each day is shaded in the time grid. */
const DAY_START = '08:00:00';
const DAY_END = '18:00:00';

export const occOf = (e: Calendar.Event) => (e.extendedProps as { occ?: Occurrence }).occ;
export const taskOf = (e: Calendar.Event) => (e.extendedProps as { task?: Todo }).task;

/** Open tasks due in `[start, end)` as all-day chips. */
export function taskChips(
	todos: Todo[],
	start: Date,
	end: Date,
	colorOf: (id: string) => string
): Calendar.EventInput[] {
	const [from, to] = [toDate(start), toDate(end)];
	return todos
		.filter((t) => t.due && isOpen(t))
		.filter((t) => t.due!.slice(0, 10) >= from && t.due!.slice(0, 10) < to)
		.map((t) => {
			const day = t.due!.slice(0, 10);
			return {
				id: `task:${t.id}`,
				title: t.title,
				start: day,
				end: addDays(day, 1),
				allDay: true,
				editable: false,
				styles: [`--cal: ${colorOf(t.calendar)}`],
				classNames: ['task-chip'],
				extendedProps: { task: t }
			};
		});
}

/** Background events that shade the hours outside the working day. */
export function offHours(start: Date, end: Date): Calendar.EventInput[] {
	const out: Calendar.EventInput[] = [];
	for (let d = toDate(start); d < toDate(end); d = addDays(d, 1)) {
		const base = { display: 'background' as const, classNames: ['off-hours'] };
		out.push({ ...base, id: `oh-am-${d}`, start: `${d}T00:00:00`, end: `${d}T${DAY_START}` });
		out.push({ ...base, id: `oh-pm-${d}`, start: `${d}T${DAY_END}`, end: `${addDays(d, 1)}T00:00:00` });
	}
	return out;
}

/** One occurrence as the calendar shows it, in its calendar's `color`. */
export function occurrenceEvent(o: Occurrence, color: string | undefined): Calendar.EventInput {
	return {
		id: o.id,
		title: o.title || '(no title)',
		start: o.start,
		end: o.end,
		allDay: o.all_day,
		// Retiming a series (or one occurrence of it) arrives in Phase 5.
		editable: !o.recurring,
		styles: [`--cal: ${color ?? 'var(--accent)'}`],
		classNames: [...(o.status === 'CANCELLED' ? ['cancelled'] : []), ...(o.all_day ? ['all-day'] : [])],
		extendedProps: { occ: o }
	};
}

/** First day of the week from the browser locale (0 = Sunday), defaulting to Monday. */
export function localeFirstDay(): DayOfWeek {
	try {
		const locale = new Intl.Locale(navigator.language) as Intl.Locale & {
			getWeekInfo?: () => { firstDay: number };
			weekInfo?: { firstDay: number };
		};
		const info = locale.getWeekInfo?.() ?? locale.weekInfo;
		if (info) return (info.firstDay % 7) as DayOfWeek;
	} catch {
		/* older browsers */
	}
	return 1;
}

/** What the calendar asks of the page. */
export interface CalendarHooks {
	view: CalView;
	timeZone: string;
	firstDay: DayOfWeek;
	/** A range was selected or an empty slot clicked: start a new event there. */
	create(start: string, end: string, allDay: boolean): void;
	/** An event was dragged or resized; `revert` puts it back. */
	reschedule(event: Calendar.Event, revert: () => void, verb: string): void;
	click(event: Calendar.Event): void;
	/** The due-task chips for a range. */
	tasks(start: Date, end: Date): Calendar.EventInput[];
	/** The events for a range (shading included). */
	events(start: Date, end: Date): Promise<Calendar.EventInput[]>;
	loading(isLoading: boolean): void;
	/** The visible range or view changed. */
	shown(start: string, end: string, view: CalView): void;
	unselect(): void;
}

export function calendarOptions(h: CalendarHooks): Calendar.Options {
	const weekdayFmt = new Intl.DateTimeFormat(undefined, { weekday: 'short' });
	return {
		view: h.view,
		timeZone: h.timeZone,
		firstDay: h.firstDay,
		height: '100%',
		nowIndicator: true,
		dayMaxEvents: true,
		scrollTime: '07:00:00',
		slotHeight: 36,
		// Drag to move/resize, drag across empty time to create.
		editable: true,
		selectable: true,
		selectMinDistance: 5,
		eventDragMinDistance: 5,
		snapDuration: '00:15',
		select: (info: Calendar.SelectInfo) => {
			h.create(toLocal(info.start), toLocal(info.end), info.allDay);
			h.unselect();
		},
		dateClick: (info: Calendar.DateClickInfo) => {
			// A click on an empty slot: an hour there, or an all-day event in the month grid.
			const start = toLocal(info.date);
			const end = info.allDay
				? addDays(start.slice(0, 10), 1)
				: toLocal(new Date(info.date.getTime() + 60 * 60 * 1000));
			h.create(start, end, info.allDay);
		},
		eventDrop: (info: Calendar.EventDropInfo) => h.reschedule(info.event, info.revert, 'Moved'),
		eventResize: (info: Calendar.EventResizeInfo) => h.reschedule(info.event, info.revert, 'Resized'),
		headerToolbar: { start: '', center: '', end: '' },
		// Small weekday over a big day number; only static, locale-formatted text goes into the HTML.
		dayHeaderFormat: (d: Date) => ({
			html: `<span class="dh-wd">${weekdayFmt.format(d)}</span><span class="dh-num">${d.getDate()}</span>`
		}),
		views: {
			dayGridMonth: { dayHeaderFormat: { weekday: 'short' } },
			listWeek: { dayHeaderFormat: { weekday: 'long', day: 'numeric', month: 'long' } }
		},
		slotLabelFormat: { hour: 'numeric' },
		eventTimeFormat: { hour: 'numeric', minute: '2-digit' },
		eventSources: [
			// Sources read the page's state with `untrack`: the calendar calls them inside
			// its own reactive context, and tracked reads would make it refetch on every change.
			{ events: (info: Calendar.FetchInfo) => untrack(() => h.tasks(info.start, info.end)) },
			{ events: (info: Calendar.FetchInfo) => untrack(() => h.events(info.start, info.end)) }
		],
		loading: (isLoading: boolean) => h.loading(isLoading),
		datesSet: (info: Calendar.DatesSetInfo) =>
			h.shown(toLocal(info.start), toLocal(info.end), info.view.type as CalView),
		eventClick: (info: Calendar.EventClickInfo) => h.click(info.event)
	};
}
