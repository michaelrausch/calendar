<script lang="ts">
	import { addDays, parseLocal } from '#lib/dates.ts';
	import type { View } from '#lib/calendarOptions.ts';

	interface Props {
		view: View;
		/** Visible range [start, end) as local strings. */
		rangeStart: string;
		rangeEnd: string;
		today: string;
		onprev: () => void;
		onnext: () => void;
		ontoday: () => void;
		onview: (view: View) => void;
		onnew: () => void;
	}
	let { view, rangeStart, rangeEnd, today, onprev, onnext, ontoday, onview, onnew }: Props = $props();

	const views: { id: View; label: string; key: string }[] = [
		{ id: 'today', label: 'Today', key: 'H' },
		{ id: 'timeGridDay', label: 'Day', key: 'D' },
		{ id: 'timeGridWeek', label: 'Week', key: 'W' },
		{ id: 'dayGridMonth', label: 'Month', key: 'M' },
		{ id: 'listWeek', label: 'Agenda', key: 'A' }
	];

	const month = (d: Date, style: 'long' | 'short' = 'long') =>
		new Intl.DateTimeFormat(undefined, { month: style }).format(d);

	const heading = $derived.by(() => {
		if (view === 'today') {
			return {
				big: 'Today',
				small: new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' }).format(
					parseLocal(today)
				),
				caption: ''
			};
		}
		const start = parseLocal(rangeStart);
		const last = parseLocal(addDays(rangeEnd.slice(0, 10), -1));
		if (view === 'dayGridMonth') {
			// A month grid starts/ends in neighbouring months; its middle is the month shown.
			const mid = new Date((start.getTime() + parseLocal(rangeEnd).getTime()) / 2);
			return { big: month(mid), small: String(mid.getFullYear()), caption: '' };
		}
		if (view === 'timeGridDay') {
			return {
				big: new Intl.DateTimeFormat(undefined, { weekday: 'long' }).format(start),
				small: new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'long' }).format(start),
				caption: String(start.getFullYear())
			};
		}
		const sameMonth = start.getMonth() === last.getMonth();
		const range = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' });
		return {
			big: sameMonth ? month(start) : `${month(start, 'short')} – ${month(last, 'short')}`,
			small: String(last.getFullYear()),
			caption: `${range.format(start)} – ${range.format(last)}`
		};
	});

	const showsToday = $derived(today >= rangeStart.slice(0, 10) && today < rangeEnd.slice(0, 10));
</script>

<div class="bar">
	<div class="title">
		<h2>
			<span class="big">{heading.big}</span>
			<span class="small">{heading.small}</span>
		</h2>
		{#if heading.caption}<p class="caption">{heading.caption}</p>{/if}
	</div>

	<div class="controls">
		<button type="button" class="new" onclick={onnew} title="New event (N)">
			<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" /></svg>
			New
		</button>
		{#if view !== 'today'}
		<button
			type="button"
			class="today"
			class:dim={showsToday}
			onclick={ontoday}
			title="Jump to today (T)"
			aria-label="Jump to today"
		>
			<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="1.6" class="fill" /></svg>
		</button>
		<div class="nav">
			<button type="button" onclick={onprev} aria-label="Previous" title="Previous (←)">
				<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10 3 5 8l5 5" /></svg>
			</button>
			<button type="button" onclick={onnext} aria-label="Next" title="Next (→)">
				<svg viewBox="0 0 16 16" aria-hidden="true"><path d="m6 3 5 5-5 5" /></svg>
			</button>
		</div>
		{/if}
		<div class="segmented" role="tablist" aria-label="View">
			{#each views as v (v.id)}
				<button
					type="button"
					role="tab"
					aria-selected={view === v.id}
					class:active={view === v.id}
					title="{v.label} ({v.key})"
					onclick={() => onview(v.id)}>{v.label}</button
				>
			{/each}
		</div>
	</div>
</div>

<style>
	.bar {
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 1rem;
		flex-wrap: wrap;
		padding: 0.25rem 0.25rem 1rem;
	}
	h2 {
		margin: 0;
		font-weight: 400;
		line-height: 1;
		display: flex;
		align-items: baseline;
		gap: 0.6rem;
	}
	.big {
		font-family: var(--display);
		font-size: clamp(2rem, 3.4vw, 2.9rem);
		letter-spacing: -0.01em;
	}
	.small {
		font-family: var(--display);
		font-style: italic;
		font-size: clamp(1.3rem, 2vw, 1.7rem);
		color: var(--muted);
	}
	.caption {
		margin: 0.35rem 0 0;
		color: var(--muted);
		font-size: 0.8rem;
		letter-spacing: 0.02em;
	}
	.controls {
		display: flex;
		align-items: center;
		gap: 0.5rem;
	}
	button {
		border: 1px solid var(--border);
		background: var(--surface);
		border-radius: 999px;
		cursor: pointer;
		transition:
			background 0.15s,
			color 0.15s,
			border-color 0.15s;
	}
	button:hover {
		background: var(--hover);
	}
	.today {
		width: 2.1rem;
		height: 2.1rem;
		display: grid;
		place-items: center;
		padding: 0;
	}
	.today .fill {
		fill: currentColor;
		stroke: none;
	}
	.new {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		padding: 0.4rem 1rem 0.4rem 0.8rem;
		font-weight: 600;
		background: var(--accent);
		color: var(--accent-ink);
		border-color: transparent;
		box-shadow: 0 6px 16px -8px var(--accent);
		margin-right: 0.25rem;
	}
	.new:hover {
		background: var(--accent);
		filter: brightness(1.08);
	}
	.new svg {
		stroke-width: 2.2;
	}
	.today.dim {
		color: var(--muted);
	}
	.nav {
		display: flex;
		gap: 0.25rem;
	}
	.nav button {
		width: 2.1rem;
		height: 2.1rem;
		display: grid;
		place-items: center;
		padding: 0;
	}
	svg {
		width: 0.95rem;
		height: 0.95rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.7;
		stroke-linecap: round;
		stroke-linejoin: round;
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
		background: transparent;
		padding: 0.32rem 0.85rem;
		color: var(--muted);
		font-weight: 500;
	}
	.segmented button:hover {
		color: var(--text);
	}
	.segmented button.active {
		background: var(--surface);
		color: var(--text);
		box-shadow:
			0 1px 2px rgb(0 0 0 / 0.08),
			0 0 0 1px var(--border);
	}
	@media (max-width: 760px) {
		.bar {
			gap: 0.6rem;
			padding-bottom: 0.6rem;
		}
		.controls {
			flex-wrap: wrap;
			width: 100%;
		}
		.big {
			font-size: 2rem;
		}
		.small {
			font-size: 1.2rem;
		}
		/* The view switcher takes a row of its own, its tabs sharing the width. */
		.segmented {
			order: 1;
			flex: 1 0 100%;
			min-width: 0;
		}
		.segmented button {
			flex: 1 1 0;
			min-width: 0;
			padding: 0.4rem 0.25rem;
			font-size: 0.85rem;
		}
	}
</style>
