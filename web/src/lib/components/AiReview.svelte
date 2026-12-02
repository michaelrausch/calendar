<script lang="ts">
	import { api } from '#lib/api.ts';
	import { describe, dueText } from '#lib/actions.ts';
	import { formatSpan } from '#lib/dates.ts';
	import { draftForRange, type Draft } from '#lib/draft.ts';
	import { toast } from '#lib/toasts.svelte.ts';
	import type { CalendarInfo, Parsed, ParsedEvent, ParsedTodo } from '#lib/types.ts';

	// Review what the AI read from a description that held several events or
	// tasks, then add the ones to keep.

	interface Props {
		/** What was read; the dialog is open while this is set. */
		parsed: Parsed | null;
		eventCalendars: CalendarInfo[];
		taskLists: CalendarInfo[];
		defaultCalendar: string | undefined;
		defaultTaskList: string | undefined;
		colorOf: (id: string) => string;
		onclose: () => void;
		/** Open one event in the editor to check and save it there. */
		onedit: (d: Draft) => void;
		/** Items were added: reload. */
		onadded: () => void;
	}
	let { parsed, eventCalendars, taskLists, defaultCalendar, defaultTaskList, colorOf, onclose, onedit, onadded }: Props =
		$props();

	type Item =
		| { kind: 'event'; on: boolean; e: ParsedEvent; calendar: string }
		| { kind: 'todo'; on: boolean; t: ParsedTodo; calendar: string };

	let dialog: HTMLDialogElement | undefined = $state();
	let items = $state<Item[]>([]);
	let busy = $state(false);
	let error = $state<string | null>(null);

	$effect(() => {
		if (!dialog) return;
		if (parsed && !dialog.open) {
			items = [
				...parsed.events.map((e) => ({ kind: 'event' as const, on: true, e, calendar: e.calendar || defaultCalendar || '' })),
				...parsed.todos.map((t) => ({ kind: 'todo' as const, on: true, t, calendar: t.calendar || defaultTaskList || '' }))
			];
			error = null;
			busy = false;
			dialog.showModal();
		}
		if (!parsed && dialog.open) dialog.close();
	});

	const chosen = $derived(items.filter((i) => i.on).length);

	function toDraft(i: Extract<Item, { kind: 'event' }>): Draft {
		const d = draftForRange(i.calendar, i.e.start, i.e.end, i.e.all_day);
		return { ...d, title: i.e.title, location: i.e.location, description: i.e.description };
	}

	async function add() {
		if (busy) return;
		busy = true;
		error = null;
		let added = 0;
		const failed: string[] = [];
		for (const i of items.filter((i) => i.on)) {
			try {
				if (i.kind === 'event') {
					const { title, location, description, start, end } = i.e;
					await api.createEvent(i.calendar, { title, location, description, start, end });
				} else {
					const { title, description, due, priority } = i.t;
					await api.createTodo(i.calendar, {
						title,
						...(description ? { description } : {}),
						...(due ? { due } : {}),
						...(priority ? { priority } : {})
					});
				}
				added++;
				i.on = false;
			} catch (err) {
				failed.push(describe(err, i.kind === 'event' ? i.e.title : i.t.title));
			}
		}
		busy = false;
		if (added) {
			toast(`Added ${added} item${added === 1 ? '' : 's'}`, 'success');
			onadded();
		}
		if (failed.length) error = failed.join('\n');
		else dialog?.close();
	}
</script>

<dialog
	bind:this={dialog}
	{onclose}
	onclick={(e) => e.target === dialog && dialog?.close()}
	onkeydown={(e) => e.key === 'Enter' && (e.metaKey || e.ctrlKey) && add()}
	aria-label="Add these"
