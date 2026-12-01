<script lang="ts">
	import { addDays, toDate, parseLocal } from '#lib/dates.ts';

	interface Props {
		/** Today in the configured zone (YYYY-MM-DD). */
		today: string;
		/** The range the main calendar shows: [start, end). */
		rangeStart: string;
		rangeEnd: string;
		/** 0 = Sunday … 6 = Saturday. */
		firstDay: number;
		onpick: (date: string) => void;
	}
	let { today, rangeStart, rangeEnd, firstDay, onpick }: Props = $props();

	// The month shown follows the main calendar, but can be paged independently.
	let offset = $state(0);
	$effect(() => {
		void rangeStart;
		offset = 0;
	});

	const anchor = $derived.by(() => {
		// Use the middle of the visible range so a month view anchors on its own month.
		const s = parseLocal(rangeStart).getTime();
		const e = parseLocal(rangeEnd).getTime();
		const mid = new Date((s + e) / 2);
		return new Date(mid.getFullYear(), mid.getMonth() + offset, 1);
	});

	const title = $derived(new Intl.DateTimeFormat(undefined, { month: 'long' }).format(anchor));

	const weekdays = $derived.by(() => {
		const fmt = new Intl.DateTimeFormat(undefined, { weekday: 'narrow' });
		// 2023-01-01 was a Sunday.
		return Array.from({ length: 7 }, (_, i) => fmt.format(new Date(2023, 0, 1 + ((i + firstDay) % 7))));
	});

	const days = $derived.by(() => {
		const first = toDate(anchor);
		const lead = (anchor.getDay() - firstDay + 7) % 7;
		const start = addDays(first, -lead);
		const from = rangeStart.slice(0, 10);
		const to = rangeEnd.slice(0, 10);
		return Array.from({ length: 42 }, (_, i) => {
			const date = addDays(start, i);
			const inRange = date >= from && date < to;
			return {
				date,
				day: Number(date.slice(8)),
				outside: parseLocal(date).getMonth() !== anchor.getMonth(),
				inRange,
				rangeStart: inRange && (i % 7 === 0 || date === from),
				rangeEnd: inRange && (i % 7 === 6 || addDays(date, 1) === to)
			};
		});
	});
</script>

<div class="mini">
	<div class="head">
		<span class="title">{title} <span class="year">{anchor.getFullYear()}</span></span>
		<div class="navs">
			<button type="button" class="nav" aria-label="Previous month" onclick={() => offset--}>
				<svg viewBox="0 0 16 16"><path d="M10 3 5 8l5 5" /></svg>
			</button>
			<button type="button" class="nav" aria-label="Next month" onclick={() => offset++}>
				<svg viewBox="0 0 16 16"><path d="m6 3 5 5-5 5" /></svg>
			</button>
		</div>
	</div>
	<div class="grid">
		{#each weekdays as w, i (i)}
			<span class="wd">{w}</span>
		{/each}
		{#each days as d (d.date)}
			<span
				class="cell"
				class:in-range={d.inRange}
				class:range-start={d.rangeStart}
				class:range-end={d.rangeEnd}
			>
				<button
					type="button"
					class="day"
					class:outside={d.outside}
					class:today={d.date === today}
					aria-label={d.date}
					onclick={() => onpick(d.date)}>{d.day}</button
				>
			</span>
		{/each}
	</div>
</div>

<style>
	.mini {
		font-size: 0.78rem;
		user-select: none;
		padding: 0 0.15rem;
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		margin-bottom: 0.4rem;
		padding-left: 0.25rem;
	}
	.title {
		font-family: var(--display);
		font-size: 1.25rem;
	}
	.year {
		font-style: italic;
		color: var(--muted);
	}
	.navs {
		display: flex;
	}
	.nav {
		border: none;
		background: none;
		cursor: pointer;
		width: 1.7rem;
		height: 1.7rem;
		display: grid;
		place-items: center;
		border-radius: 999px;
		color: var(--muted);
	}
	.nav:hover {
		background: var(--hover);
		color: var(--text);
	}
	svg {
		width: 0.8rem;
		height: 0.8rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.8;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.grid {
		display: grid;
		grid-template-columns: repeat(7, 1fr);
		row-gap: 2px;
		text-align: center;
	}
	.wd {
		color: var(--faint);
		font-size: 0.68rem;
		font-weight: 600;
		padding: 0.2rem 0;
	}
	.cell.in-range {
		background: var(--selected);
	}
	.cell.range-start {
		border-radius: 999px 0 0 999px;
	}
	.cell.range-end {
		border-radius: 0 999px 999px 0;
	}
	.cell.range-start.range-end {
		border-radius: 999px;
	}
	.day {
		width: 100%;
		aspect-ratio: 1;
		border: none;
		background: none;
		border-radius: 50%;
		cursor: pointer;
		font: inherit;
		font-variant-numeric: tabular-nums;
	}
	.day:hover {
		background: var(--hover);
	}
	.outside {
		color: var(--faint);
	}
	.today,
	.today:hover {
		background: var(--accent);
		color: var(--accent-ink);
		font-weight: 600;
	}
</style>
