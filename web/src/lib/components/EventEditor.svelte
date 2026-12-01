<script lang="ts">
	import type { CalendarInfo } from '#lib/types.ts';
	import { draftError, shiftEnd, type Draft } from '#lib/draft.ts';

	interface Props {
		draft: Draft | null;
		calendars: CalendarInfo[];
		colorOf: (id: string) => string;
		onclose: () => void;
		/** Persist the draft; throw to show an error and keep the editor open. */
		onsave: (d: Draft) => Promise<void>;
		ondelete: (d: Draft) => Promise<void>;
	}
	let { draft, calendars, colorOf, onclose, onsave, ondelete }: Props = $props();

	let dialog: HTMLDialogElement | undefined = $state();
	let d = $state<Draft | null>(null);
	let busy = $state(false);
	let error = $state<string | null>(null);
	let confirmDelete = $state(false);

	// Work on a copy so Cancel discards changes.
	$effect(() => {
		d = draft ? { ...draft } : null;
		error = null;
		confirmDelete = false;
		busy = false;
	});

	$effect(() => {
		if (!dialog) return;
		if (d && !dialog.open) dialog.showModal();
		if (!d && dialog.open) dialog.close();
	});

	const timeError = $derived(d ? draftError(d) : null);

	let startBefore = { date: '', time: '' };
	const rememberStart = () => d && (startBefore = { date: d.startDate, time: d.startTime });
	// Inputs fire `change` on every step, so shift by the difference since the last change.
	function startChanged() {
		if (!d || !d.startDate || !startBefore.date) return;
		shiftEnd(d, startBefore);
		rememberStart();
	}

	function toggleAllDay() {
		if (!d) return;
		d.allDay = !d.allDay;
		if (!d.allDay && d.startDate === d.endDate && d.endTime <= d.startTime) {
			d.startTime = '09:00';
			d.endTime = '10:00';
		}
	}

	async function save(e?: Event) {
		e?.preventDefault();
		if (!d || busy || timeError) return;
		busy = true;
		error = null;
		try {
			await onsave($state.snapshot(d));
		} catch (err) {
			error = err instanceof Error ? err.message : String(err);
			busy = false;
		}
	}

	async function remove() {
		if (!d || busy) return;
		if (!confirmDelete) {
			confirmDelete = true;
			return;
		}
		busy = true;
		try {
			await ondelete($state.snapshot(d));
		} catch (err) {
			error = err instanceof Error ? err.message : String(err);
			busy = false;
			confirmDelete = false;
		}
	}

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) save(e);
	}
</script>

<dialog
	bind:this={dialog}
	onclose={onclose}
	onclick={(e) => e.target === dialog && dialog?.close()}
	{onkeydown}
	aria-label={d?.mode === 'create' ? 'New event' : 'Edit event'}
