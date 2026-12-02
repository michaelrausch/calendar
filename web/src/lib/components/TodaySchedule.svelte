<script lang="ts">
	import { formatTime } from '#lib/dates.ts';
	import { minutesBetween, progress, relative, span, title } from '#lib/today.ts';
	import type { Occurrence } from '#lib/types.ts';

	interface Props {
		allDay: Occurrence[];
		/** Today's timed events, in order. */
		timed: Occurrence[];
		/** Where the "now" line goes in `timed`. */
		nowIndex: number;
		/** Wall-clock now in the configured zone (`YYYY-MM-DDTHH:MM:SS`). */
		nowLocal: string;
		colorOf: (id: string) => string;
		onopen: (o: Occurrence) => void;
		oncreate: () => void;
	}
	let { allDay, timed, nowIndex, nowLocal, colorOf, onopen, oncreate }: Props = $props();
</script>

<section class="schedule">
	<h3>Schedule</h3>
	{#if allDay.length}
		<ul class="allday">
			{#each allDay as o (o.id)}
				<li>
					<button type="button" style:--cal={colorOf(o.calendar)} onclick={() => onopen(o)}>{title(o)}</button>
				</li>
			{/each}
		</ul>
	{/if}

	{#if timed.length}
		<ol class="timeline">
			{#each timed as o, i (o.id)}
				{#if i > 0}
					{@const gap = minutesBetween(timed[i - 1].end, o.start)}
					<li class="gap" class:tight={gap <= 0} aria-label="Time between events">
						<span>{gap < 0 ? 'Overlaps' : gap === 0 ? 'Back to back' : `${span(gap)} free`}</span>
					</li>
				{/if}
				{#if i === nowIndex}
					<li class="nowline" aria-label="Now"><span>{formatTime(nowLocal)}</span></li>
				{/if}
				{@const past = o.end <= nowLocal}
				{@const live = o.start <= nowLocal && !past}
				{@const rel = relative(o, nowLocal)}
				<li class="item" class:past class:live style:--cal={colorOf(o.calendar)} style:--i={i}>
					<div class="when">
						<span class="start">{formatTime(o.start)}</span>
						<span class="dur">{span(minutesBetween(o.start, o.end))}</span>
					</div>
					<button type="button" class="ev" onclick={() => onopen(o)}>
						<span class="ev-title" class:cancelled={o.status === 'CANCELLED'}>{title(o)}</span>
						<span class="ev-meta">
							{formatTime(o.start)} – {formatTime(o.end)}{#if o.location}<span class="dot">·</span>{o.location}{/if}
						</span>
						{#if rel}<span class="rel" class:live>{rel}</span>{/if}
						{#if live}<span class="bar" style:--p={progress(o, nowLocal)}></span>{/if}
					</button>
				</li>
			{/each}
			{#if nowIndex === timed.length}
				<li class="nowline end" aria-label="Now"><span>{formatTime(nowLocal)}</span></li>
			{/if}
		</ol>
	{:else if !allDay.length}
		<div class="empty">
			<svg viewBox="0 0 64 64" aria-hidden="true"
				><rect x="10" y="14" width="44" height="40" rx="8" /><path d="M10 25h44M22 8v10M42 8v10" /><path
					d="m25 39 5 5 10-11"
				/></svg
			>
			<p>Your day is wide open.</p>
			<button type="button" class="add" onclick={oncreate}>Add an event</button>
		</div>
	{/if}
</section>

<style>
	h3 {
		margin: 0 0 0.7rem;
		font-size: 0.68rem;
		font-weight: 650;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--muted);
	}
	button {
		font: inherit;
		color: inherit;
	}
	.schedule {
		padding: 0 0.25rem;
	}
	.allday {
		display: flex;
		flex-wrap: wrap;
		gap: 0.35rem;
		list-style: none;
		margin: 0 0 1rem;
		padding: 0;
	}
	.allday button {
		border: none;
		cursor: pointer;
		padding: 0.3rem 0.8rem;
		border-radius: 999px;
		font-size: 0.8rem;
		font-weight: 600;
		background: color-mix(in srgb, var(--cal) var(--chip-fill), var(--surface));
		color: var(--chip-ink);
		box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--cal) 30%, transparent);
	}

	.timeline {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 0.55rem;
	}
	.item {
		display: grid;
		grid-template-columns: 4.6rem 1fr;
		gap: 0.75rem;
		align-items: stretch;
		animation: rise 0.5s cubic-bezier(0.2, 0.8, 0.2, 1) both;
		animation-delay: calc(0.05s * var(--i));
	}
	.when {
		display: flex;
		flex-direction: column;
		align-items: flex-end;
		padding-top: 0.7rem;
		text-align: right;
	}
	.start {
		font-weight: 600;
		font-size: 0.88rem;
		font-variant-numeric: tabular-nums;
	}
	.dur {
		font-size: 0.72rem;
		color: var(--muted);
	}
	.ev {
		position: relative;
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 0.1rem;
		min-width: 0;
		padding: 0.7rem 1rem 0.75rem 1.1rem;
		text-align: left;
		cursor: pointer;
		/* Mostly neutral: the bar on the left carries the calendar's colour. */
		border: 1px solid var(--border);
		border-radius: 14px;
		background: color-mix(in srgb, var(--cal) 4%, var(--surface));
		overflow: hidden;
		transition: border-color 0.15s;
	}
	.ev::before {
		content: '';
		position: absolute;
		inset: 0.55rem auto 0.55rem 0.45rem;
		width: 3px;
		border-radius: 3px;
		background: var(--cal);
	}
	.ev:hover {
		border-color: color-mix(in srgb, var(--cal) 35%, var(--border));
	}
	.ev-title {
		font-weight: 600;
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		padding-right: 4.5rem;
	}
	.ev-title.cancelled {
		text-decoration: line-through;
		opacity: 0.6;
	}
	.ev-meta {
		font-size: 0.78rem;
		color: var(--muted);
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.dot {
		margin: 0 0.35rem;
	}
	.rel {
		position: absolute;
		top: 0.7rem;
		right: 0.8rem;
		font-size: 0.72rem;
		font-weight: 600;
		padding: 0.1rem 0.5rem;
		border-radius: 999px;
		background: color-mix(in srgb, var(--cal) 14%, var(--surface));
		color: color-mix(in srgb, var(--cal) 70%, var(--text));
	}
	.rel.live {
		background: var(--now);
		color: white;
		animation: pulse 2s ease-in-out infinite;
	}
	.bar {
		position: absolute;
		left: 0;
		right: 0;
		bottom: 0;
		height: 3px;
		background: color-mix(in srgb, var(--cal) 18%, transparent);
	}
	.bar::after {
		content: '';
		position: absolute;
		inset: 0 auto 0 0;
		width: calc(var(--p) * 100%);
		background: var(--cal);
		transition: width 1s;
	}
	.item.past {
		opacity: 0.5;
	}
	.item.past .ev {
		background: var(--surface-2);
	}
	.item.live .ev {
		box-shadow: 0 0 0 2px color-mix(in srgb, var(--cal) 45%, transparent);
	}
	/* The time between two events, on the line that joins them. */
	.gap {
		display: flex;
		align-items: center;
		margin: -0.15rem 0 -0.15rem 5.35rem;
		padding-left: 0.9rem;
		min-height: 1.4rem;
		border-left: 1.5px dashed var(--border);
		font-size: 0.72rem;
		color: var(--muted);
		font-variant-numeric: tabular-nums;
	}
	.gap.tight {
		border-left-style: solid;
		border-left-color: color-mix(in srgb, #f5a524 60%, var(--border));
		color: color-mix(in srgb, #f5a524 65%, var(--text));
		font-weight: 600;
	}
	.nowline {
		position: relative;
		height: 0;
		margin: 0.2rem 0;
		border-top: 2px solid var(--now);
		margin-left: 5.35rem;
	}
	.nowline::before {
		content: '';
		position: absolute;
		left: -5px;
		top: -6px;
		width: 10px;
		height: 10px;
		border-radius: 50%;
		background: var(--now);
	}
	.nowline span {
		position: absolute;
		right: calc(100% + 0.6rem);
		top: -0.6rem;
		font-size: 0.7rem;
		font-weight: 700;
		color: var(--now);
		white-space: nowrap;
	}

	.empty {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.6rem;
		padding: 2.5rem 1rem;
		border: 1.5px dashed var(--border);
		border-radius: 18px;
		color: var(--muted);
	}
	.empty svg {
		width: 3rem;
		height: 3rem;
		fill: none;
		stroke: color-mix(in srgb, var(--accent) 70%, var(--muted));
		stroke-width: 2.5;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.empty p {
		margin: 0;
		font-family: var(--display);
		font-size: 1.4rem;
		color: var(--text);
	}
	.add {
		border: none;
		cursor: pointer;
		padding: 0.45rem 1.1rem;
		border-radius: 999px;
		font-weight: 600;
		background: var(--accent);
		color: var(--accent-ink);
		box-shadow: 0 8px 18px -10px var(--accent);
	}

	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(8px);
		}
	}
	@keyframes pulse {
		50% {
			box-shadow: 0 0 0 4px color-mix(in srgb, var(--now) 25%, transparent);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		* {
			animation: none !important;
		}
	}
	@media (max-width: 760px) {
		.item {
			grid-template-columns: 3.8rem 1fr;
		}
		.nowline {
			margin-left: 4.55rem;
		}
	}
</style>
