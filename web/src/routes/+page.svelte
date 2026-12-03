<script lang="ts">
	import { onMount } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { Calendar, DayGrid, Interaction, List, TimeGrid } from '@event-calendar/core';
	import '@event-calendar/core/index.css';

	import { describe, eventActions, failureMessage, taskActions } from '#lib/actions.ts';
	import { api, ApiError, whenPaymentRequired, whenUnauthorized } from '#lib/api.ts';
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
	import { Calendars } from '#lib/calendars.svelte.ts';
	import { addDays, formatTime, isDateOnly, toDate, toLocal, todayIn, wallClock } from '#lib/dates.ts';
	import { draftForRange, draftFromOccurrence, type Draft } from '#lib/draft.ts';
	import { Forecast } from '#lib/forecast.svelte.ts';
	import { handleKey } from '#lib/keys.ts';
	import { pendingTransaction, startPaddle } from '#lib/paddle.ts';
	import { firstName, initials as initialsOf } from '#lib/names.ts';
	import { KEYS, load, save } from '#lib/storage.ts';
	import { greeting } from '#lib/sun.ts';
	import { Theme } from '#lib/theme.svelte.ts';
	import { toast } from '#lib/toasts.svelte.ts';
	import { TodoList } from '#lib/todoList.svelte.ts';
	import { allTags, childrenOf } from '#lib/todos.ts';
	import type { Billing, Me, Occurrence, Parsed, Todo } from '#lib/types.ts';
	import AiReview from '#lib/components/AiReview.svelte';
	import Assistant from '#lib/components/Assistant.svelte';
	import CalendarHeader from '#lib/components/CalendarHeader.svelte';
	import CalendarList from '#lib/components/CalendarList.svelte';
	import EventDetails from '#lib/components/EventDetails.svelte';
	import EventEditor from '#lib/components/EventEditor.svelte';
	import MiniMonth from '#lib/components/MiniMonth.svelte';
	import ConnectCalendar from '#lib/components/ConnectCalendar.svelte';
	import Onboarding from '#lib/components/Onboarding.svelte';
	import Paywall from '#lib/components/Paywall.svelte';
	import SignIn from '#lib/components/SignIn.svelte';
	import SkyControl from '#lib/components/SkyControl.svelte';
	import TaskEditor from '#lib/components/TaskEditor.svelte';
	import TaskList from '#lib/components/TaskList.svelte';
	import Toasts from '#lib/components/Toasts.svelte';
	import TodayCard from '#lib/components/TodayCard.svelte';
	import TodayView from '#lib/components/TodayView.svelte';

	let me = $state<Me | null>(null);
	let error = $state<string | null>(null);
	let signedOut = $state(false);
	/** No session (first visit, or it expired): show the sign-in page. */
	let needsLogin = $state(false);
	/** Signed in, but no calendar server connected yet. */
	let needsConnect = $state(false);
	/** Connected, but hasn't answered the first-run questions. */
	let needsOnboarding = $state(false);
	/** Where they stand with paying; `null` until loaded (and when the server doesn't charge). */
	let billing = $state<Billing | null>(null);
	/** The trial is over and there's no subscription. */
	let locked = $state(false);
	/** Just paid; waiting for Paddle's confirmation to reach the server. */
	let confirming = $state(false);
	/** Something went wrong opening or confirming a payment. */
	let paymentProblem = $state<string | null>(null);

	const calendars = new Calendars();
	const todos = new TodoList(calendars.visibleTasks);
	const forecast = new Forecast(() => !!me?.location);

	let showTasks = $state(load(KEYS.showTasks, true));
	let showSidebar = $state(false); // only matters on narrow screens

	let todayEvents = $state<Occurrence[]>([]);
	let loadingEvents = $state(false);
	let selected = $state<Occurrence | null>(null);
	let draft = $state<Draft | null>(null);
	let editingTask = $state<Todo | null>(null);
	/** The AI features (`[ai]` in the server config). */
	const ai = $derived(!!me?.ai);
	/** Several events or tasks read from a description in the event editor, to review. */
	let reviewing = $state<Parsed | null>(null);
	let assistant = $state<ReturnType<typeof Assistant>>();
	/** Tasks shown as ticked while their completion is being saved. */
	const completing = new SvelteSet<string>();
	/** The last calendar view (day/week/month/agenda), what event-calendar shows. */
	let calView = $state<CalView>(((v) => (v === 'today' ? 'timeGridWeek' : v))(load<View>(KEYS.view, 'timeGridWeek')));
	/** The app opens on the Today overview. */
	let showToday = $state(true);
	const view = $derived<View>(showToday ? 'today' : calView);
	let range = $state({ start: toDate(new Date()), end: addDays(toDate(new Date()), 7) });

	// Ticks every 30s so "today", "up next" and relative times stay current.
	let now = $state(Date.now());
	const today = $derived.by(() => {
		void now;
		return me ? todayIn(me.timezone) : toDate(new Date());
	});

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

	const { colorOf } = calendars;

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
			tasks: (start, end) => taskChips(todos.items, start, end, colorOf),
			events: async (start, end) => {
				const ids = calendars.visibleEvents();
				const shading = offHours(start, end);
				if (!ids.length) return shading;
				try {
					const occ = await api.events(toLocal(start), toLocal(end), ids);
					error = null;
					const color = new Map(calendars.all.map((c) => [c.id, colorOf(c.id)]));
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

	function openCreate(start: string, end: string, allDay: boolean) {
		const calendar = calendars.defaultCalendar();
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

	/** Wall-clock now in the configured zone, for quick-add's "5pm". */
	const quickNow = $derived({ date: today, hour: clock.hour, minute: clock.minute });

	async function loadCalendars() {
		try {
			await calendars.load();
			error = null;
		} catch (e) {
			error = describe(e, 'Could not load calendars');
		}
	}

	async function loadTodos() {
		try {
			await todos.load();
			// The calendar shows due tasks as chips.
			cal()?.refetchEvents();
		} catch (e) {
			error = describe(e, 'Could not load tasks');
		}
	}

	async function loadToday() {
		const ids = calendars.visibleEvents();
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
		await Promise.all([loadTodos(), loadToday(), forecast.load()]);
	}

	function toggle(id: string) {
		const c = calendars.toggle(id);
		if (c?.components.includes('event')) {
			cal()?.refetchEvents();
			loadToday();
		}
		if (c?.components.includes('todo')) loadTodos();
	}

	function setView(v: View) {
		if (v === 'today') {
			showToday = true;
			forecast.load();
			return;
		}
		showToday = false;
		cal()?.setOption('view', v);
	}

	function setShowCompleted(show: boolean) {
		todos.setShowCompleted(show);
		loadTodos();
	}

	function toggleTasks() {
		showTasks = !showTasks;
		save(KEYS.showTasks, showTasks);
	}

	async function deleteAccount() {
		const sure = confirm(
			'Delete your account?\n\nThis removes your settings, share links and subscription here. Your events and tasks stay on your calendar server. This can’t be undone.'
		);
		if (!sure) return;
		try {
			await api.deleteAccountData();
			signedOut = true;
			me = null;
		} catch (e) {
			toast(describe(e, 'Could not delete your account'));
		}
	}

	async function logout() {
		const out = await api.logout().catch(() => null);
		// Auth0 keeps its own session, which would sign you straight back in; it sends us back here afterwards.
		if (out?.redirect) {
			window.location.assign(out.redirect);
			return;
		}
		signedOut = true;
	}

	function onkeydown(e: KeyboardEvent) {
		handleKey(e, {
			busy: !!(selected || draft || editingTask || reviewing),
			showToday,
			shortcuts: me?.shortcuts,
			prev: () => cal()?.prev(),
			next: () => cal()?.next(),
			gotoToday: () => cal()?.gotoDate(today),
			setView,
			refresh,
			create: openCreateDefault,
			assistant: ai ? () => assistant?.toggle() : undefined
		});
	}

	/** Where they stand with paying; opens the payment form if Paddle sent them back with a purchase. */
	async function loadBilling() {
		billing = await api.billing().catch(() => null);
		locked = billing?.access === 'locked';
		if (!billing?.enabled || !billing.client_token || !pendingTransaction()) return;
		try {
			await startPaddle(billing.client_token, billing.sandbox, paid);
		} catch (e) {
			paymentProblem = describe(e, 'Could not open the payment form');
		}
	}

	/** Paddle confirms by webhook, usually within seconds; wait for it to arrive. */
	async function paid() {
		confirming = true;
		paymentProblem = null;
		for (let i = 0; i < 30; i++) {
			const b = await api.billing().catch(() => null);
			if (b?.access === 'subscribed') {
				history.replaceState(null, '', location.pathname);
				confirming = false;
				locked = false;
				return start();
			}
			await new Promise((r) => setTimeout(r, 2000));
		}
		confirming = false;
		paymentProblem = 'Your payment went through, but confirming it is taking longer than usual. Reload in a minute.';
	}

	async function goToLink(get: () => Promise<{ url: string }>) {
		try {
			window.location.assign((await get()).url);
		} catch (e) {
			toast(describe(e, 'Could not open that page'));
		}
	}

	/** Days left of the trial, for the badge in the header. */
	const trialDays = $derived(
		billing?.access === 'trial' && billing.until ? Math.max(0, Math.ceil((billing.until * 1000 - now) / 86_400_000)) : null
	);

	/** Load the signed-in person's data, or ask them to connect a calendar first. */
	async function start() {
		try {
			me = await api.me();
		} catch (e) {
			// A 401 already switched to the sign-in page.
			if (!(e instanceof ApiError && e.status === 401)) error = describe(e, 'Could not reach the server');
			return;
		}
		needsConnect = me.connected === false;
		if (needsConnect) return;
		needsOnboarding = me.onboarded === false;
		if (needsOnboarding) return;
		await loadBilling();
		if (locked) return;
		await loadCalendars();
		options = buildOptions(me.timezone);
		await Promise.all([loadTodos(), loadToday(), forecast.load(true)]);
		lastRefresh = Date.now();
	}

	onMount(() => {
		whenUnauthorized(() => (needsLogin = true));
		whenPaymentRequired(() => (locked = true));
		start();

		let lastDay = today;
		const tick = setInterval(() => {
			now = Date.now();
			if (showToday) forecast.load();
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
{:else if needsConnect}
	<ConnectCalendar
		greeting={greeting(theme.clock.hour)}
		name={firstName(me?.name) || null}
		onconnected={start}
		onsignout={logout}
	/>
{:else if needsOnboarding}
	<Onboarding
		greeting={greeting(theme.clock.hour)}
		name={firstName(me?.name) || null}
		onfinished={start}
		onsignout={logout}
	/>
{:else if locked}
	<Paywall
		greeting={greeting(theme.clock.hour)}
		name={firstName(me?.name) || null}
		{confirming}
		problem={paymentProblem}
		onsignout={logout}
	/>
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
			<div class="loading" class:on={loadingEvents || todos.loading} aria-hidden="true"></div>
			<div class="spacer"></div>
			<SkyControl {theme} />
			<button type="button" class="icon" title="Refresh (R)" aria-label="Refresh" onclick={refresh}>
				<svg viewBox="0 0 16 16"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2.5v3h-3" /></svg>
			</button>
			<button type="button" class="btn" class:active={showTasks} onclick={toggleTasks}>
				<svg viewBox="0 0 16 16"><path d="m3 8.5 3 3 7-7" /></svg>
				Tasks
				{#if todos.openCount}<span class="badge">{todos.openCount}</span>{/if}
			</button>
			{#if billing?.enabled && billing.access === 'trial' && trialDays !== null}
				<button type="button" class="btn billing" onclick={() => goToLink(api.checkout)}>
					{trialDays === 1 ? '1 day' : `${trialDays} days`} left · Subscribe
				</button>
			{:else if billing?.enabled && billing.access === 'subscribed'}
				<button
					type="button"
					class="btn billing"
					class:warn={billing.status === 'past_due'}
					onclick={() => goToLink(api.billingPortal)}
				>
					{billing.status === 'past_due' ? 'Update payment' : 'Billing'}
				</button>
			{/if}
			{#if me}
				<div class="user">
					<span class="avatar" title={me.email ?? ''}>{initials}</span>
					<details class="acct">
						<summary class="link">Account</summary>
						<div class="acct-menu">
							<a class="link" href="/api/export" download="calendar-data.json">Download my data</a>
							<button type="button" class="link" onclick={deleteAccount}>Delete account</button>
						</div>
					</details>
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
				<CalendarList
					title="Calendars"
					calendars={calendars.events}
					{colorOf}
					isVisible={calendars.isVisible}
					ontoggle={toggle}
				/>
				<CalendarList
					title="Task lists"
					calendars={calendars.taskOnly}
					{colorOf}
					isVisible={calendars.isVisible}
					ontoggle={toggle}
				/>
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
							todos={todos.items}
							weather={forecast.current}
							weatherFailed={forecast.failed}
							hasLocation={!!me.location}
							shortcuts={me.shortcuts ?? []}
							{completing}
							{colorOf}
							onopen={(o) => (selected = o)}
							onopentask={(t) => (editingTask = t)}
							oncomplete={tasks.toggle}
							oncreate={openCreateDefault}
							{ai}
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
						todos={todos.items}
						{today}
						now={quickNow}
						loading={todos.loading}
						showCompleted={todos.showCompleted}
						lists={calendars.tasks}
						defaultList={calendars.defaultTaskList}
						{completing}
						{colorOf}
						onshowcompleted={setShowCompleted}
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
		calendarName={calendars.nameOf}
		{colorOf}
		onclose={() => (selected = null)}
		onedit={openEdit}
		ondelete={events.deleteFromDetails}
		onshare={events.share}
		onunshare={events.unshare}
	/>
	<EventEditor
		{draft}
		calendars={calendars.events}
		{colorOf}
		onclose={() => (draft = null)}
		onsave={events.saveDraft}
		ondelete={events.deleteDraft}
		{ai}
		onparsed={(p) => {
			draft = null;
			reviewing = p;
		}}
	/>
	<TaskEditor
		task={editingTask}
		lists={calendars.tasks}
		{colorOf}
		onclose={() => (editingTask = null)}
		onsave={tasks.save}
		ondelete={tasks.remove}
		subtasks={editingTask ? (childrenOf(todos.items).get(editingTask.uid) ?? []) : []}
		parentTitle={todos.byUid(editingTask?.parent)?.title ?? null}
		knownTags={allTags(todos.items)}
		oncompletesub={tasks.toggle}
		onopen={(t) => (editingTask = t)}
		onopenparent={() => {
			const parent = todos.byUid(editingTask?.parent);
			if (parent) editingTask = parent;
		}}
		{ai}
		onchanged={loadTodos}
	/>
	{#if ai}
		<AiReview
			parsed={reviewing}
			eventCalendars={calendars.events}
			taskLists={calendars.tasks}
			defaultCalendar={calendars.defaultCalendar()}
			defaultTaskList={calendars.defaultTaskList}
			{colorOf}
			onclose={() => (reviewing = null)}
			onedit={(d) => {
				selected = null;
				draft = d;
			}}
			onadded={() => {
				reloadEvents();
				loadTodos();
			}}
		/>
		<Assistant
			bind:this={assistant}
			{colorOf}
			onchanged={() => {
				reloadEvents();
				loadTodos();
			}}
		/>
	{/if}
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
		min-width: 0;
	}
	.logo {
		flex: none;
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
		/* One line, always: a long greeting is cut short rather than wrapped. */
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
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
	.acct {
		position: relative;
	}
	.acct summary {
		list-style: none;
		cursor: pointer;
	}
	.acct summary::-webkit-details-marker {
		display: none;
	}
	.acct-menu {
		position: absolute;
		right: 0;
		top: calc(100% + 0.4rem);
		z-index: 30;
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 0.6rem;
		min-width: 10rem;
		padding: 0.75rem 0.9rem;
		border-radius: 12px;
		background: var(--surface);
		border: 1px solid color-mix(in oklab, var(--text) 12%, transparent);
		box-shadow: var(--shadow);
	}
	.billing.warn {
		color: var(--danger);
		border-color: color-mix(in srgb, var(--danger) 45%, transparent);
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
		.app {
			padding: 0 max(0.5rem, env(safe-area-inset-right)) max(0.5rem, env(safe-area-inset-bottom))
				max(0.5rem, env(safe-area-inset-left));
			gap: 0.5rem;
		}
		.top {
			padding-top: max(0.5rem, env(safe-area-inset-top));
			gap: 0.25rem;
		}
		.brand {
			min-width: 0;
		}
		.wordmark {
			font-size: 1.2rem;
		}
		.btn {
			padding: 0.38rem 0.7rem;
		}
		.icon {
			width: 2.5rem;
			height: 2.5rem;
		}
		.user {
			margin-left: 0;
		}
		.sidebar,
		.tasks {
			top: calc(3.5rem + env(safe-area-inset-top));
		}
		.tasks {
			left: 0.5rem;
			right: 0.5rem;
			width: auto;
			bottom: 0.5rem;
		}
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

	@media (max-width: 480px) {
		.wordmark {
			display: none;
		}
		.brand {
			flex: none;
		}
	}
</style>
