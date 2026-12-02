<script lang="ts">
	import { api } from '#lib/api.ts';
	import { describe } from '#lib/actions.ts';
	import { formatDate, formatTime, parseLocal } from '#lib/dates.ts';
	import type { CalendarInfo, Parsed, TimeSuggestion } from '#lib/types.ts';
	import { draftError, draftForRange, draftTimes, shiftEnd, type Draft } from '#lib/draft.ts';
	import { DAYS, buildRepeat, dayName, describeRepeat, parseRepeat, type Freq } from '#lib/repeat.ts';

	interface Props {
		draft: Draft | null;
		calendars: CalendarInfo[];
		colorOf: (id: string) => string;
		onclose: () => void;
		/** Persist the draft; throw to show an error and keep the editor open. */
		onsave: (d: Draft) => Promise<void>;
		ondelete: (d: Draft) => Promise<void>;
		/** Offer the AI helpers (describe it, suggest times, write notes). */
		ai?: boolean;
		/** The description held more than one event, or tasks: review them elsewhere. */
		onparsed?: (p: Parsed) => void;
	}
	let { draft, calendars, colorOf, onclose, onsave, ondelete, ai = false, onparsed }: Props = $props();

	let aiInput: HTMLTextAreaElement | undefined = $state();
	let aiText = $state('');
	let parsing = $state(false);

	/** Grow the description box with its text, up to a few lines. */
	function fitAi() {
		if (!aiInput) return;
		aiInput.style.height = 'auto';
		aiInput.style.height = `${Math.min(aiInput.scrollHeight, 140)}px`;
	}

	/** Read the description; one event fills in the form, anything more goes to review. */
	async function aiFill(e?: Event) {
		e?.preventDefault();
		if (!d || !aiText.trim() || parsing) return;
		parsing = true;
		aiError = null;
		try {
			const r = await api.ai.parse(aiText);
			if (r.events.length === 1 && !r.todos.length) {
				const ev = r.events[0];
				const calendar = calendars.some((c) => c.id === ev.calendar) ? ev.calendar : d.calendar;
				d = {
					...draftForRange(calendar, ev.start, ev.end, ev.all_day),
					title: ev.title,
					location: ev.location,
					description: ev.description
				};
				aiText = '';
				queueMicrotask(fitAi);
			} else if (!r.events.length && !r.todos.length) {
				aiError = "Couldn't find an event in that.";
			} else {
				onparsed?.(r);
			}
		} catch (err) {
			aiError = describe(err, 'Could not read that');
		}
		parsing = false;
	}

	let suggestions = $state<TimeSuggestion[] | null>(null);
	let suggesting = $state(false);
	let writing = $state(false);
	let aiError = $state<string | null>(null);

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
		suggestions = null;
		aiError = null;
		aiText = '';
		parsing = false;
	});

	/** The draft's length in minutes (an hour for all-day drafts). */
	function durationMinutes(x: Draft): number {
		if (x.allDay) return 60;
		const { start, end } = draftTimes(x);
		const m = Math.round((parseLocal(end).getTime() - parseLocal(start).getTime()) / 60_000);
		return Math.min(Math.max(m, 15), 12 * 60);
	}

	async function suggestTimes() {
		if (!d || suggesting) return;
		if (!d.title.trim()) {
			aiError = 'Add a title first, so the suggestions fit the event.';
			return;
		}
		suggesting = true;
		aiError = null;
		try {
			const r = await api.ai.suggestTimes({
				title: d.title.trim(),
				location: d.location.trim() || undefined,
				duration_minutes: durationMinutes(d),
				from: d.startDate,
				days: 7
			});
			suggestions = r.suggestions;
			if (!r.suggestions.length) aiError = 'No free time found that week.';
		} catch (err) {
			aiError = describe(err, 'Could not suggest times');
		}
		suggesting = false;
	}

	function pick(s: TimeSuggestion) {
		if (!d) return;
		d.allDay = false;
		d.startDate = s.start.slice(0, 10);
		d.startTime = s.start.slice(11, 16);
		d.endDate = s.end.slice(0, 10);
		d.endTime = s.end.slice(11, 16);
		suggestions = null;
	}

	async function writeNotes() {
		if (!d || writing) return;
		if (!d.title.trim() || timeError) {
			aiError = 'Add a title and times first.';
			return;
		}
		writing = true;
		aiError = null;
		try {
			const { start, end } = draftTimes(d);
			const r = await api.ai.describe({
				title: d.title.trim(),
				location: d.location.trim() || undefined,
				start,
				end,
				description: d.description.trim() || undefined
			});
			d.description = r.description;
		} catch (err) {
			aiError = describe(err, 'Could not write the notes');
		}
		writing = false;
	}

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

	// ---- repeat ----

	/** The draft's repeat rule, read for the controls. */
	const rep = $derived(d ? parseRepeat(d.repeat) : null);
	const units: Record<Freq, string> = { DAILY: 'day', WEEKLY: 'week', MONTHLY: 'month', YEARLY: 'year' };

	function setFreq(value: string) {
		if (!d) return;
		if (value === 'none') d.repeat = '';
		else if (value !== 'custom') {
			const old = rep && rep !== 'custom' ? rep : null;
			d.repeat = buildRepeat({
				freq: value as Freq,
				interval: old?.interval ?? 1,
				days: value === 'WEEKLY' ? (old?.days ?? []) : []
			});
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
					autofocus={!(ai && d.mode === 'create')}
					maxlength="1000"
					aria-label="Title"
				/>
			</header>

			<div class="rows">
				{#if ai && d.mode === 'create'}
					<div class="row top describe" class:busy={parsing}>
						<span class="spark" aria-hidden="true">✦</span>
						<!-- svelte-ignore a11y_autofocus -->
						<textarea
							class="plain"
							bind:this={aiInput}
							bind:value={aiText}
							rows="1"
							autofocus
							maxlength="20000"
							placeholder={parsing ? 'Reading…' : 'Or describe it, or paste an email, and press Enter'}
							aria-label="Describe the event"
							oninput={fitAi}
							onkeydown={(e) => {
								if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) aiFill(e);
							}}
							disabled={parsing}
						></textarea>
						{#if aiText.trim() && !parsing}
							<button type="button" class="text-btn" onclick={aiFill}>Fill in</button>
						{/if}
					</div>
				{/if}
				<div class="row">
					<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="6" /><path d="M8 4.5V8l2.5 1.5" /></svg>
					<div class="when">
						{#if d.recurring}
							<p class="note">Repeats · changing the time moves every occurrence.</p>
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
									aria-label="Start date"
								/>
								{#if !d.allDay}
									<input
										type="time"
										step="300"
										bind:value={d.startTime}
										onfocus={rememberStart}
										onchange={startChanged}
										aria-label="Start time"
									/>
								{/if}
							</div>
							<span class="label">Ends</span>
							<div class="point">
								<input type="date" bind:value={d.endDate} aria-label="End date" />
								{#if !d.allDay}
									<input
										type="time"
										step="300"
										bind:value={d.endTime}
										aria-label="End time"
									/>
								{/if}
							</div>
						</div>
						{#if timeError}<p class="field-error">{timeError}</p>{/if}
						{#if ai}
							<div class="ai-row">
								<button type="button" class="ai-btn" onclick={suggestTimes} disabled={suggesting}>
									{suggesting ? 'Looking…' : '✦ Suggest times'}
								</button>
								{#each suggestions ?? [] as s (s.start)}
									<button type="button" class="slot" title={s.reason} onclick={() => pick(s)}>
										{formatDate(s.start)}, {formatTime(s.start)}
										<small>{s.reason}</small>
									</button>
								{/each}
							</div>
						{/if}
					</div>
				</div>

				<div class="row top">
					<svg viewBox="0 0 16 16" aria-hidden="true"
						><path d="M2.5 7.5V6a2 2 0 0 1 2-2h8.5m0 0-2-2m2 2-2 2M13.5 8.5V10a2 2 0 0 1-2 2H3m0 0 2 2m-2-2 2-2" /></svg
					>
					<div class="repeat">
						<div class="inputs">
							<select
								value={!rep ? 'none' : rep === 'custom' ? 'custom' : rep.freq}
								onchange={(e) => setFreq(e.currentTarget.value)}
								aria-label="Repeat"
							>
								<option value="none">Does not repeat</option>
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

				<div class="row">
					<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="2.5" y="3.5" width="11" height="9.5" rx="2" /><path d="M2.5 6.5h11" /></svg>
					<select
						value={d.busy ? 'busy' : 'free'}
						onchange={(e) => d && (d.busy = e.currentTarget.value === 'busy')}
						aria-label="Show as"
					>
						<option value="busy">Busy</option>
						<option value="free">Free</option>
					</select>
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
					{#if ai}
						<button type="button" class="ai-btn" onclick={writeNotes} disabled={writing} title="Write notes you can share">
							{writing ? 'Writing…' : '✦ Write'}
						</button>
					{/if}
				</div>
			</div>

			{#if aiError}<p class="error" role="status">{aiError}</p>{/if}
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
		width: min(34rem, calc(100vw - 1rem));
		max-height: calc(100dvh - 1rem);
		background: var(--surface);
		color: var(--text);
		box-shadow: 0 30px 80px -20px rgb(0 0 0 / 0.45);
		overflow-x: hidden;
		overflow-y: auto;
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
	.repeat {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 0.45rem;
	}
	.inputs {
		display: flex;
		align-items: center;
		gap: 0.45rem;
		flex-wrap: wrap;
	}
	.repeat select {
		flex: none;
	}
	.muted {
		font-size: 0.85rem;
		color: var(--muted);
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
	/* The "describe it" row: an ordinary editor row, with ✦ where the others have icons. */
	.spark {
		width: 1.05rem;
		flex: none;
		text-align: center;
		color: color-mix(in srgb, var(--cal) 70%, var(--muted));
		margin-top: 0.35rem;
	}
	.describe textarea {
		max-height: 140px;
	}
	.describe.busy textarea {
		opacity: 0.6;
	}
	/* AI actions are quiet text buttons, like links in the form. */
	.text-btn,
	.ai-btn {
		flex: none;
		border: none;
		background: none;
		padding: 0.35rem 0;
		font: inherit;
		font-size: 0.8rem;
		font-weight: 500;
		color: color-mix(in srgb, var(--cal) 75%, var(--text));
		cursor: pointer;
		align-self: flex-start;
		white-space: nowrap;
	}
	.text-btn:hover,
	.ai-btn:hover:not(:disabled) {
		text-decoration: underline;
	}
	.ai-btn:disabled {
		color: var(--muted);
		cursor: default;
	}
	.ai-row {
		display: flex;
		flex-wrap: wrap;
		gap: 0.35rem;
		align-items: stretch;
	}
	.slot {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		border: 1px solid var(--border);
		background: var(--surface-2);
		color: var(--text);
		border-radius: 10px;
		padding: 0.25rem 0.6rem;
		font-size: 0.8rem;
		cursor: pointer;
		text-align: left;
	}
	.slot:hover {
		border-color: var(--cal);
	}
	.slot small {
		color: var(--muted);
		font-size: 0.7rem;
	}
	@media (max-width: 520px) {
		.hint {
			display: none;
		}
	}
</style>
