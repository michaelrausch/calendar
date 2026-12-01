<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { Calendar, DayGrid, Interaction, List, TimeGrid } from '@event-calendar/core';
	import '@event-calendar/core/index.css';

	import { api, ApiError, whenUnauthorized } from '#lib/api.ts';
	import SignIn from '#lib/components/SignIn.svelte';
	import { calendarColor } from '#lib/colors.ts';
	import {
		addDays,
		formatDate,
		formatTime,
		isDateOnly,
		toDate,
		toLocal,
		todayIn,
		zonedTime
	} from '#lib/dates.ts';
	import type { CalendarInfo, Me, Occurrence, Todo, Weather } from '#lib/types.ts';
	import CalendarHeader, { type CalView, type View } from '#lib/components/CalendarHeader.svelte';
	import TodayView from '#lib/components/TodayView.svelte';
	import CalendarList from '#lib/components/CalendarList.svelte';
	import EventDetails from '#lib/components/EventDetails.svelte';
	import MiniMonth from '#lib/components/MiniMonth.svelte';
	import TaskList from '#lib/components/TaskList.svelte';
	import TodayCard from '#lib/components/TodayCard.svelte';
	import EventEditor from '#lib/components/EventEditor.svelte';
	import Toasts from '#lib/components/Toasts.svelte';
	import { draftBody, draftForRange, draftFromOccurrence, type Draft } from '#lib/draft.ts';
	import { toast } from '#lib/toasts.svelte.ts';
	import { DARK_DAY_SKY, greeting, phaseAt, skyAt, sunTimes, type Phase } from '#lib/sun.ts';
	import TaskEditor from '#lib/components/TaskEditor.svelte';
	import type { Completed, TodoBody } from '#lib/api.ts';
	import type { QuickAdd } from '#lib/quickadd.ts';

	const store = {
		get: <T,>(key: string, fallback: T): T => {
			try {
				const v = localStorage.getItem(key);
				return v === null ? fallback : (JSON.parse(v) as T);
			} catch {
				return fallback;
			}
		},
		set: (key: string, value: unknown) => localStorage.setItem(key, JSON.stringify(value))
	};

	let me = $state<Me | null>(null);
	let calendars = $state<CalendarInfo[]>([]);
	let error = $state<string | null>(null);
	let signedOut = $state(false);
	/** No session (first visit, or it expired): show the sign-in page. */
	let needsLogin = $state(false);

	const hidden = new SvelteSet<string>(store.get<string[]>('hiddenCalendars', []));
	let showTasks = $state(store.get('showTasks', true));
	let showSidebar = $state(false); // only matters on narrow screens
	let showCompleted = $state(store.get('showCompleted', false));

	let todos = $state<Todo[]>([]);
	let todayEvents = $state<Occurrence[]>([]);
	let loadingTodos = $state(false);
	let loadingEvents = $state(false);
	let selected = $state<Occurrence | null>(null);
	let draft = $state<Draft | null>(null);
	let editingTask = $state<Todo | null>(null);
	/** Tasks shown as ticked while their completion is being saved. */
	const completing = new SvelteSet<string>();
	let tasksOnCalendar = $state(store.get('tasksOnCalendar', true));
	/** The last calendar view (day/week/month/agenda), what event-calendar shows. */
	let calView = $state<CalView>(((v) => (v === 'today' ? 'timeGridWeek' : v))(store.get<View>('view', 'timeGridWeek')));
	/** The app opens on the Today overview. */
	let showToday = $state(true);
	const view = $derived<View>(showToday ? 'today' : calView);
	let weather = $state<Weather | null>(null);
	let weatherFailed = $state(false);
	let weatherAt = 0;
	let range = $state({ start: toDate(new Date()), end: addDays(toDate(new Date()), 7) });

	// Ticks every 30s so "today", "up next" and relative times stay current.
	let now = $state(Date.now());
	const today = $derived.by(() => {
		void now;
		return me ? todayIn(me.timezone) : toDate(new Date());
	});

	const eventCalendars = $derived(calendars.filter((c) => c.components.includes('event')));
	const taskOnlyCalendars = $derived(calendars.filter((c) => !c.components.includes('event')));
	const taskCalendars = $derived(calendars.filter((c) => c.components.includes('todo')));
	const openTaskCount = $derived(todos.filter((t) => t.status !== 'COMPLETED' && t.status !== 'CANCELLED').length);
	/** "Michael's Calendar", from the first name in the identity provider's profile. */
	const appTitle = $derived.by(() => {
		const first = me?.name?.trim().split(/\s+/)[0];
		if (!first) return 'Calendar';
		return `${first}${first.endsWith('s') ? '’' : '’s'} Calendar`;
	});
	/** "Good evening, Michael" in the top bar; follows the time-of-day preview too. */
	const headerGreeting = $derived.by(() => {
		const first = me?.name?.trim().split(/\s+/)[0];
		const hello = greeting(skyClock.hour);
		return first ? `${hello}, ${first}` : me ? hello : 'Calendar';
	});
	const initials = $derived(
		(me?.name ?? me?.email ?? '?')
			.split(/[\s@.]+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((p) => p[0]!.toUpperCase())
			.join('')
	);

	function colorOf(id: string): string {
		const i = calendars.findIndex((c) => c.id === id);
		return calendarColor(calendars[i], Math.max(i, 0));
	}
	const calendarName = (id: string) => calendars.find((c) => c.id === id)?.name ?? id;
	const isVisible = (id: string) => !hidden.has(id);
	const visibleEventCalendars = () => eventCalendars.map((c) => c.id).filter(isVisible);

	/** First day of the week from the browser locale (0 = Sunday), defaulting to Monday. */
	function localeFirstDay(): 0 | 1 | 2 | 3 | 4 | 5 | 6 {
		try {
			const locale = new Intl.Locale(navigator.language) as Intl.Locale & {
				getWeekInfo?: () => { firstDay: number };
				weekInfo?: { firstDay: number };
			};
			const info = locale.getWeekInfo?.() ?? locale.weekInfo;
			if (info) return (info.firstDay % 7) as 0 | 1 | 2 | 3 | 4 | 5 | 6;
		} catch {
			/* older browsers */
		}
		return 1;
	}
	const firstDay = localeFirstDay();

	// The bound component instance exposes the `Calendar` methods (refetchEvents, gotoDate, …),
	// but its declared component type doesn't say so.
	let ec: unknown = $state();
	const cal = () => ec as Calendar | undefined;

	let options = $state<Calendar.Options | null>(null);
	const weekdayFmt = new Intl.DateTimeFormat(undefined, { weekday: 'short' });
	const occOf = (e: Calendar.Event) => (e.extendedProps as { occ?: Occurrence }).occ;
	const taskOf = (e: Calendar.Event) => (e.extendedProps as { task?: Todo }).task;

	function taskChips(start: Date, end: Date): Calendar.EventInput[] {
		if (!tasksOnCalendar) return [];
		const [from, to] = [toDate(start), toDate(end)];
		return todos
			.filter((t) => t.due && t.status !== 'COMPLETED' && t.status !== 'CANCELLED')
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

	/** Working hours; the rest of each day is shaded in the time grid. */
	const DAY_START = '08:00:00';
	const DAY_END = '18:00:00';

	/** Background events that shade the hours outside the working day. */
	function offHours(start: Date, end: Date): Calendar.EventInput[] {
		const out: Calendar.EventInput[] = [];
		for (let d = toDate(start); d < toDate(end); d = addDays(d, 1)) {
			const base = { display: 'background' as const, classNames: ['off-hours'] };
			out.push({ ...base, id: `oh-am-${d}`, start: `${d}T00:00:00`, end: `${d}T${DAY_START}` });
			out.push({ ...base, id: `oh-pm-${d}`, start: `${d}T${DAY_END}`, end: `${addDays(d, 1)}T00:00:00` });
		}
		return out;
	}

	// ---- the theme follows the sun ----

	/** Hour and minute right now in the configured zone. */
	const clock = $derived.by(() => {
		const parts = new Intl.DateTimeFormat('en-GB', {
			timeZone: me?.timezone,
			hour: '2-digit',
			minute: '2-digit',
			hourCycle: 'h23'
		}).formatToParts(new Date(now));
		const get = (t: string) => Number(parts.find((p) => p.type === t)?.value ?? 0);
		return { hour: get('hour'), minute: get('minute') };
	});
	/** Time-of-day preview (minutes after midnight) from the sky slider; `null` = live. */
	let previewMinutes = $state<number | null>(null);
	let skyOpen = $state(false);
	/** The moment the theme and greeting are computed for. */
	const skyMoment = $derived(
		previewMinutes === null || !me ? new Date(now) : zonedTime(today, previewMinutes, me.timezone)
	);
	const skyClock = $derived(
		previewMinutes === null ? clock : { hour: Math.floor(previewMinutes / 60), minute: previewMinutes % 60 }
	);
	/** Follow the sun, or stay dark all day (dawn and day get the night theme; dusk keeps its own). */
	let themeMode = $state<'auto' | 'dark'>(store.get('themeMode', 'auto'));
	function setThemeMode(m: 'auto' | 'dark') {
		themeMode = m;
		store.set('themeMode', m);
	}
	const sunPhase = $derived<Phase>(phaseAt(skyMoment, me?.location ?? null, skyClock));
	const forcedDark = $derived(themeMode === 'dark' && (sunPhase === 'day' || sunPhase === 'dawn'));
	const phase = $derived<Phase>(forcedDark ? 'night' : sunPhase);
	$effect(() => {
		document.documentElement.dataset.theme = phase;
	});
	const sky = $derived(forcedDark ? DARK_DAY_SKY : skyAt(skyMoment, me?.location ?? null, skyClock));
	$effect(() => {
		const root = document.documentElement.style;
		root.setProperty('--sky-top', sky[0]);
		root.setProperty('--sky-mid', sky[1]);
		root.setProperty('--sky-low', sky[2]);
		// For theme-boot.js, so the next load opens in this theme without a flash.
		if (previewMinutes === null) store.set('sky', { theme: phase, sky, at: Date.now() });
	});
	// Fade theme changes only after the first one has painted.
	$effect(() => {
		const id = requestAnimationFrame(() =>
			requestAnimationFrame(() => document.documentElement.classList.add('theme-ready'))
		);
		return () => cancelAnimationFrame(id);
	});
	const sun = $derived(me?.location ? sunTimes(new Date(now), me.location) : null);
	const minutesLabel = (m: number) =>
		new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(
			new Date(2000, 0, 1, Math.floor(m / 60), m % 60)
		);
	const skyLabel = $derived.by(() => {
		const name = { dawn: 'Dawn', day: 'Day', dusk: 'Dusk', night: 'Night' }[phase];
		if (!sun) return `${name} · set a location in the config for real sunrise and sunset`;
		const t = (d: Date) =>
			new Intl.DateTimeFormat(undefined, { timeZone: me?.timezone, hour: 'numeric', minute: '2-digit' }).format(d);
		return `${name} · sunrise ${t(sun.sunrise)}, sunset ${t(sun.sunset)}`;
	});

	function buildOptions(timeZone: string): Calendar.Options {
		return {
			view: calView,
			timeZone,
			firstDay,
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
				openCreate(toLocal(info.start), toLocal(info.end), info.allDay);
				cal()?.unselect();
			},
			dateClick: (info: Calendar.DateClickInfo) => {
				// A click on an empty slot: an hour there, or an all-day event in the month grid.
				const start = toLocal(info.date);
				const end = info.allDay
					? addDays(start.slice(0, 10), 1)
					: toLocal(new Date(info.date.getTime() + 60 * 60 * 1000));
				openCreate(start, end, info.allDay);
			},
			eventDrop: (info: Calendar.EventDropInfo) => reschedule(info.event, info.revert, 'Moved'),
			eventResize: (info: Calendar.EventResizeInfo) => reschedule(info.event, info.revert, 'Resized'),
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
				// Due tasks as all-day chips; built from the task list already loaded.
				// Sources read our state with `untrack`: the calendar calls them inside its own
				// reactive context, and tracked reads would make it refetch on every change.
				{ events: (info: Calendar.FetchInfo) => untrack(() => taskChips(info.start, info.end)) },
				{
					events: async (info: Calendar.FetchInfo) => {
						const ids = untrack(visibleEventCalendars);
						const shading = offHours(info.start, info.end);
						if (!ids.length) return shading;
						try {
							const occ = await api.events(toLocal(info.start), toLocal(info.end), ids);
							error = null;
							const color = untrack(() => new Map(calendars.map((c) => [c.id, colorOf(c.id)])));
							return [...shading, ...occ.map((o) => ({
								id: o.id,
								title: o.title || '(no title)',
								start: o.start,
								end: o.end,
								allDay: o.all_day,
								// Retiming a series (or one occurrence of it) arrives in Phase 5.
								editable: !o.recurring,
								styles: [`--cal: ${color.get(o.calendar) ?? 'var(--accent)'}`],
								classNames: [
									...(o.status === 'CANCELLED' ? ['cancelled'] : []),
									...(o.all_day ? ['all-day'] : [])
								],
								extendedProps: { occ: o }
							}))];
						} catch (e) {
							error = describe(e, 'Could not load events');
							return shading;
						}
					}
				}
			],
			loading: (isLoading: boolean) => (loadingEvents = isLoading),
			datesSet: (info: Calendar.DatesSetInfo) => {
				range = { start: toLocal(info.start), end: toLocal(info.end) };
				calView = info.view.type as CalView;
				store.set('view', calView);
			},
			eventClick: (info: Calendar.EventClickInfo) => {
				const task = taskOf(info.event);
				if (task) editingTask = task;
				else selected = occOf(info.event) ?? null;
			}
		};
	}

	// ---- creating, editing, deleting ----

	/** The calendar new events go into: the last one used, if it's still visible. */
	function defaultCalendar(): string | undefined {
		const visible = eventCalendars.filter((c) => isVisible(c.id));
		const last = store.get<string | null>('lastCalendar', null);
		return (visible.find((c) => c.id === last) ?? visible[0] ?? eventCalendars[0])?.id;
	}

	function openCreate(start: string, end: string, allDay: boolean) {
		const calendar = defaultCalendar();
		if (!calendar) {
			toast('There is no calendar to add events to.', 'error');
			return;
		}
		selected = null;
		draft = draftForRange(calendar, start, end, allDay);
	}

	/** "New" button: the next whole hour today, or 9am on the first day shown. */
	function openCreateDefault() {
		const viewingToday = today >= range.start.slice(0, 10) && today < range.end.slice(0, 10);
		const day = viewingToday ? today : range.start.slice(0, 10);
		const hour = viewingToday ? Math.min(new Date(now).getHours() + 1, 22) : 9;
		const at = (h: number) => `${day}T${String(h).padStart(2, '0')}:00:00`;
		openCreate(at(hour), at(hour + 1), false);
	}

	function openEdit(o: Occurrence) {
		selected = null;
		draft = draftFromOccurrence(o);
	}

	/** After any change: reload what's on screen. */
	async function reloadEvents() {
		cal()?.refetchEvents();
		await loadToday();
	}

	/** Turn an API failure into a message; a conflict also reloads, since our copy is stale. */
	function failure(e: unknown, what: string): string {
		if (e instanceof ApiError && e.status === 409) {
			reloadEvents();
			loadTodos();
			return 'This was changed somewhere else. It has been reloaded; try again.';
		}
		return describe(e, what);
	}

	async function saveDraft(d: Draft) {
		try {
			if (d.mode === 'create') {
				await api.createEvent(d.calendar, draftBody(d));
				store.set('lastCalendar', d.calendar);
				toast(`Created “${d.title.trim() || 'Untitled'}”`, 'success');
			} else {
				const o = d.original!;
				await api.updateEvent(o.calendar, o.resource, o.etag, draftBody(d));
				toast('Saved', 'success');
			}
		} catch (e) {
			throw new Error(failure(e, 'Could not save'));
		}
		draft = null;
		await reloadEvents();
	}

	async function deleteOccurrence(o: { calendar: string; resource: string; etag: string | null; title: string }) {
		try {
			await api.deleteEvent(o.calendar, o.resource, o.etag);
		} catch (e) {
			throw new Error(failure(e, 'Could not delete'));
		}
		toast(`Deleted “${o.title || 'Untitled'}”`, 'success');
		selected = null;
		draft = null;
		await reloadEvents();
	}

	async function deleteFromDetails(o: Occurrence) {
		try {
			await deleteOccurrence(o);
		} catch (e) {
			toast(e instanceof Error ? e.message : String(e), 'error');
		}
	}

	async function shareFromDetails(o: Occurrence) {
		try {
			const r = await api.shareEvent(o.calendar, o.resource, o.etag);
			if (selected?.id === o.id) selected = { ...o, etag: r.etag, share_url: r.url };
			toast('Share link created and copied', 'success');
		} catch (e) {
			toast(failure(e, 'Could not share'), 'error');
		}
		await reloadEvents();
	}

	async function unshareFromDetails(o: Occurrence) {
		try {
			const r = await api.unshareEvent(o.calendar, o.resource, o.etag);
			if (selected?.id === o.id) selected = { ...o, etag: r.etag, share_url: null };
			toast('Stopped sharing. The old link no longer works.', 'success');
		} catch (e) {
			toast(failure(e, 'Could not stop sharing'), 'error');
		}
		await reloadEvents();
	}

	async function deleteDraft(d: Draft) {
		const o = d.original!;
		await deleteOccurrence({ ...o, title: d.title });
	}

	/** Persist a drag or resize; put the event back if the server says no. */
	async function reschedule(event: Calendar.Event, revert: () => void, verb: string) {
		const o = occOf(event);
		if (!o) return revert();
		const start = event.allDay ? toDate(event.start) : toLocal(event.start).slice(0, 16);
		const end = event.allDay
			? toDate(event.end ?? new Date(event.start.getTime() + 86_400_000))
			: toLocal(event.end ?? event.start).slice(0, 16);
		try {
			await api.updateEvent(o.calendar, o.resource, o.etag, { start, end });
			toast(`${verb} “${o.title || 'Untitled'}”`, 'success');
		} catch (e) {
			revert();
			toast(failure(e, `Could not save`), 'error');
		}
		await reloadEvents();
	}

	// ---- tasks ----

	/** The list quick-add uses: the last one used, if it's still visible. */
	const defaultTaskList = $derived.by(() => {
		const visible = taskCalendars.filter((c) => isVisible(c.id));
		const last = store.get<string | null>('lastTaskList', null);
		return (visible.find((c) => c.id === last) ?? visible[0] ?? taskCalendars[0])?.id;
	});

	/** Wall-clock now in the configured zone, for quick-add's "5pm". */
	const quickNow = $derived({ date: today, hour: clock.hour, minute: clock.minute });

	const dueText = (due: string) =>
		isDateOnly(due) ? formatDate(due) : `${formatDate(due)}, ${formatTime(due)}`;

	async function addTask(q: QuickAdd, list: string) {
		const body: TodoBody = { title: q.title };
		if (q.due) body.due = q.due;
		if (q.priority) body.priority = q.priority;
		try {
			await api.createTodo(list, body);
		} catch (e) {
			toast(failure(e, 'Could not add the task'), 'error');
			throw e;
		}
		store.set('lastTaskList', list);
		toast(`Added “${q.title}”${q.due ? ` · due ${dueText(q.due)}` : ''}`, 'success');
		await loadTodos();
	}

	async function toggleTask(t: Todo) {
		const done = t.status !== 'COMPLETED';
		if (done) completing.add(t.id);
		try {
			const r = await api.completeTodo(t.calendar, t.resource, t.etag, done);
			if (r.result === 'advanced') {
				toast(`“${t.title}” is next due ${r.next_due ? dueText(r.next_due) : 'later'}`, 'success');
			} else if (r.result === 'completed') {
				toast(`Done: “${t.title}”`, 'success', { label: 'Undo', run: () => undoComplete(r) });
			}
			// Let the tick show before the row leaves the list.
			if (done) await new Promise((resolve) => setTimeout(resolve, 450));
		} catch (e) {
			toast(failure(e, 'Could not update the task'), 'error');
		} finally {
			completing.delete(t.id);
		}
		await loadTodos();
	}

	async function undoComplete(r: Completed) {
		try {
			let etag = r.etag;
			if (!etag) {
				const all = await api.todos([r.calendar], 'all');
				etag = all.find((t) => t.resource === r.resource)?.etag ?? null;
			}
			await api.completeTodo(r.calendar, r.resource, etag, false);
		} catch (e) {
			toast(failure(e, 'Could not undo'), 'error');
		}
		await loadTodos();
	}

	async function saveTask(t: Todo, body: TodoBody & { calendar?: string }) {
		if (Object.keys(body).length) {
			try {
				await api.updateTodo(t.calendar, t.resource, t.etag, body);
			} catch (e) {
				throw new Error(failure(e, 'Could not save'));
			}
			toast('Saved', 'success');
		}
		editingTask = null;
		await loadTodos();
	}

	async function deleteTask(t: Todo) {
		try {
			await api.deleteTodo(t.calendar, t.resource, t.etag);
		} catch (e) {
			throw new Error(failure(e, 'Could not delete'));
		}
		toast(`Deleted “${t.title}”`, 'success');
		editingTask = null;
		await loadTodos();
	}

	function setTasksOnCalendar(show: boolean) {
		tasksOnCalendar = show;
		store.set('tasksOnCalendar', show);
		cal()?.refetchEvents();
	}

	function describe(e: unknown, what: string): string {
		return `${what}: ${e instanceof ApiError || e instanceof Error ? e.message : String(e)}`;
	}

	/** Some clients leave a raw collection id as the name ("DEFAULT_TASK_CALENDAR_NAME"); make it readable. */
	function displayName(name: string): string {
		if (!/^[A-Z0-9_]+$/.test(name) || !name.includes('_')) return name;
		const words = name
			.toLowerCase()
			.split('_')
			.filter((w) => w && w !== 'default' && w !== 'name' && w !== 'calendar');
		const text = words.join(' ') || 'calendar';
		if (text === 'task') return 'Tasks';
		return text[0].toUpperCase() + text.slice(1);
	}

	async function loadCalendars() {
		try {
			calendars = (await api.calendars()).map((c) => ({ ...c, name: displayName(c.name) }));
			error = null;
		} catch (e) {
			error = describe(e, 'Could not load calendars');
		}
	}

	async function loadTodos() {
		const ids = taskCalendars.map((c) => c.id).filter(isVisible);
		if (!ids.length) {
			todos = [];
			cal()?.refetchEvents();
			return;
		}
		loadingTodos = true;
		try {
			todos = await api.todos(ids, showCompleted ? 'all' : 'open');
			if (tasksOnCalendar) cal()?.refetchEvents();
		} catch (e) {
			error = describe(e, 'Could not load tasks');
		} finally {
			loadingTodos = false;
		}
	}

	async function loadToday() {
		const ids = visibleEventCalendars();
		if (!ids.length) {
			todayEvents = [];
			return;
		}
		try {
			// Today and tomorrow, so the card can preview tomorrow once today is done.
			todayEvents = await api.events(today, addDays(today, 2), ids);
		} catch {
			/* the main calendar reports errors */
		}
	}

	let lastRefresh = 0;
	async function refresh() {
		lastRefresh = Date.now();
		await loadCalendars();
		if (!tasksOnCalendar) cal()?.refetchEvents(); // otherwise loadTodos does it
		await Promise.all([loadTodos(), loadToday(), loadWeather()]);
	}

	function toggle(id: string) {
		if (hidden.has(id)) hidden.delete(id);
		else hidden.add(id);
		store.set('hiddenCalendars', [...hidden]);
		const c = calendars.find((c) => c.id === id);
		if (c?.components.includes('event')) {
			cal()?.refetchEvents();
			loadToday();
		}
		if (c?.components.includes('todo')) loadTodos();
	}

	function setView(v: View) {
		if (v === 'today') {
			showToday = true;
			loadWeather();
			return;
		}
		showToday = false;
		cal()?.setOption('view', v);
	}

	/** The forecast, refreshed at most every ten minutes (the server caches too). */
	async function loadWeather(force = false) {
		if (!me?.location || (!force && Date.now() - weatherAt < 10 * 60_000)) return;
		weatherAt = Date.now();
		try {
			weather = await api.weather();
			weatherFailed = false;
		} catch {
			// Keep any forecast we already have; retry in a minute rather than on every tick.
			weatherFailed = !weather;
			weatherAt = Date.now() - 9 * 60_000;
		}
	}

	function setShowCompleted(show: boolean) {
		showCompleted = show;
		store.set('showCompleted', show);
		loadTodos();
	}

	function toggleTasks() {
		showTasks = !showTasks;
		store.set('showTasks', showTasks);
	}

	async function logout() {
		await api.logout().catch(() => {});
		signedOut = true;
	}

	function onkeydown(e: KeyboardEvent) {
		const target = e.target as HTMLElement;
		if (e.metaKey || e.ctrlKey || e.altKey || selected || draft || editingTask) return;
		if (target.closest('input, textarea, select, [contenteditable]')) return;
		const actions: Record<string, () => void> = {
			ArrowLeft: () => !showToday && cal()?.prev(),
			ArrowRight: () => !showToday && cal()?.next(),
			t: () => !showToday && cal()?.gotoDate(today),
			h: () => setView('today'),
			d: () => setView('timeGridDay'),
			w: () => setView('timeGridWeek'),
			m: () => setView('dayGridMonth'),
			a: () => setView('listWeek'),
			r: () => refresh(),
			n: () => openCreateDefault(),
			c: () => openCreateDefault()
		};
		// 1–9 open the Today view's shortcuts.
		const link = showToday && /^[1-9]$/.test(e.key) ? me?.shortcuts?.[Number(e.key) - 1] : undefined;
		if (link) {
			e.preventDefault();
			window.open(link.url, '_blank', 'noopener,noreferrer');
			return;
		}
		const action = actions[e.key];
		if (action) {
			e.preventDefault();
			action();
		}
	}

	onMount(() => {
		whenUnauthorized(() => (needsLogin = true));
		(async () => {
			try {
				me = await api.me();
			} catch (e) {
				// A 401 already switched to the sign-in page.
				if (!(e instanceof ApiError && e.status === 401)) error = describe(e, 'Could not reach the server');
				return;
			}
			await loadCalendars();
			options = buildOptions(me.timezone);
			await Promise.all([loadTodos(), loadToday(), loadWeather(true)]);
			lastRefresh = Date.now();
		})();

		let lastDay = today;
		const tick = setInterval(() => {
			now = Date.now();
			if (showToday) loadWeather();
			if (today !== lastDay) {
				lastDay = today;
				loadToday();
			}
		}, 30_000);
		// Pick up changes made from other devices when coming back to the tab.
		const onVisible = () => {
			if (document.visibilityState === 'visible' && me && Date.now() - lastRefresh > 30_000) refresh();
		};
		document.addEventListener('visibilitychange', onVisible);
		return () => {
			clearInterval(tick);
			document.removeEventListener('visibilitychange', onVisible);
		};
	});
