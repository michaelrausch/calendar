<script lang="ts">
	import type { CalendarInfo, Todo } from '#lib/types.ts';
	import { addDays, formatDate, formatTime, isDateOnly } from '#lib/dates.ts';
	import { parseQuickAdd, type Now, type QuickAdd } from '#lib/quickadd.ts';
	import { describeRepeat } from '#lib/repeat.ts';
	import { allTags, childrenOf, isOpen } from '#lib/todos.ts';

	interface Props {
		todos: Todo[];
		/** Today in the configured zone (YYYY-MM-DD). */
		today: string;
		/** Wall-clock now, for reading "5pm" in quick-add. */
		now: Now;
		loading: boolean;
		showCompleted: boolean;
		/** Task lists new tasks can go into. */
		lists: CalendarInfo[];
		defaultList: string | undefined;
		/** Ids of tasks being ticked off right now (shown as done while saving). */
		completing: Set<string>;
		colorOf: (calendarId: string) => string;
		/** Whether due tasks are drawn on the calendar. */
		tasksOnCalendar: boolean;
		onshowcompleted: (show: boolean) => void;
		ontasksoncalendar: (show: boolean) => void;
		oncomplete: (t: Todo) => void;
		onopen: (t: Todo) => void;
		onadd: (q: QuickAdd, list: string) => Promise<void>;
	}
	let {
		todos,
		today,
		now,
		loading,
		showCompleted,
		lists,
		defaultList,
		completing,
		colorOf,
		tasksOnCalendar,
		onshowcompleted,
		ontasksoncalendar,
		oncomplete,
		onopen,
		onadd
	}: Props = $props();

	let draft = $state('');
	let adding = $state(false);
	let chosenList = $state<string | undefined>(undefined);
	const list = $derived(chosenList ?? defaultList);
	const parsed = $derived(draft.trim() ? parseQuickAdd(draft, now) : null);

	async function add(e: Event) {
		e.preventDefault();
		if (!parsed?.title || !list || adding) return;
		adding = true;
		try {
			await onadd(parsed, list);
			draft = '';
		} finally {
			adding = false;
		}
	}

	type GroupKey = 'overdue' | 'today' | 'upcoming' | 'later' | 'none' | 'done';
	const labels: Record<GroupKey, string> = {
		overdue: 'Overdue',
		today: 'Today',
		upcoming: 'This week',
		later: 'Later',
		none: 'Someday',
		done: 'Done'
	};

	function groupOf(t: Todo): GroupKey {
		if (!isOpen(t)) return 'done';
		if (!t.due) return 'none';
		const day = t.due.slice(0, 10);
		if (day < today) return 'overdue';
		if (day === today) return 'today';
		return day < addDays(today, 8) ? 'upcoming' : 'later';
	}

	/** Subtasks by parent UID; a subtask whose parent isn't listed shows on its own. */
	const children = $derived(childrenOf(todos));
	const nested = $derived(new Set([...children.values()].flat().map((t) => t.id)));
	const isNested = (t: Todo) => nested.has(t.id);

	const tags = $derived(allTags(todos));
	let tagFilter = $state<string | null>(null);
	const hasTag = (t: Todo, tag: string) => t.categories.some((c) => c.toLowerCase() === tag.toLowerCase());
	/** A task matches the filter if it or one of its subtasks has the tag. */
	const matches = (t: Todo): boolean =>
		!tagFilter || hasTag(t, tagFilter) || (children.get(t.uid) ?? []).some(matches);

	const groups = $derived.by(() => {
		const map = new Map<GroupKey, Todo[]>();
		for (const key of Object.keys(labels) as GroupKey[]) map.set(key, []);
		for (const t of todos) if (!isNested(t) && matches(t)) map.get(groupOf(t))!.push(t);
		return [...map].filter(([, items]) => items.length);
	});

	const openCount = $derived(todos.filter((t) => groupOf(t) !== 'done').length);

	function dueLabel(due: string): string {
		const day = due.slice(0, 10);
		const name = day === today ? 'Today' : day === addDays(today, 1) ? 'Tomorrow' : formatDate(due);
		return isDateOnly(due) ? name : `${name}, ${formatTime(due)}`;
	}

	const priority = (p: number) => (p <= 4 ? 'high' : p === 5 ? 'medium' : 'low');
</script>

