<script lang="ts">
	import type { TodoBody } from '#lib/types.ts';
	import type { CalendarInfo, Todo } from '#lib/types.ts';

	interface Props {
		task: Todo | null;
		lists: CalendarInfo[];
		colorOf: (id: string) => string;
		onclose: () => void;
		/** Persist changes; throw to show an error and keep the editor open. */
		onsave: (task: Todo, body: TodoBody & { calendar?: string }) => Promise<void>;
		ondelete: (task: Todo) => Promise<void>;
	}
	let { task, lists, colorOf, onclose, onsave, ondelete }: Props = $props();

	interface Draft {
		title: string;
		description: string;
		list: string;
		hasDue: boolean;
		dueDate: string;
		hasTime: boolean;
		dueTime: string;
		priority: number;
	}

	let dialog: HTMLDialogElement | undefined = $state();
	let d = $state<Draft | null>(null);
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
			priority: t.priority ?? 0
		};
	}

	$effect(() => {
		d = task ? toDraft(task) : null;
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
		return b;
	}

	async function save(e?: Event) {
		e?.preventDefault();
		if (!d || !task || busy || !d.title.trim()) return;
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
				<span class="kicker">Task{task.recurring ? ' · repeats' : ''}</span>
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
					<span class="label">Notes</span>
					<textarea bind:value={d.description} rows="4" placeholder="Add notes" aria-label="Notes"></textarea>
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
</style>