</script>

<svelte:window {onkeydown} />
<svelte:head><title>{appTitle}</title></svelte:head>

<!-- Title first, so even a 15-minute event shows what it is. -->
{#snippet eventContent(info: Calendar.EventContentInfo)}
	{@const o = occOf(info.event)}
	{@const task = taskOf(info.event)}
	{#if task}
		<div class="evc task">
			<span class="ring" aria-hidden="true"></span>
			<span class="ev-title">{task.title}</span>
			{#if task.due && !isDateOnly(task.due)}<span class="ev-time">{formatTime(task.due)}</span>{/if}
		</div>
	{:else if o}
	<div class="evc">
		<span class="ev-title">{o.recurring ? '↻ ' : ''}{o.title || '(no title)'}</span>
		{#if info.timeText && !o.all_day}<span class="ev-time">{info.timeText}</span>{/if}
		{#if o.location && info.view.type === 'timeGridWeek'}<span class="ev-loc">{o.location}</span>{/if}
	</div>
	{/if}
{/snippet}

{#if signedOut || needsLogin}
	<SignIn greeting={greeting(skyClock.hour)} {now} farewell={signedOut} />
{:else if !me && !error}
	<!-- Checking the session: show nothing rather than flash the sign-in page. -->
{:else}
	<div class="app">
		<header class="top">
			<button
				type="button"
				class="icon only-narrow"
				aria-label="Show calendars"
				onclick={() => (showSidebar = !showSidebar)}
			>
				<svg viewBox="0 0 16 16"><path d="M2 4h12M2 8h12M2 12h12" /></svg>
			</button>
			<div class="brand">
				<span class="logo" aria-hidden="true"></span>
				<span class="wordmark">{headerGreeting}</span>
			</div>
			<div class="loading" class:on={loadingEvents || loadingTodos} aria-hidden="true"></div>
			<div class="spacer"></div>
			<div class="sky-wrap">
				<button
					type="button"
					class="sky {phase}"
					class:previewing={previewMinutes !== null}
					title="{skyLabel} · click to preview other times"
					aria-label="{skyLabel}. Preview other times of day"
					aria-expanded={skyOpen}
					onclick={() => (skyOpen = !skyOpen)}
				>
					{#if phase === 'day'}
						<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="3" /><path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1 1M11.6 11.6l1 1M3.4 12.6l1-1M11.6 4.4l1-1" /></svg>
					{:else if phase === 'night'}
						<svg viewBox="0 0 16 16"><path d="M13.5 9.5A5.5 5.5 0 0 1 6.5 2.5a5.5 5.5 0 1 0 7 7Z" /></svg>
					{:else}
						<!-- Sun on the horizon -->
						<svg viewBox="0 0 16 16"><path d="M4.5 11a3.5 3.5 0 0 1 7 0M1.5 11h13M8 3.5V5.5M3.2 6.2l1.2 1.2M12.8 6.2l-1.2 1.2M3 13.5h10" /></svg>
					{/if}
				</button>
				{#if skyOpen}
					<div class="sky-panel" role="dialog" aria-label="Preview time of day">
						<div class="sky-head">
							<span class="sky-time">{minutesLabel(previewMinutes ?? skyClock.hour * 60 + skyClock.minute)}</span>
							<span class="sky-phase">{phase}</span>
							{#if previewMinutes !== null}<span class="sky-badge">Preview</span>{/if}
						</div>
						<input
							type="range"
							min="0"
							max="1425"
							step="15"
							value={previewMinutes ?? skyClock.hour * 60 + skyClock.minute - ((skyClock.hour * 60 + skyClock.minute) % 15)}
							oninput={(e) => (previewMinutes = Number(e.currentTarget.value))}
							aria-label="Time of day"
						/>
						<div class="sky-scale" aria-hidden="true"><span>12am</span><span>6am</span><span>12pm</span><span>6pm</span><span>12am</span></div>
						<p class="sky-note">{skyLabel}</p>
						<div class="sky-mode" role="radiogroup" aria-label="Theme">
							<button
								type="button"
								role="radio"
								aria-checked={themeMode === 'auto'}
								class:on={themeMode === 'auto'}
								onclick={() => setThemeMode('auto')}>Follow the sun</button
							>
							<button
								type="button"
								role="radio"
								aria-checked={themeMode === 'dark'}
								class:on={themeMode === 'dark'}
								onclick={() => setThemeMode('dark')}>Always dark</button
							>
						</div>
						<div class="sky-actions">
							<button type="button" class="btn" disabled={previewMinutes === null} onclick={() => (previewMinutes = null)}>
								Back to now
							</button>
							<button type="button" class="btn" onclick={() => (skyOpen = false)}>Close</button>
						</div>
					</div>
				{/if}
			</div>
			<button type="button" class="icon" title="Refresh (R)" aria-label="Refresh" onclick={refresh}>
				<svg viewBox="0 0 16 16"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2.5v3h-3" /></svg>
			</button>
			<button type="button" class="btn" class:active={showTasks} onclick={toggleTasks}>
				<svg viewBox="0 0 16 16"><path d="m3 8.5 3 3 7-7" /></svg>
				Tasks
				{#if openTaskCount}<span class="badge">{openTaskCount}</span>{/if}
			</button>
			{#if me}
				<div class="user">
					<span class="avatar" title={me.email ?? ''}>{initials}</span>
					<button type="button" class="link" onclick={logout}>Sign out</button>
				</div>
			{/if}
		</header>

		{#if error}
			<div class="error" role="alert">
				<span>{error}</span>
				<button type="button" class="btn" onclick={refresh}>Try again</button>
			</div>
		{/if}

		<div class="main" class:with-tasks={showTasks}>
			<aside class="sidebar panel" class:open={showSidebar}>
				{#if me && !showToday}
					<TodayCard
						{today}
						timezone={me.timezone}
						events={todayEvents}
						{now}
						{colorOf}
						onopen={(o) => (selected = o)}
					/>
				{/if}
				<MiniMonth
					{today}
					rangeStart={showToday ? today : range.start}
					rangeEnd={showToday ? addDays(today, 1) : range.end}
					{firstDay}
					onpick={(d) => {
						if (showToday) setView(calView);
						cal()?.gotoDate(d);
						showSidebar = false;
					}}
				/>
				<CalendarList title="Calendars" calendars={eventCalendars} {colorOf} {isVisible} ontoggle={toggle} />
				<CalendarList title="Task lists" calendars={taskOnlyCalendars} {colorOf} {isVisible} ontoggle={toggle} />
				{#if me}<p class="tz">Times shown in {me.timezone.replaceAll('_', ' ')}</p>{/if}
			</aside>

			<section class="calendar panel">
				{#if options}
					<CalendarHeader
						{view}
						rangeStart={range.start}
						rangeEnd={range.end}
						{today}
						onprev={() => cal()?.prev()}
						onnext={() => cal()?.next()}
						ontoday={() => cal()?.gotoDate(today)}
						onview={setView}
						onnew={openCreateDefault}
					/>
					{#if showToday && me}
						<TodayView
							{today}
							timezone={me.timezone}
							{now}
							events={todayEvents}
							{todos}
							{weather}
							{weatherFailed}
							hasLocation={!!me.location}
							shortcuts={me.shortcuts ?? []}
							{completing}
							{colorOf}
							onopen={(o) => (selected = o)}
							onopentask={(t) => (editingTask = t)}
							oncomplete={toggleTask}
							oncreate={openCreateDefault}
						/>
					{/if}
					<!-- Kept mounted while Today shows, so switching back is instant and keeps its place. -->
					<div class="ec-wrap" class:away={showToday}>
						<Calendar bind:this={ec} plugins={[DayGrid, TimeGrid, List, Interaction]} {options} {eventContent} />
					</div>
				{:else if !error}
					<div class="placeholder"><span class="pulse"></span></div>
				{/if}
			</section>

			{#if showTasks}
				<aside class="tasks panel">
					<TaskList
						{todos}
						{today}
						now={quickNow}
						loading={loadingTodos}
						{showCompleted}
						lists={taskCalendars}
						defaultList={defaultTaskList}
						{completing}
						{colorOf}
						{tasksOnCalendar}
						onshowcompleted={setShowCompleted}
						ontasksoncalendar={setTasksOnCalendar}
						oncomplete={toggleTask}
						onopen={(t) => (editingTask = t)}
						onadd={addTask}
					/>
				</aside>
			{/if}
		</div>
	</div>

	<EventDetails
		event={selected}
		{calendarName}
		{colorOf}
		onclose={() => (selected = null)}
		onedit={openEdit}
		ondelete={deleteFromDetails}
		onshare={shareFromDetails}
		onunshare={unshareFromDetails}
	/>
	<EventEditor
		{draft}
		calendars={eventCalendars}
		{colorOf}
		onclose={() => (draft = null)}
		onsave={saveDraft}
		ondelete={deleteDraft}
	/>
	<TaskEditor
		task={editingTask}
		lists={taskCalendars}
		{colorOf}
		onclose={() => (editingTask = null)}
		onsave={saveTask}
		ondelete={deleteTask}
	/>
	<Toasts />
{/if}

<style>
	.app {
		/* A column, not grid rows: the error banner comes and goes, and .main must always take the rest. */
		display: flex;
		flex-direction: column;
		height: 100dvh;
		padding: 0 0.75rem 0.75rem;
		gap: 0.75rem;
	}
	.top {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		padding: 0.75rem 0.25rem 0;
	}
	.brand {
		display: flex;
		align-items: center;
		gap: 0.55rem;
	}
	.logo {
		width: 1.4rem;
		height: 1.4rem;
		border-radius: 7px;
		background:
			radial-gradient(circle at 30% 30%, rgb(255 255 255 / 0.5), transparent 45%),
			conic-gradient(from 200deg, var(--accent), #e5484d, #f5a524, var(--accent));
		box-shadow: 0 4px 12px -4px color-mix(in srgb, var(--accent) 70%, transparent);
	}
	.wordmark {
		font-family: var(--display);
		font-size: 1.45rem;
		letter-spacing: -0.01em;
	}
	.loading {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: var(--accent);
		opacity: 0;
		transition: opacity 0.2s;
	}
	.loading.on {
		opacity: 1;
		animation: pulse 1s ease-in-out infinite;
	}
	@keyframes pulse {
		50% {
			transform: scale(1.6);
			opacity: 0.4;
		}
	}
	.spacer {
		flex: 1;
	}
	svg {
		width: 1rem;
		height: 1rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.sky-wrap {
		position: relative;
	}
	.sky {
		width: 2.1rem;
		height: 2.1rem;
		display: grid;
		place-items: center;
		border-radius: 999px;
		border: none;
		background: none;
		cursor: pointer;
	}
	.sky:hover {
		background: var(--hover);
	}
	.sky.previewing {
		box-shadow: 0 0 0 2px var(--accent);
	}
	.sky-panel {
		position: absolute;
		right: 0;
		top: calc(100% + 0.5rem);
		z-index: 50;
		width: 18rem;
		padding: 0.9rem 1rem;
		border-radius: 14px;
		background: var(--surface);
		border: 1px solid var(--border);
		box-shadow: var(--shadow), 0 20px 40px -20px rgb(0 0 0 / 0.35);
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
	}
	.sky-head {
		display: flex;
		align-items: baseline;
		gap: 0.5rem;
	}
	.sky-time {
		font-family: var(--display);
		font-size: 1.6rem;
	}
	.sky-phase {
		color: var(--muted);
		text-transform: capitalize;
	}
	.sky-badge {
		margin-left: auto;
		font-size: 0.68rem;
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.06em;
		color: var(--accent);
	}
	.sky-panel input[type='range'] {
		width: 100%;
		accent-color: var(--accent);
		/* The track shows the day: night, dawn, day, dusk, night. */
		background: linear-gradient(90deg, #1b2140 0%, #1b2140 22%, #f4b38b 27%, #bcd6f5 35%, #bcd6f5 75%, #c9708a 82%, #1b2140 88%);
		border-radius: 999px;
		height: 0.5rem;
		appearance: none;
		-webkit-appearance: none;
	}
	.sky-panel input[type='range']::-webkit-slider-thumb {
		-webkit-appearance: none;
		width: 1.1rem;
		height: 1.1rem;
		border-radius: 50%;
		background: var(--surface);
		border: 2px solid var(--accent);
		box-shadow: 0 1px 4px rgb(0 0 0 / 0.3);
		cursor: grab;
	}
	.sky-panel input[type='range']::-moz-range-thumb {
		width: 1rem;
		height: 1rem;
		border-radius: 50%;
		background: var(--surface);
		border: 2px solid var(--accent);
		cursor: grab;
	}
	.sky-scale {
		display: flex;
		justify-content: space-between;
		font-size: 0.65rem;
		color: var(--faint);
	}
	.sky-note {
		margin: 0;
		font-size: 0.75rem;
		color: var(--muted);
	}
	.sky-mode {
		display: flex;
		padding: 3px;
		border-radius: 999px;
		background: var(--surface-2);
		border: 1px solid var(--border);
	}
	.sky-mode button {
		flex: 1;
		border: none;
		background: transparent;
		padding: 0.3rem 0.6rem;
		border-radius: 999px;
		font-size: 0.78rem;
		font-weight: 500;
		color: var(--muted);
		cursor: pointer;
	}
	.sky-mode button.on {
		background: var(--surface);
		color: var(--text);
		box-shadow:
			0 1px 2px rgb(0 0 0 / 0.08),
			0 0 0 1px var(--border);
	}
	.sky-actions {
		display: flex;
		justify-content: flex-end;
		gap: 0.4rem;
	}
	.sky-actions .btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.sky.day {
		color: #e8a317;
	}
	.sky.dawn {
		color: #e7814f;
	}
	.sky.dusk {
		color: #ffb36b;
	}
	.sky.night {
		color: #a9b8ff;
	}
	.icon {
		border: none;
		background: none;
		cursor: pointer;
		width: 2.1rem;
		height: 2.1rem;
		display: grid;
		place-items: center;
		border-radius: 999px;
		color: var(--muted);
	}
	.icon:hover {
		background: var(--hover);
		color: var(--text);
	}
	.btn {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		border: 1px solid var(--border);
		background: var(--surface);
		border-radius: 999px;
		padding: 0.38rem 0.85rem;
		font-weight: 500;
		cursor: pointer;
		text-decoration: none;
		transition: background 0.15s;
	}
	.btn:hover {
		background: var(--hover);
	}
	.btn.active {
		background: var(--text);
		color: var(--surface);
		border-color: var(--text);
	}
	.btn.primary {
		background: var(--accent);
		color: var(--accent-ink);
		border-color: transparent;
		padding: 0.6rem 1.3rem;
	}
	.badge {
		min-width: 1.25rem;
		padding: 0 0.35rem;
		border-radius: 999px;
		background: var(--accent);
		color: var(--accent-ink);
		font-size: 0.7rem;
		line-height: 1.25rem;
		text-align: center;
	}
	.user {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		margin-left: 0.25rem;
	}
	.avatar {
		width: 2rem;
		height: 2rem;
		border-radius: 50%;
		display: grid;
		place-items: center;
		font-size: 0.75rem;
		font-weight: 600;
		color: white;
		background: linear-gradient(135deg, var(--accent), #e5484d);
	}
	.link {
		border: none;
		background: none;
		color: var(--muted);
		cursor: pointer;
		font-size: 0.8rem;
		padding: 0;
	}
	.link:hover {
		color: var(--text);
		text-decoration: underline;
	}
	.error {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 1rem;
		padding: 0.6rem 0.6rem 0.6rem 1rem;
		border-radius: 12px;
		background: color-mix(in srgb, var(--danger) 10%, var(--surface));
		border: 1px solid color-mix(in srgb, var(--danger) 30%, transparent);
		color: var(--danger);
	}
	.main {
		flex: 1;
		display: grid;
		grid-template-columns: 17rem minmax(0, 1fr);
		gap: 0.75rem;
		min-height: 0;
	}
	.main.with-tasks {
		grid-template-columns: 17rem minmax(0, 1fr) 20rem;
	}
	.panel {
		background: var(--surface);
		border: 1px solid var(--border);
		border-radius: var(--radius);
		box-shadow: var(--shadow);
		min-height: 0;
	}
	.sidebar,
	.tasks {
		overflow-y: auto;
		padding: 0.9rem;
		display: flex;
		flex-direction: column;
		gap: 1.4rem;
		scrollbar-width: thin;
	}
	.tz {
		margin: auto 0 0;
		font-size: 0.72rem;
		color: var(--faint);
	}
	.calendar {
		position: relative;
		overflow: hidden;
		display: flex;
		flex-direction: column;
		padding: 1.1rem 1.1rem 0.5rem;
		min-width: 0;
	}
	.ec-wrap {
		flex: 1;
		min-height: 0;
	}
	/* Hidden but still laid out, so the time grid can scroll to the morning while Today shows. */
	.ec-wrap.away {
		position: absolute;
		inset: 0;
		visibility: hidden;
		pointer-events: none;
	}
	.placeholder {
		flex: 1;
		display: grid;
		place-items: center;
	}
	.pulse {
		width: 10px;
		height: 10px;
		border-radius: 50%;
		background: var(--accent);
		animation: pulse 1s ease-in-out infinite;
	}
	.only-narrow {
		display: none;
	}
	.evc {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		column-gap: 0.4rem;
		line-height: 1.25;
		overflow: hidden;
		min-width: 0;
	}
	.ev-title {
		font-weight: 600;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		max-width: 100%;
	}
	.ev-time,
	.ev-loc {
		font-size: 0.7rem;
		opacity: 0.75;
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
	}
	.evc.task {
		flex-wrap: nowrap;
		align-items: center;
		gap: 0.35rem;
	}
	.ring {
		width: 0.6rem;
		height: 0.6rem;
		border-radius: 50%;
		border: 1.5px solid currentColor;
		flex: none;
	}
	.ev-loc {
		flex-basis: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	@media (max-width: 1180px) {
		.main.with-tasks {
			grid-template-columns: 17rem minmax(0, 1fr);
		}
		.tasks {
			position: fixed;
			right: 0.75rem;
			top: 3.75rem;
			bottom: 0.75rem;
			width: min(21rem, calc(100vw - 1.5rem));
			z-index: 20;
		}
	}
	@media (max-width: 800px) {
		.only-narrow {
			display: grid;
		}
		.link {
			display: none;
		}
		.main,
		.main.with-tasks {
			grid-template-columns: minmax(0, 1fr);
		}
		.sidebar {
			position: fixed;
			left: 0.75rem;
			top: 3.75rem;
			bottom: 0.75rem;
			width: min(18rem, calc(100vw - 1.5rem));
			z-index: 20;
			transform: translateX(calc(-100% - 1rem));
			transition: transform 0.25s cubic-bezier(0.2, 0.8, 0.2, 1);
		}
		.sidebar.open {
			transform: none;
		}
		.calendar {
			padding: 0.75rem 0.5rem 0.25rem;
		}
	}
</style>