<div class="tasks">
	<header>
		<div>
			<h2>Tasks</h2>
			<p class="sub">{openCount ? `${openCount} open` : 'All clear'}</p>
		</div>
		<div class="toggles">
		<label class="switch" title="Show due tasks on the calendar">
			<input
				type="checkbox"
				checked={tasksOnCalendar}
				onchange={(e) => ontasksoncalendar(e.currentTarget.checked)}
			/>
			<span class="track"><span class="thumb"></span></span>
			On calendar
		</label>
		<label class="switch" title="Show completed tasks">
			<input
				type="checkbox"
				checked={showCompleted}
				onchange={(e) => onshowcompleted(e.currentTarget.checked)}
			/>
			<span class="track"><span class="thumb"></span></span>
			Done
		</label>
		</div>
	</header>

	{#if lists.length}
		<form class="quick" onsubmit={add} style:--cal={list ? colorOf(list) : 'var(--accent)'}>
			<div class="field">
				<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
				<input
					bind:value={draft}
					placeholder="Add a task"
					aria-label="Add a task"
					maxlength="1000"
					disabled={adding}
				/>
				{#if lists.length > 1}
					<select bind:value={chosenList} aria-label="Task list" title="Task list">
						{#each lists as l (l.id)}
							<option value={l.id} selected={l.id === list}>{l.name}</option>
						{/each}
					</select>
				{/if}
			</div>
			{#if parsed && (parsed.due || parsed.priority || parsed.repeat || parsed.tags.length)}
				<div class="preview" aria-live="polite">
					{#if parsed.due}<span class="pill">{dueLabel(parsed.due)}</span>{/if}
					{#if parsed.repeat}<span class="pill">↻ {describeRepeat(parsed.repeat)}</span>{/if}
					{#if parsed.priority}<span class="pill flag {priority(parsed.priority)}">{priority(parsed.priority)}</span>{/if}
					{#each parsed.tags as tag (tag)}<span class="pill">#{tag}</span>{/each}
					<span class="hint">↵ to add</span>
				</div>
			{:else if !draft}
				<p class="tip">Try “Pay rent monthly #bills” or “Call mum fri 5pm !high”</p>
			{/if}
		</form>
	{/if}

	{#if tags.length}
		<div class="tags" role="group" aria-label="Filter by tag">
			<button type="button" class="chip" class:on={!tagFilter} onclick={() => (tagFilter = null)}>All</button>
			{#each tags as tag (tag)}
				<button
					type="button"
					class="chip"
					class:on={tagFilter === tag}
					aria-pressed={tagFilter === tag}
					onclick={() => (tagFilter = tagFilter === tag ? null : tag)}>#{tag}</button
				>
			{/each}
		</div>
	{/if}

	{#if loading && !todos.length}
		<div class="skeleton" aria-label="Loading">
			{#each [0, 1, 2] as i (i)}<span></span>{/each}
		</div>
	{:else if !groups.length}
		<div class="empty">
			<span class="empty-mark">✓</span>
			<p>{tagFilter ? `Nothing tagged #${tagFilter}.` : 'Nothing to do. Enjoy it.'}</p>
		</div>
	{/if}

	{#snippet row(t: Todo, key: GroupKey, depth: number)}
		{@const ticked = t.status === 'COMPLETED' || completing.has(t.id)}
		{@const subs = children.get(t.uid) ?? []}
		<li
			class:done={!isOpen(t) || completing.has(t.id)}
			class:sub={depth > 0}
			style:--cal={colorOf(t.calendar)}
			style:--depth={depth}
		>
			<button
				type="button"
				class="check"
				class:checked={ticked}
				role="checkbox"
				aria-checked={ticked}
				aria-label="{ticked ? 'Mark not done' : 'Mark done'}: {t.title}"
				onclick={() => oncomplete(t)}
			>
				<svg viewBox="0 0 16 16"><path d="m4 8.5 2.5 2.5L12 5.5" /></svg>
			</button>
			<button type="button" class="body" onclick={() => onopen(t)}>
				<span class="title">{t.title || '(untitled)'}</span>
				{#if t.due || t.priority || t.status === 'IN-PROCESS' || t.recurring || t.categories.length || t.reminders?.length || subs.length}
					<div class="meta">
						{#if t.due}<span class="due" class:late={key === 'overdue' && depth === 0}>{dueLabel(t.due)}</span>{/if}
						{#if t.priority}<span class="flag {priority(t.priority)}" title="{priority(t.priority)} priority"
								>{priority(t.priority)}</span
							>{/if}
						{#if t.status === 'IN-PROCESS'}
							<span class="progress" title="In progress">
								<span class="fill" style:width="{t.percent ?? 30}%"></span>
							</span>
						{/if}
						{#if t.recurring}<span class="icon" title={describeRepeat(t.repeat)}>↻</span>{/if}
						{#if t.reminders?.length}
							<span class="icon" title="{t.reminders.length} reminder{t.reminders.length === 1 ? '' : 's'}">
								<svg viewBox="0 0 16 16" aria-hidden="true"
									><path d="M4 11V7a4 4 0 0 1 8 0v4l1 1.5H3zM6.5 14h3" /></svg
								>
							</span>
						{/if}
						{#if subs.length}
							<span class="icon" title="Subtasks">{subs.filter((s) => !isOpen(s)).length}/{subs.length}</span>
						{/if}
						{#each t.categories as c, i (i)}<span class="tag">#{c}</span>{/each}
					</div>
				{/if}
			</button>
		</li>
		{#each subs as s (s.id)}
			{@render row(s, key, depth + 1)}
		{/each}
	{/snippet}

	{#each groups as [key, items] (key)}
		<section class="group {key}">
			<h3>{labels[key]} <span class="count">{items.length}</span></h3>
			<ul>
				{#each items as t (t.id)}
					{@render row(t, key, 0)}
				{/each}
			</ul>
		</section>
	{/each}
</div>

<style>
	.tasks {
		display: flex;
		flex-direction: column;
		gap: 1.1rem;
	}
	header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 0.5rem;
	}
	h2 {
		font-family: var(--display);
		font-weight: 400;
		font-size: 1.9rem;
		line-height: 1;
		margin: 0;
	}
	.sub {
		margin: 0.3rem 0 0;
		color: var(--muted);
		font-size: 0.8rem;
	}
	.toggles {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		gap: 0.35rem;
	}
	.switch {
		display: flex;
		align-items: center;
		gap: 0.4rem;
		font-size: 0.75rem;
		color: var(--muted);
		cursor: pointer;
		margin-top: 0.3rem;
	}
	.switch input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.track {
		width: 1.9rem;
		height: 1.1rem;
		border-radius: 999px;
		background: var(--border);
		position: relative;
		transition: background 0.2s;
	}
	.thumb {
		position: absolute;
		top: 2px;
		left: 2px;
		width: calc(1.1rem - 4px);
		height: calc(1.1rem - 4px);
		border-radius: 50%;
		background: var(--surface);
		box-shadow: 0 1px 2px rgb(0 0 0 / 0.2);
		transition: transform 0.2s;
	}
	.switch input:checked + .track {
		background: var(--accent);
	}
	.switch input:checked + .track .thumb {
		transform: translateX(0.8rem);
	}
	.switch input:focus-visible + .track {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	h3 {
		display: flex;
		align-items: center;
		gap: 0.4rem;
		font-size: 0.68rem;
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.08em;
		color: var(--muted);
		margin: 0 0 0.3rem;
	}
	.overdue h3 {
		color: var(--danger);
	}
	.count {
		font-weight: 500;
		background: var(--hover);
		border-radius: 999px;
		padding: 0 0.4rem;
		letter-spacing: 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		gap: 0.65rem;
		padding: 0.5rem 0.45rem;
		border-radius: 10px;
		align-items: flex-start;
		transition: background 0.15s;
	}
	li:hover {
		background: var(--hover);
	}
	li.sub {
		margin-left: calc(var(--depth) * 1.3rem);
		padding-top: 0.35rem;
		padding-bottom: 0.35rem;
		border-left: 1.5px solid var(--border);
		border-radius: 0 10px 10px 0;
	}
	li.sub .check {
		width: 1rem;
		height: 1rem;
	}
	.icon {
		display: inline-flex;
		align-items: center;
		font-variant-numeric: tabular-nums;
	}
	.icon svg {
		width: 0.8rem;
		height: 0.8rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.5;
		stroke-linejoin: round;
		stroke-linecap: round;
	}
	.tags {
		display: flex;
		flex-wrap: wrap;
		gap: 0.3rem;
		margin-top: -0.4rem;
	}
	.chip {
		border: 1px solid var(--border);
		background: none;
		color: var(--muted);
		border-radius: 999px;
		padding: 0.15rem 0.6rem;
		font: inherit;
		font-size: 0.72rem;
		cursor: pointer;
	}
	.chip:hover {
		color: var(--text);
	}
	.chip.on {
		background: var(--text);
		border-color: var(--text);
		color: var(--surface);
	}
	.quick {
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
	}
	.field {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		padding: 0.15rem 0.35rem 0.15rem 0.7rem;
		border-radius: 12px;
		background: var(--surface-2);
		border: 1px solid var(--border);
		transition:
			border-color 0.15s,
			box-shadow 0.15s;
	}
	.field:focus-within {
		border-color: var(--cal);
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--cal) 18%, transparent);
	}
	.field svg {
		width: 0.9rem;
		height: 0.9rem;
		flex: none;
		fill: none;
		stroke: var(--cal);
		stroke-width: 2;
		stroke-linecap: round;
	}
	.field input {
		flex: 1;
		min-width: 0;
		border: none;
		background: none;
		color: var(--text);
		font: inherit;
		padding: 0.45rem 0;
		outline: none;
	}
	.field input::placeholder {
		color: var(--faint);
	}
	.field select {
		max-width: 6.5rem;
		border: none;
		background: none;
		color: var(--muted);
		font: inherit;
		font-size: 0.75rem;
		cursor: pointer;
	}
	.preview {
		display: flex;
		align-items: center;
		gap: 0.35rem;
		font-size: 0.72rem;
		padding-left: 0.3rem;
	}
	.pill {
		padding: 0.05rem 0.5rem;
		border-radius: 999px;
		background: color-mix(in srgb, var(--cal) 15%, transparent);
		color: color-mix(in srgb, var(--cal) 70%, var(--text));
		font-weight: 600;
	}
	.pill.flag {
		text-transform: capitalize;
	}
	.hint {
		color: var(--faint);
		margin-left: auto;
	}
	.tip {
		margin: 0;
		padding-left: 0.3rem;
		font-size: 0.72rem;
		color: var(--faint);
	}
	.body {
		all: unset;
		box-sizing: border-box;
		cursor: pointer;
	}
	.body:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
		border-radius: 4px;
	}
	.check {
		cursor: pointer;
		padding: 0;
		background: none;
		transition:
			background 0.2s,
			border-color 0.2s,
			transform 0.15s;
	}
	.check:hover {
		transform: scale(1.1);
		background: color-mix(in srgb, var(--cal) 15%, transparent);
	}
	.check:hover svg {
		opacity: 0.5;
		stroke: var(--cal);
	}
	.check.checked:hover svg {
		stroke: white;
		opacity: 1;
	}
	.check {
		flex: none;
		width: 1.15rem;
		height: 1.15rem;
		margin-top: 0.05rem;
		border-radius: 50%;
		border: 1.6px solid color-mix(in srgb, var(--cal) 70%, var(--faint));
		display: grid;
		place-items: center;
	}
	.check svg {
		width: 0.75rem;
		height: 0.75rem;
		fill: none;
		stroke: white;
		stroke-width: 2.2;
		stroke-linecap: round;
		stroke-linejoin: round;
		opacity: 0;
	}
	.check.checked {
		background: var(--cal);
		border-color: var(--cal);
	}
	.check.checked svg {
		opacity: 1;
	}
	.body {
		min-width: 0;
		flex: 1;
	}
	.title {
		display: block;
		overflow-wrap: anywhere;
		line-height: 1.35;
	}
	.title {
		transition: color 0.3s;
	}
	.done .title {
		text-decoration: line-through;
		color: var(--faint);
	}
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.3rem 0.5rem;
		margin-top: 0.25rem;
		font-size: 0.72rem;
		color: var(--muted);
	}
	.due.late {
		color: var(--danger);
		font-weight: 600;
	}
	.flag {
		text-transform: capitalize;
		padding: 0.05rem 0.4rem;
		border-radius: 999px;
		font-weight: 600;
	}
	.flag.high {
		background: color-mix(in srgb, var(--danger) 14%, transparent);
		color: var(--danger);
	}
	.flag.medium {
		background: color-mix(in srgb, #f5a524 18%, transparent);
		color: color-mix(in srgb, #f5a524 70%, var(--text));
	}
	.flag.low {
		background: var(--hover);
	}
	.progress {
		width: 2.5rem;
		height: 4px;
		border-radius: 999px;
		background: var(--border);
		overflow: hidden;
	}
	.fill {
		display: block;
		height: 100%;
		background: var(--cal);
	}
	.tag {
		color: color-mix(in srgb, var(--cal) 60%, var(--muted));
	}
	.empty {
		display: grid;
		justify-items: center;
		gap: 0.25rem;
		padding: 2rem 0;
		color: var(--muted);
	}
	.empty-mark {
		width: 2.6rem;
		height: 2.6rem;
		display: grid;
		place-items: center;
		border-radius: 50%;
		background: var(--selected);
		color: var(--accent);
		font-size: 1.2rem;
	}
	.empty p {
		margin: 0.4rem 0 0;
		font-family: var(--display);
		font-style: italic;
		font-size: 1.15rem;
	}
	.skeleton {
		display: grid;
		gap: 0.6rem;
	}
	.skeleton span {
		height: 2.2rem;
		border-radius: 10px;
		background: linear-gradient(90deg, var(--hover), var(--surface-2), var(--hover));
		background-size: 200% 100%;
		animation: shimmer 1.2s linear infinite;
	}
	@keyframes shimmer {
		to {
			background-position: -200% 0;
		}
	}
</style>