>
	{#if d}
		<form onsubmit={save} style:--cal={colorOf(d.calendar)}>
			<header>
				<span class="kicker">{d.mode === 'create' ? 'New event' : 'Edit event'}</span>
				<!-- svelte-ignore a11y_autofocus -->
				<input
					class="title"
					bind:value={d.title}
					placeholder="Add a title"
					autofocus
					maxlength="1000"
					aria-label="Title"
				/>
			</header>

			<div class="rows">
				<div class="row">
					<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6" /><path d="M8 4.5V8l2.5 1.5" /></svg>
					<div class="when">
						{#if d.recurring}
							<p class="note">Repeats · changing the time of a series arrives in Phase 5.</p>
						{/if}
						<label class="switch">
							<input type="checkbox" checked={d.allDay} onchange={toggleAllDay} disabled={d.recurring} />
							<span class="track"><span class="thumb"></span></span>
							All day
						</label>
						<div class="range">
							<span class="label">Starts</span>
							<div class="point">
								<input
									type="date"
									bind:value={d.startDate}
									onfocus={rememberStart}
									onchange={startChanged}
									disabled={d.recurring}
									aria-label="Start date"
								/>
								{#if !d.allDay}
									<input
										type="time"
										step="300"
										bind:value={d.startTime}
										onfocus={rememberStart}
										onchange={startChanged}
										disabled={d.recurring}
										aria-label="Start time"
									/>
								{/if}
							</div>
							<span class="label">Ends</span>
							<div class="point">
								<input type="date" bind:value={d.endDate} disabled={d.recurring} aria-label="End date" />
								{#if !d.allDay}
									<input
										type="time"
										step="300"
										bind:value={d.endTime}
										disabled={d.recurring}
										aria-label="End time"
									/>
								{/if}
							</div>
						</div>
						{#if timeError}<p class="field-error">{timeError}</p>{/if}
					</div>
				</div>

				<div class="row">
					<span class="swatch" aria-hidden="true"></span>
					<select bind:value={d.calendar} aria-label="Calendar">
						{#each calendars as c (c.id)}
							<option value={c.id}>{c.name}</option>
						{/each}
					</select>
				</div>

				<div class="row">
					<svg viewBox="0 0 16 16" aria-hidden="true"
						><path d="M8 14.5s4.5-4.2 4.5-7.8a4.5 4.5 0 0 0-9 0c0 3.6 4.5 7.8 4.5 7.8Z" /><circle
							cx="8"
							cy="6.7"
							r="1.6"
						/></svg
					>
					<input class="plain" bind:value={d.location} placeholder="Add a location" maxlength="2000" aria-label="Location" />
				</div>

				<div class="row top">
					<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3 4h10M3 8h10M3 12h6" /></svg>
					<textarea
						class="plain"
						bind:value={d.description}
						placeholder="Add notes"
						rows="4"
						aria-label="Notes"
					></textarea>
				</div>
			</div>

			{#if error}<p class="error" role="alert">{error}</p>{/if}

			<footer>
				{#if d.mode === 'edit'}
					<button type="button" class="danger" class:armed={confirmDelete} onclick={remove} disabled={busy}>
						{confirmDelete ? (d.recurring ? 'Delete every occurrence?' : 'Really delete?') : 'Delete'}
					</button>
				{/if}
				<span class="spacer"></span>
				<span class="hint">⌘↵ to save</span>
				<button type="button" class="ghost" onclick={() => dialog?.close()} disabled={busy}>Cancel</button>
				<button type="submit" class="primary" disabled={busy || !!timeError}>
					{busy ? 'Saving…' : d.mode === 'create' ? 'Create' : 'Save'}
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
		width: min(34rem, calc(100vw - 2rem));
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
		transition: background 0.3s;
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
		font-size: 2rem;
		line-height: 1.15;
		padding: 0;
		outline: none;
	}
	.title::placeholder {
		color: color-mix(in srgb, var(--text) 35%, transparent);
	}
	.rows {
		padding: 0.75rem 1.5rem 0.25rem;
		display: flex;
		flex-direction: column;
	}
	.row {
		display: flex;
		align-items: center;
		gap: 0.9rem;
		padding: 0.55rem 0;
		border-bottom: 1px solid var(--border);
	}
	.row:last-child {
		border-bottom: none;
	}
	.row.top {
		align-items: flex-start;
	}
	.row > svg {
		width: 1.05rem;
		height: 1.05rem;
		flex: none;
		fill: none;
		stroke: var(--muted);
		stroke-width: 1.5;
		stroke-linecap: round;
		stroke-linejoin: round;
		margin-top: 0.1rem;
	}
	.row.top > svg {
		margin-top: 0.45rem;
	}
	.swatch {
		width: 1.05rem;
		height: 1.05rem;
		border-radius: 50%;
		background: var(--cal);
		flex: none;
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--cal) 25%, transparent);
	}
	.when {
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
		flex: 1;
		min-width: 0;
	}
	.range {
		display: grid;
		grid-template-columns: auto 1fr;
		align-items: center;
		gap: 0.4rem 0.75rem;
	}
	.label {
		font-size: 0.75rem;
		color: var(--muted);
		min-width: 2.8rem;
	}
	.point {
		display: flex;
		gap: 0.35rem;
		flex-wrap: wrap;
	}
	input[type='date'],
	input[type='time'],
	select {
		font: inherit;
		color: var(--text);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: 8px;
		padding: 0.35rem 0.5rem;
		font-variant-numeric: tabular-nums;
	}
	input:disabled,
	select:disabled {
		opacity: 0.55;
	}
	select {
		flex: 1;
		cursor: pointer;
	}
	.plain {
		flex: 1;
		font: inherit;
		color: var(--text);
		background: none;
		border: none;
		outline: none;
		padding: 0.35rem 0;
		resize: vertical;
	}
	.plain::placeholder {
		color: var(--faint);
	}
	.note {
		margin: 0;
		font-size: 0.8rem;
		color: var(--muted);
	}
	.field-error,
	.error {
		margin: 0;
		color: var(--danger);
		font-size: 0.82rem;
	}
	.error {
		padding: 0 1.5rem 0.5rem;
	}
	.switch {
		display: inline-flex;
		align-items: center;
		gap: 0.45rem;
		font-size: 0.85rem;
		cursor: pointer;
		width: fit-content;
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
		background: var(--cal);
	}
	.switch input:checked + .track .thumb {
		transform: translateX(0.8rem);
	}
	.switch input:focus-visible + .track {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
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
	.hint {
		font-size: 0.72rem;
		color: var(--faint);
		margin-right: 0.25rem;
	}
	footer button {
		border-radius: 999px;
		padding: 0.5rem 1.1rem;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
		transition:
			background 0.15s,
			color 0.15s;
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
	.primary:not(:disabled):hover {
		filter: brightness(1.08);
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
	@media (max-width: 520px) {
		.hint {
			display: none;
		}
	}
</style>
