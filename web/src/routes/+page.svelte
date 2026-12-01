<script lang="ts">
	import { onMount } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { Calendar, DayGrid, Interaction, List, TimeGrid } from '@event-calendar/core';
	import '@event-calendar/core/index.css';

	import { describe, eventActions, failureMessage, taskActions } from '#lib/actions.ts';
	import { api, ApiError, whenUnauthorized } from '#lib/api.ts';
	import {
		calendarOptions,
		localeFirstDay,
		occOf,
		occurrenceEvent,
		offHours,
		taskChips,
		taskOf,
		type CalView,
		type View
	} from '#lib/calendarOptions.ts';
	import { calendarColor } from '#lib/colors.ts';
	import { addDays, formatTime, isDateOnly, toDate, toLocal, todayIn, wallClock } from '#lib/dates.ts';
	import { draftForRange, draftFromOccurrence, type Draft } from '#lib/draft.ts';
	import { handleKey } from '#lib/keys.ts';
	import { firstName, initials as initialsOf } from '#lib/names.ts';
	import { KEYS, load, save } from '#lib/storage.ts';
	import { greeting } from '#lib/sun.ts';
	import { Theme } from '#lib/theme.svelte.ts';
	import { toast } from '#lib/toasts.svelte.ts';
	import { isOpen } from '#lib/todos.ts';
	import type { CalendarInfo, Me, Occurrence, Todo, Weather } from '#lib/types.ts';
	import CalendarHeader from '#lib/components/CalendarHeader.svelte';
	import CalendarList from '#lib/components/CalendarList.svelte';
	import EventDetails from '#lib/components/EventDetails.svelte';
	import EventEditor from '#lib/components/EventEditor.svelte';
	import MiniMonth from '#lib/components/MiniMonth.svelte';
	import SignIn from '#lib/components/SignIn.svelte';
	import SkyControl from '#lib/components/SkyControl.svelte';
	import TaskEditor from '#lib/components/TaskEditor.svelte';
	import TaskList from '#lib/components/TaskList.svelte';
	import Toasts from '#lib/components/Toasts.svelte';
	import TodayCard from '#lib/components/TodayCard.svelte';
	import TodayView from '#lib/components/TodayView.svelte';

	let me = $state<Me | null>(null);
	let calendars = $state<CalendarInfo[]>([]);
	let error = $state<string | null>(null);
	let signedOut = $state(false);
	/** No session (first visit, or it expired): show the sign-in page. */
	let needsLogin = $state(false);

	const hidden = new SvelteSet<string>(load<string[]>(KEYS.hiddenCalendars, []));
	let showTasks = $state(load(KEYS.showTasks, true));
	let showSidebar = $state(false); // only matters on narrow screens
	let showCompleted = $state(load(KEYS.showCompleted, false));

	let todos = $state<Todo[]>([]);
	let todayEvents = $state<Occurrence[]>([]);
	let loadingTodos = $state(false);
	let loadingEvents = $state(false);
	let selected = $state<Occurrence | null>(null);
	let draft = $state<Draft | null>(null);
	let editingTask = $state<Todo | null>(null);
	/** Tasks shown as ticked while their completion is being saved. */
	const completing = new SvelteSet<string>();
	let tasksOnCalendar = $state(load(KEYS.tasksOnCalendar, true));
	/** The last calendar view (day/week/month/agenda), what event-calendar shows. */
	let calView = $state<CalView>(((v) => (v === 'today' ? 'timeGridWeek' : v))(load<View>(KEYS.view, 'timeGridWeek')));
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
	const openTaskCount = $derived(todos.filter(isOpen).length);
	/** "Michael's Calendar", from the first name in the identity provider's profile. */
	const appTitle = $derived.by(() => {
		const first = firstName(me?.name);
		if (!first) return 'Calendar';
		return `${first}${first.endsWith('s') ? '’' : '’s'} Calendar`;
	});
	/** "Good evening, Michael" in the top bar; follows the time-of-day preview too. */
	const headerGreeting = $derived.by(() => {
		const first = firstName(me?.name);
		const hello = greeting(theme.clock.hour);
		return first ? `${hello}, ${first}` : me ? hello : 'Calendar';
	});
	const initials = $derived(initialsOf(me?.name ?? me?.email ?? '?', /[\s@.]+/));

	function colorOf(id: string): string {
		const i = calendars.findIndex((c) => c.id === id);
		return calendarColor(calendars[i], Math.max(i, 0));
	}
	const calendarName = (id: string) => calendars.find((c) => c.id === id)?.name ?? id;
	const isVisible = (id: string) => !hidden.has(id);
	const visibleEventCalendars = () => eventCalendars.map((c) => c.id).filter(isVisible);

	const firstDay = localeFirstDay();

	// The bound component instance exposes the `Calendar` methods (refetchEvents, gotoDate, …),
	// but its declared component type doesn't say so.
	let ec: unknown = $state();
	const cal = () => ec as Calendar | undefined;

	let options = $state<Calendar.Options | null>(null);

	/** Hour and minute right now in the configured zone. */
	const clock = $derived(wallClock(me?.timezone, now));

	// The theme follows the sun.
	const theme = new Theme(() => ({ now, today, clock, timezone: me?.timezone, location: me?.location ?? null }));
	theme.apply();

	function buildOptions(timeZone: string): Calendar.Options {
		return calendarOptions({
			view: calView,
			timeZone,
			firstDay,
			create: openCreate,
			reschedule: events.reschedule,
			click: (event) => {
				const task = taskOf(event);
				if (task) editingTask = task;
				else selected = occOf(event) ?? null;
			},
			// Due tasks as all-day chips; built from the task list already loaded.
			tasks: (start, end) => (tasksOnCalendar ? taskChips(todos, start, end, colorOf) : []),
			events: async (start, end) => {
				const ids = visibleEventCalendars();
				const shading = offHours(start, end);
				if (!ids.length) return shading;
				try {
					const occ = await api.events(toLocal(start), toLocal(end), ids);
					error = null;
					const color = new Map(calendars.map((c) => [c.id, colorOf(c.id)]));
					return [...shading, ...occ.map((o) => occurrenceEvent(o, color.get(o.calendar)))];
				} catch (e) {
					error = describe(e, 'Could not load events');
					return shading;
				}
			},
			loading: (isLoading) => (loadingEvents = isLoading),
			shown: (start, end, v) => {
				range = { start, end };
				calView = v;
				save(KEYS.view, calView);
			},
			unselect: () => cal()?.unselect()
		});
	}

	// ---- creating, editing, deleting ----

	/** The calendar new events go into: the last one used, if it's still visible. */
	function defaultCalendar(): string | undefined {
		const visible = eventCalendars.filter((c) => isVisible(c.id));
		const last = load<string | null>(KEYS.lastCalendar, null);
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
	const failure = (e: unknown, what: string) =>
		failureMessage(e, what, () => {
			reloadEvents();
			loadTodos();
		});

	const events = eventActions({
		reload: reloadEvents,
		failure,
		selected: () => selected,
		select: (o) => (selected = o),
		closeDraft: () => (draft = null)
	});

	// ---- tasks ----

	const tasks = taskActions({
		reload: loadTodos,
		failure,
		completing,
		closeEditor: () => (editingTask = null)
	});

	/** The list quick-add uses: the last one used, if it's still visible. */
	const defaultTaskList = $derived.by(() => {
		const visible = taskCalendars.filter((c) => isVisible(c.id));
		const last = load<string | null>(KEYS.lastTaskList, null);
		return (visible.find((c) => c.id === last) ?? visible[0] ?? taskCalendars[0])?.id;
	});

	/** Wall-clock now in the configured zone, for quick-add's "5pm". */
	const quickNow = $derived({ date: today, hour: clock.hour, minute: clock.minute });

	function setTasksOnCalendar(show: boolean) {
		tasksOnCalendar = show;
		save(KEYS.tasksOnCalendar, show);
		cal()?.refetchEvents();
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
		save(KEYS.hiddenCalendars, [...hidden]);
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
		save(KEYS.showCompleted, show);
		loadTodos();
	}

	function toggleTasks() {
		showTasks = !showTasks;
		save(KEYS.showTasks, showTasks);
	}

	async function logout() {
		await api.logout().catch(() => {});
		signedOut = true;
	}

	function onkeydown(e: KeyboardEvent) {
		handleKey(e, {
			busy: !!(selected || draft || editingTask),
			showToday,
			shortcuts: me?.shortcuts,
			prev: () => cal()?.prev(),
			next: () => cal()?.next(),
			gotoToday: () => cal()?.gotoDate(today),
			setView,
			refresh,
			create: openCreateDefault
		});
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
	<SignIn greeting={greeting(theme.clock.hour)} {now} farewell={signedOut} />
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
			<SkyControl {theme} />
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
							oncomplete={tasks.toggle}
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
						oncomplete={tasks.toggle}
						onopen={(t) => (editingTask = t)}
						onadd={tasks.add}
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
		ondelete={events.deleteFromDetails}
		onshare={events.share}
		onunshare={events.unshare}
	/>
	<EventEditor
		{draft}
		calendars={eventCalendars}
		{colorOf}
		onclose={() => (draft = null)}
		onsave={events.saveDraft}
		ondelete={events.deleteDraft}
	/>
	<TaskEditor
		task={editingTask}
		lists={taskCalendars}
		{colorOf}
		onclose={() => (editingTask = null)}
		onsave={tasks.save}
		ondelete={tasks.remove}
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
