<script lang="ts">
	import { api } from '#lib/api.ts';
	import { describe, dueText } from '#lib/actions.ts';
	import { reminderLabel, reminderPresets } from '#lib/reminders.ts';
	import { DAYS, buildRepeat, dayName, describeRepeat, parseRepeat, type Freq } from '#lib/repeat.ts';
	import { toast } from '#lib/toasts.svelte.ts';
	import { isOpen } from '#lib/todos.ts';
	import type { TaskStep, TodoBody } from '#lib/types.ts';
	import type { CalendarInfo, Todo } from '#lib/types.ts';

	interface Props {
		task: Todo | null;
		lists: CalendarInfo[];
		colorOf: (id: string) => string;
		onclose: () => void;
		/** Persist changes; throw to show an error and keep the editor open. */
		onsave: (task: Todo, body: TodoBody & { calendar?: string }) => Promise<void>;
		ondelete: (task: Todo) => Promise<void>;
		/** The task's subtasks (as loaded). */
		subtasks?: Todo[];
		/** The parent's title, when the task is a subtask. */
		parentTitle?: string | null;
		/** Every tag in use, for suggestions. */
		knownTags?: string[];
		/** Tick a subtask off (or back on). */
		oncompletesub?: (t: Todo) => void;
		/** Open a subtask in the editor instead. */
		onopen?: (t: Todo) => void;
		/** Open the parent task in the editor instead. */
		onopenparent?: () => void;
		/** Offer "Break into steps". */
		ai?: boolean;
		/** Subtasks were added: reload. */
		onchanged?: () => void;
	}
	let {
		task,
		lists,
		colorOf,
		onclose,
		onsave,
		ondelete,
		subtasks = [],
		parentTitle = null,
		knownTags = [],
		oncompletesub,
		onopen,
		onopenparent,
		ai = false,
		onchanged
	}: Props = $props();

	// ---- subtasks ----

	let newSub = $state('');
	let addingSub = $state(false);

	async function addSubtask(e?: Event) {
		e?.preventDefault();
		if (!task || !newSub.trim() || addingSub) return;
		addingSub = true;
		try {
			await api.createTodo(task.calendar, { title: newSub.trim(), parent: task.uid });
			newSub = '';
			onchanged?.();
		} catch (err) {
			error = describe(err, 'Could not add the subtask');
		}
		addingSub = false;
	}

	// ---- repeat ----

	function setFreq(value: string) {
		if (!d) return;
		if (value === 'none') d.repeat = '';
		else if (value !== 'custom') {
			const old = rep && rep !== 'custom' ? rep : null;
			d.repeat = buildRepeat({ freq: value as Freq, interval: old?.interval ?? 1, days: value === 'WEEKLY' ? (old?.days ?? []) : [] });
		}
	}

	function setInterval(n: number) {
		if (!d || !rep || rep === 'custom') return;
		d.repeat = buildRepeat({ ...rep, interval: Math.max(1, Math.min(99, Math.round(n) || 1)) });
	}

	function toggleDay(day: string) {
		if (!d || !rep || rep === 'custom') return;
		const days = rep.days.includes(day) ? rep.days.filter((x) => x !== day) : [...rep.days, day];
		d.repeat = buildRepeat({ ...rep, days });
	}

	const units: Record<Freq, string> = { DAILY: 'day', WEEKLY: 'week', MONTHLY: 'month', YEARLY: 'year' };

	// ---- reminders ----

	function addReminder(value: string) {
		if (!d || value === '') return;
		const m = Number(value);
		if (!d.reminders.includes(m)) d.reminders = [...d.reminders, m].sort((a, b) => b - a);
	}

	// ---- tags ----

	let tagInput = $state('');

	function addTag(raw: string) {
		if (!d) return;
		for (const part of raw.split(',')) {
			const tag = part.trim().replace(/^#/, '');
			if (tag && !d.tags.some((t) => t.toLowerCase() === tag.toLowerCase())) d.tags = [...d.tags, tag];
		}
		tagInput = '';
	}

	function onTagKey(e: KeyboardEvent) {
		if ((e.key === 'Enter' || e.key === ',') && tagInput.trim()) {
			e.preventDefault();
			addTag(tagInput);
		} else if (e.key === 'Backspace' && !tagInput && d?.tags.length) {
			d.tags = d.tags.slice(0, -1);
		}
	}

	let steps = $state<(TaskStep & { on: boolean })[] | null>(null);
	let stepping = $state(false);

	async function breakDown() {
		if (!d || !task || stepping) return;
		stepping = true;
		error = null;
		try {
			const r = await api.ai.breakdown({
				title: d.title.trim() || task.title,
				description: d.description.trim() || undefined,
				due: due(d) || undefined
			});
			steps = r.steps.map((s) => ({ ...s, on: true }));
			if (!steps.length) error = 'No steps were suggested.';
		} catch (err) {
			error = describe(err, 'Could not break the task down');
		}
		stepping = false;
	}

	async function addSteps() {
		if (!d || !task || !steps || stepping) return;
		stepping = true;
		error = null;
		let added = 0;
		for (const s of steps.filter((s) => s.on)) {
			try {
				// Steps become subtasks of this task, in its list.
				await api.createTodo(task!.calendar, {
					title: s.title,
					parent: task!.uid,
					...(s.due ? { due: s.due } : {}),
					...(s.priority ? { priority: s.priority } : {})
				});
				s.on = false;
				added++;
			} catch (err) {
				error = describe(err, `Could not add “${s.title}”`);
				break;
			}
		}
		stepping = false;
		if (added) {
			toast(`Added ${added} subtask${added === 1 ? '' : 's'}`, 'success');
			onchanged?.();
		}
		if (!error) steps = null;
	}

	interface Draft {
		title: string;
		description: string;
		list: string;
		hasDue: boolean;
		dueDate: string;
		hasTime: boolean;
		dueTime: string;
		priority: number;
		/** RRULE value, or `''`. */
		repeat: string;
		tags: string[];
		/** Minutes before the due time. */
		reminders: number[];
	}

	let dialog: HTMLDialogElement | undefined = $state();
	let d = $state<Draft | null>(null);
	/** The draft's repeat rule, read for the controls. */
	const rep = $derived(d ? parseRepeat(d.repeat) : null);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let confirmDelete = $state(false);

	function toDraft(t: Todo): Draft {
		return {
			title: t.title,
			description: t.description ?? '',
			list: t.calendar,
			hasDue: !!t.due,
			dueDate: t.due?.slice(0, 10) ?? '',
			hasTime: !!t.due && t.due.includes('T'),
			dueTime: t.due?.slice(11, 16) || '09:00',
			priority: t.priority ?? 0,
			repeat: t.repeat ?? '',
			tags: [...t.categories],
			reminders: [...(t.reminders ?? [])]
		};
	}

	$effect(() => {
		d = task ? toDraft(task) : null;
		steps = null;
		newSub = '';
		tagInput = '';
		error = null;
		confirmDelete = false;
		busy = false;
	});

	$effect(() => {
		if (!dialog) return;
		if (d && !dialog.open) dialog.showModal();
		if (!d && dialog.open) dialog.close();
	});

	const due = (x: Draft) => (!x.hasDue || !x.dueDate ? '' : x.hasTime ? `${x.dueDate}T${x.dueTime}` : x.dueDate);

	/** Only what changed. */
	function body(t: Todo, x: Draft): TodoBody & { calendar?: string } {
		const b: TodoBody & { calendar?: string } = {};
		if (x.title.trim() !== t.title) b.title = x.title.trim();
		if (x.description !== (t.description ?? '')) b.description = x.description;
		// The API sends seconds (`…T09:00:00`); the editor works in minutes.
		const oldDue = !t.due ? '' : t.due.includes('T') ? t.due.slice(0, 16) : t.due;
		if (due(x) !== oldDue) b.due = due(x);
		if (x.priority !== (t.priority ?? 0)) b.priority = x.priority;
		if (x.list !== t.calendar) b.calendar = x.list;
		// Removing the due date drops the repeat and reminders that hung off it. A task that never
		// had one keeps whatever it has (another client may repeat it from its start date).
		const dueRemoved = !!t.due && !due(x);
		const repeat = dueRemoved ? '' : x.repeat;
		const reminders = dueRemoved ? [] : x.reminders;
		if (repeat !== (t.repeat ?? '')) b.repeat = repeat;
		if (reminders.join() !== (t.reminders ?? []).join()) b.reminders = reminders;
		if (x.tags.join('\n') !== t.categories.join('\n')) b.categories = x.tags;
		return b;
	}

	async function save(e?: Event) {
		e?.preventDefault();
		if (!d || !task || busy || !d.title.trim()) return;
		if (tagInput.trim()) addTag(tagInput);
		busy = true;
		error = null;
		try {
			await onsave(task, body(task, d));
		} catch (err) {
			error = err instanceof Error ? err.message : String(err);
			busy = false;
		}
	}

	async function remove() {
		if (!task || busy) return;
		if (!confirmDelete) {
			confirmDelete = true;
			return;
		}
		busy = true;
		try {
			await ondelete(task);
		} catch (err) {
			error = err instanceof Error ? err.message : String(err);
			busy = false;
			confirmDelete = false;
		}
	}

	const priorities = [
		{ value: 0, label: 'None' },
		{ value: 9, label: 'Low' },
		{ value: 5, label: 'Medium' },
		{ value: 1, label: 'High' }
	];
	/** Map any 1–9 priority onto the nearest button. */
	const bucket = (p: number) => (p === 0 ? 0 : p <= 4 ? 1 : p === 5 ? 5 : 9);
</script>

<dialog
	bind:this={dialog}
	onclose={onclose}
	onclick={(e) => e.target === dialog && dialog?.close()}
	onkeydown={(e) => e.key === 'Enter' && (e.metaKey || e.ctrlKey) && save(e)}
	aria-label="Edit task"
>
	{#if d && task}
		<form onsubmit={save} style:--cal={colorOf(d.list)}>
			<header>
				<span class="kicker">
					{#if parentTitle && task.parent}
						Subtask of
						<button type="button" class="kicker-link" onclick={() => onopenparent?.()}>{parentTitle}</button>
					{:else}
						Task
					{/if}
				</span>
				<input class="title" bind:value={d.title} placeholder="Task title" maxlength="1000" aria-label="Title" />
			</header>

			<div class="rows">
				<div class="row">
					<span class="label">Due</span>
					<div class="when">
						<label class="check-label">
							<input type="checkbox" bind:checked={d.hasDue} /> Has a due date
						</label>
						{#if d.hasDue}
							<div class="inputs">
								<input type="date" bind:value={d.dueDate} aria-label="Due date" />
								<label class="check-label">
									<input type="checkbox" bind:checked={d.hasTime} /> at
								</label>
								{#if d.hasTime}
									<input type="time" step="300" bind:value={d.dueTime} aria-label="Due time" />
								{/if}
							</div>
						{/if}
					</div>
				</div>

				{#if d.hasDue && d.dueDate}
					<div class="row top">
						<span class="label">Repeat</span>
						<div class="repeat">
							<div class="inputs">
								<select
									value={!rep ? 'none' : rep === 'custom' ? 'custom' : rep.freq}
									onchange={(e) => setFreq(e.currentTarget.value)}
									aria-label="Repeat"
								>
									<option value="none">Never</option>
									<option value="DAILY">Daily</option>
									<option value="WEEKLY">Weekly</option>
									<option value="MONTHLY">Monthly</option>
									<option value="YEARLY">Yearly</option>
									{#if rep === 'custom'}<option value="custom">{describeRepeat(d.repeat)}</option>{/if}
								</select>
								{#if rep && rep !== 'custom'}
									<span class="muted">every</span>
									<input
										type="number"
										class="num"
										min="1"
										max="99"
										value={rep.interval}
										onchange={(e) => setInterval(e.currentTarget.valueAsNumber)}
										aria-label="Interval"
									/>
									<span class="muted">{units[rep.freq]}{rep.interval === 1 ? '' : 's'}</span>
								{/if}
							</div>
							{#if rep && rep !== 'custom' && rep.freq === 'WEEKLY'}
								<div class="days" role="group" aria-label="On these days">
									{#each DAYS as day (day)}
										<button
											type="button"
											class="day"
											class:on={rep.days.includes(day)}
											aria-pressed={rep.days.includes(day)}
											onclick={() => toggleDay(day)}>{dayName(day).slice(0, 2)}</button
										>
									{/each}
								</div>
							{/if}
						</div>
					</div>

					<div class="row top">
						<span class="label">Remind</span>
						<div class="chips">
							{#each d.reminders as m (m)}
								<span class="chip">
									{reminderLabel(m, !d.hasTime)}
									<button
										type="button"
										aria-label="Remove reminder"
										onclick={() => d && (d.reminders = d.reminders.filter((x) => x !== m))}>×</button
									>
								</span>
							{/each}
							{#if d.reminders.length < 5}
								<select
									class="add-select"
									value=""
									onchange={(e) => {
										addReminder(e.currentTarget.value);
										e.currentTarget.value = '';
									}}
									aria-label="Add a reminder"
								>
									<option value="">+ Add reminder</option>
									{#each reminderPresets(!d.hasTime).filter((m) => !d!.reminders.includes(m)) as m (m)}
										<option value={m}>{reminderLabel(m, !d.hasTime)}</option>
									{/each}
								</select>
							{/if}
						</div>
					</div>
				{/if}

				<div class="row">
					<span class="label">Priority</span>
					<div class="segmented" role="radiogroup" aria-label="Priority">
						{#each priorities as p (p.value)}
							<button
								type="button"
								role="radio"
								aria-checked={bucket(d.priority) === p.value}
								class="p{p.value}"
								class:active={bucket(d.priority) === p.value}
								onclick={() => d && (d.priority = p.value)}>{p.label}</button
							>
						{/each}
					</div>
				</div>

				<div class="row">
					<span class="label">List</span>
					<select bind:value={d.list} aria-label="List">
						{#each lists as l (l.id)}
							<option value={l.id}>{l.name}</option>
						{/each}
					</select>
				</div>

				<div class="row top">
					<span class="label">Tags</span>
					<div class="chips">
						{#each d.tags as tag (tag)}
							<span class="chip">
								#{tag}
								<button
									type="button"
									aria-label="Remove tag {tag}"
									onclick={() => d && (d.tags = d.tags.filter((x) => x !== tag))}>×</button
								>
							</span>
						{/each}
						<input
							class="tag-input"
							bind:value={tagInput}
							onkeydown={onTagKey}
							onblur={() => tagInput.trim() && addTag(tagInput)}
							list="known-tags"
							placeholder={d.tags.length ? 'Add' : 'Add a tag'}
							aria-label="Add a tag"
							maxlength="50"
						/>
						<datalist id="known-tags">
							{#each knownTags.filter((k) => !d!.tags.some((t) => t.toLowerCase() === k.toLowerCase())) as k (k)}
								<option value={k}></option>
							{/each}
						</datalist>
					</div>
				</div>

				<div class="row top">
					<span class="label">Notes</span>
					<textarea bind:value={d.description} rows="4" placeholder="Add notes" aria-label="Notes"></textarea>
				</div>

				<div class="row top">
					<span class="label">Subtasks</span>
					<div class="steps">
						{#if subtasks.length}
							<ul class="subs">
								{#each subtasks as s (s.id)}
									<li class:done={!isOpen(s)}>
										<input
											type="checkbox"
											checked={!isOpen(s)}
											onchange={() => oncompletesub?.(s)}
											aria-label="Mark “{s.title}” done"
										/>
										<button type="button" class="sub-title" onclick={() => onopen?.(s)}>{s.title}</button>
										{#if s.due}<small>{dueText(s.due)}</small>{/if}
									</li>
								{/each}
							</ul>
						{/if}
						<div class="add-sub">
							<input
								bind:value={newSub}
								placeholder="Add a subtask"
								aria-label="Add a subtask"
								maxlength="1000"
								disabled={addingSub}
								onkeydown={(e) => {
									if (e.key === 'Enter') addSubtask(e);
								}}
							/>
						</div>
						{#if ai}
							{#if steps?.length}
								<ul>
									{#each steps as s, k (k)}
										<li>
											<label>
												<input type="checkbox" bind:checked={s.on} />
												<span>{s.title}</span>
												{#if s.due}<small>{dueText(s.due)}</small>{/if}
											</label>
										</li>
									{/each}
								</ul>
								<div class="step-buttons">
									<button type="button" class="ghost small" onclick={() => (steps = null)} disabled={stepping}>Discard</button>
									<button
										type="button"
										class="ai-btn"
										onclick={addSteps}
										disabled={stepping || !steps.some((s) => s.on)}
									>
										{stepping ? 'Adding…' : `Add ${steps.filter((s) => s.on).length} subtasks`}
									</button>
								</div>
							{:else}
								<button type="button" class="ai-btn" onclick={breakDown} disabled={stepping}>
									{stepping ? 'Thinking…' : '✦ Suggest steps'}
								</button>
							{/if}
						{/if}
					</div>
				</div>
			</div>

			{#if error}<p class="error" role="alert">{error}</p>{/if}

			<footer>
				<button type="button" class="danger" class:armed={confirmDelete} onclick={remove} disabled={busy}>
					{confirmDelete ? 'Really delete?' : 'Delete'}
				</button>
				<span class="spacer"></span>
				<button type="button" class="ghost" onclick={() => dialog?.close()} disabled={busy}>Cancel</button>
				<button type="submit" class="primary" disabled={busy || !d.title.trim() || (d.hasDue && !d.dueDate)}>
					{busy ? 'Saving…' : 'Save'}
				</button>
			</footer>
		</form>
	{/if}
</dialog>

<style>
	dialog {
		border: 1px solid var(--border);
		border-radius: 20px;
		padding: 0;
		width: min(30rem, calc(100vw - 2rem));
		background: var(--surface);
		color: var(--text);
		box-shadow: 0 30px 80px -20px rgb(0 0 0 / 0.45);
		overflow: hidden;
	}
	dialog[open] {
		animation: pop 0.22s cubic-bezier(0.2, 0.9, 0.3, 1.2);
	}
	@keyframes pop {
		from {
			opacity: 0;
			transform: translateY(8px) scale(0.97);
		}
	}
	dialog::backdrop {
		background: rgb(20 18 14 / 0.35);
		backdrop-filter: blur(3px);
	}
	header {
		padding: 1.1rem 1.5rem 1rem;
		background: linear-gradient(
			160deg,
			color-mix(in srgb, var(--cal) 22%, var(--surface)),
			color-mix(in srgb, var(--cal) 6%, var(--surface))
		);
		border-bottom: 1px solid color-mix(in srgb, var(--cal) 20%, var(--border));
	}
	.kicker {
		font-size: 0.68rem;
		font-weight: 600;
		letter-spacing: 0.08em;
		text-transform: uppercase;
		color: color-mix(in srgb, var(--cal) 60%, var(--muted));
	}
	.title {
		display: block;
		width: 100%;
		margin-top: 0.2rem;
		border: none;
		background: none;
		color: var(--text);
		font-family: var(--display);
		font-size: 1.9rem;
		line-height: 1.15;
		padding: 0;
		outline: none;
	}
	.rows {
		padding: 0.5rem 1.5rem 0.25rem;
	}
	.row {
		display: flex;
		align-items: center;
		gap: 1rem;
		padding: 0.6rem 0;
		border-bottom: 1px solid var(--border);
	}
	.row:last-child {
		border-bottom: none;
	}
	.row.top {
		align-items: flex-start;
	}
	.label {
		width: 4.2rem;
		flex: none;
		font-size: 0.75rem;
		color: var(--muted);
	}
	.when {
		display: flex;
		flex-direction: column;
		gap: 0.45rem;
	}
	.inputs {
		display: flex;
		align-items: center;
		gap: 0.4rem;
		flex-wrap: wrap;
	}
	.check-label {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		font-size: 0.85rem;
		cursor: pointer;
		accent-color: var(--cal);
	}
	input[type='date'],
	input[type='time'],
	select,
	textarea {
		font: inherit;
		color: var(--text);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: 8px;
		padding: 0.35rem 0.5rem;
	}
	select {
		flex: 1;
	}
	textarea {
		flex: 1;
		resize: vertical;
	}
	.segmented {
		display: flex;
		padding: 3px;
		border-radius: 999px;
		background: var(--surface-2);
		border: 1px solid var(--border);
	}
	.segmented button {
		border: none;
		background: none;
		color: var(--muted);
		padding: 0.25rem 0.75rem;
		border-radius: 999px;
		cursor: pointer;
		font-weight: 500;
		font-size: 0.85rem;
	}
	.segmented button.active {
		background: var(--surface);
		color: var(--text);
		box-shadow:
			0 1px 2px rgb(0 0 0 / 0.08),
			0 0 0 1px var(--border);
	}
	.segmented .p1.active {
		color: var(--danger);
	}
	.segmented .p5.active {
		color: color-mix(in srgb, #f5a524 75%, var(--text));
	}
	.error {
		margin: 0;
		padding: 0 1.5rem 0.5rem;
		color: var(--danger);
		font-size: 0.82rem;
	}
	footer {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		padding: 0.9rem 1.5rem 1.2rem;
	}
	.spacer {
		flex: 1;
	}
	footer button {
		border-radius: 999px;
		padding: 0.5rem 1.1rem;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
	}
	footer button:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.primary {
		background: var(--cal);
		color: white;
		box-shadow: 0 6px 16px -8px var(--cal);
	}
	.ghost {
		background: none;
		border-color: var(--border);
	}
	.ghost:hover {
		background: var(--hover);
	}
	.danger {
		background: none;
		color: var(--danger);
		padding-inline: 0.6rem;
	}
	.danger:hover,
	.danger.armed {
		background: color-mix(in srgb, var(--danger) 12%, transparent);
	}
	.steps {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
		min-width: 0;
	}
	.steps ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 0.3rem;
	}
	.steps label {
		display: flex;
		align-items: baseline;
		gap: 0.45rem;
		font-size: 0.88rem;
		cursor: pointer;
	}
	.steps small {
		margin-left: auto;
		color: var(--muted);
		white-space: nowrap;
	}
	.step-buttons {
		display: flex;
		justify-content: flex-end;
		gap: 0.4rem;
	}
	.small {
		border-radius: 999px;
		padding: 0.25rem 0.75rem;
		font-size: 0.8rem;
		cursor: pointer;
		color: var(--text);
		border: 1px solid var(--border);
	}
	.small:disabled {
		opacity: 0.6;
		cursor: default;
	}
	/* AI actions are quiet text buttons, as in the event editor. */
	.ai-btn {
		align-self: flex-start;
		border: none;
		background: none;
		padding: 0.2rem 0;
		font: inherit;
		font-size: 0.8rem;
		font-weight: 500;
		color: color-mix(in srgb, var(--cal) 75%, var(--text));
		cursor: pointer;
	}
	.ai-btn:hover:not(:disabled) {
		text-decoration: underline;
	}
	.ai-btn:disabled {
		color: var(--muted);
		cursor: default;
	}

	/* Long tasks scroll inside the dialog; header and footer stay put. */
	form {
		display: flex;
		flex-direction: column;
		max-height: calc(100dvh - 2rem);
	}
	.rows {
		overflow-y: auto;
		min-height: 0;
	}

	.kicker-link {
		border: none;
		background: none;
		padding: 0;
		font: inherit;
		color: inherit;
		text-decoration: underline;
		cursor: pointer;
	}
	.muted {
		font-size: 0.85rem;
		color: var(--muted);
	}
	.repeat {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 0.45rem;
	}
	.repeat select {
		flex: none;
	}
	.num {
		width: 3.2rem;
		font: inherit;
		color: var(--text);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: 8px;
		padding: 0.35rem 0.4rem;
	}
	.days {
		display: flex;
		gap: 0.25rem;
	}
	.day {
		width: 2rem;
		height: 2rem;
		border-radius: 50%;
		border: 1px solid var(--border);
		background: none;
		color: var(--muted);
		font-size: 0.75rem;
		font-weight: 600;
		cursor: pointer;
	}
	.day.on {
		background: var(--cal);
		border-color: var(--cal);
		color: white;
	}
	.chips {
		flex: 1;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0.35rem;
		min-width: 0;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 0.2rem;
		padding: 0.15rem 0.3rem 0.15rem 0.6rem;
		border-radius: 999px;
		background: color-mix(in srgb, var(--cal) 10%, var(--surface-2));
		border: 1px solid var(--border);
		font-size: 0.8rem;
	}
	.chip button {
		border: none;
		background: none;
		color: var(--muted);
		cursor: pointer;
		font-size: 0.95rem;
		line-height: 1;
		padding: 0 0.2rem;
	}
	.chip button:hover {
		color: var(--text);
	}
	.add-select {
		flex: none;
		font-size: 0.8rem;
		padding: 0.2rem 0.4rem;
		color: var(--muted);
	}
	.tag-input,
	.add-sub input {
		flex: 1;
		min-width: 5rem;
		font: inherit;
		font-size: 0.85rem;
		color: var(--text);
		background: none;
		border: none;
		outline: none;
		padding: 0.3rem 0;
	}
	.subs li {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		font-size: 0.88rem;
		accent-color: var(--cal);
	}
	.sub-title {
		flex: 1;
		min-width: 0;
		text-align: left;
		border: none;
		background: none;
		padding: 0.1rem 0;
		font: inherit;
		color: var(--text);
		cursor: pointer;
		overflow-wrap: anywhere;
	}
	.sub-title:hover {
		text-decoration: underline;
	}
	.subs li.done .sub-title {
		text-decoration: line-through;
		color: var(--faint);
	}
	.subs small {
		color: var(--muted);
		white-space: nowrap;
	}
</style>