>
	{#if parsed}
		<header>
			<span class="kicker">✦ Found {items.length} items</span>
			<p class="lede">Untick anything you don't want, then add the rest.</p>
		</header>

		<ul class="items">
			{#each items as item, k (k)}
				<li style:--cal={colorOf(item.calendar)}>
					<input type="checkbox" bind:checked={item.on} aria-label="Add this" />
					<div class="body">
						{#if item.kind === 'event'}
							<strong>{item.e.title || 'Untitled'}</strong>
							<span class="meta">
								{formatSpan(item.e.start, item.e.end, item.e.all_day)}{item.e.location ? ` · ${item.e.location}` : ''}
							</span>
						{:else}
							<strong><span class="ring" aria-hidden="true"></span>{item.t.title}</strong>
							<span class="meta">
								Task{item.t.due ? ` · due ${dueText(item.t.due)}` : ''}{item.t.priority && item.t.priority <= 4 ? ' · high priority' : ''}
							</span>
						{/if}
					</div>
					<select bind:value={item.calendar} aria-label="Calendar">
						{#each item.kind === 'event' ? eventCalendars : taskLists as c (c.id)}
							<option value={c.id}>{c.name}</option>
						{/each}
					</select>
					{#if item.kind === 'event'}
						{@const ev = item}
						<button
							type="button"
							class="ghost small"
							onclick={() => {
								dialog?.close();
								onedit(toDraft(ev));
							}}>Edit…</button
						>
					{/if}
				</li>
			{/each}
		</ul>

		{#if error}<p class="error" role="alert">{error}</p>{/if}

		<footer>
			<span class="spacer"></span>
			<span class="hint">⌘↵</span>
			<button type="button" class="ghost" onclick={() => dialog?.close()} disabled={busy}>Cancel</button>
			<button type="button" class="primary" onclick={add} disabled={busy || !chosen}>
				{busy ? 'Adding…' : `Add ${chosen}`}
			</button>
		</footer>
	{/if}
</dialog>

<style>
	dialog {
		border: 1px solid var(--border);
		border-radius: 20px;
		padding: 0;
		width: min(36rem, calc(100vw - 1rem));
		max-height: calc(100dvh - 1rem);
		background: var(--surface);
		color: var(--text);
		box-shadow: 0 30px 80px -20px rgb(0 0 0 / 0.45);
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
		padding: 1.1rem 1.5rem 0.5rem;
	}
	.kicker {
		font-size: 0.68rem;
		font-weight: 600;
		letter-spacing: 0.08em;
		text-transform: uppercase;
		color: var(--accent);
	}
	.lede {
		margin: 0.3rem 0 0;
		color: var(--muted);
		font-size: 0.9rem;
	}
	.items {
		list-style: none;
		margin: 0.5rem 0;
		padding: 0 1.5rem;
		max-height: 55vh;
		overflow-y: auto;
	}
	.items li {
		display: flex;
		align-items: center;
		gap: 0.7rem;
		padding: 0.6rem 0 0.6rem 0.6rem;
		border-bottom: 1px solid var(--border);
		border-left: 3px solid var(--cal);
	}
	.body {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.meta {
		font-size: 0.8rem;
		color: var(--muted);
	}
	.ring {
		display: inline-block;
		width: 0.6rem;
		height: 0.6rem;
		border-radius: 50%;
		border: 1.5px solid currentColor;
		margin-right: 0.35rem;
	}
	select {
		font: inherit;
		font-size: 0.85rem;
		color: var(--text);
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: 8px;
		padding: 0.25rem 0.4rem;
		max-width: 9rem;
	}
	.error {
		margin: 0;
		padding: 0 1.5rem;
		color: var(--danger);
		font-size: 0.85rem;
		white-space: pre-line;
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
	}
	button {
		border-radius: 999px;
		padding: 0.5rem 1.1rem;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
	}
	button:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.primary {
		background: var(--accent);
		color: var(--accent-ink);
	}
	.ghost {
		background: none;
		border-color: var(--border);
		color: var(--text);
	}
	.ghost:hover {
		background: var(--hover);
	}
	.small {
		padding: 0.25rem 0.7rem;
		font-size: 0.8rem;
	}
</style>
