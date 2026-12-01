<script lang="ts">
	import type { Occurrence } from '#lib/types.ts';
	import { addDays, formatTime, parseLocal } from '#lib/dates.ts';

	interface Props {
		today: string;
		timezone: string;
		/** Occurrences overlapping today. */
		events: Occurrence[];
		/** Current time, so the list updates as the day goes on. */
		now: number;
		colorOf: (id: string) => string;
		onopen: (o: Occurrence) => void;
	}
	let { today, timezone, events, now, colorOf, onopen }: Props = $props();

	const date = $derived(parseLocal(today));
	const weekday = $derived(new Intl.DateTimeFormat(undefined, { weekday: 'long' }).format(date));
	const monthName = $derived(new Intl.DateTimeFormat(undefined, { month: 'long' }).format(date));

	/** Wall-clock "now" in the configured zone, comparable with API strings. */
	const nowLocal = $derived.by(() => {
		const parts = new Intl.DateTimeFormat('en-CA', {
			timeZone: timezone,
			year: 'numeric',
			month: '2-digit',
			day: '2-digit',
			hour: '2-digit',
			minute: '2-digit',
			second: '2-digit',
			hourCycle: 'h23'
		}).formatToParts(new Date(now));
		const get = (t: string) => parts.find((p) => p.type === t)?.value ?? '00';
		return `${get('year')}-${get('month')}-${get('day')}T${get('hour')}:${get('minute')}:${get('second')}`;
	});

	/** Does an occurrence overlap the given day? (All-day ends are exclusive dates.) */
	const on = (o: Occurrence, day: string) =>
		o.start.slice(0, 10) <= day && (o.all_day ? o.end > day : o.end > `${day}T00:00:00`);
	const byStart = (a: Occurrence, b: Occurrence) => a.start.localeCompare(b.start);

	const tomorrow = $derived(addDays(today, 1));
	const allDay = $derived(events.filter((e) => e.all_day && on(e, today)));
	const upcoming = $derived(events.filter((e) => !e.all_day && on(e, today) && e.end > nowLocal).sort(byStart));
	const tomorrowEvents = $derived(events.filter((e) => on(e, tomorrow)).sort(byStart));

	function relative(o: Occurrence): string {
		if (o.start <= nowLocal) return 'Now';
		const mins = Math.round((parseLocal(o.start).getTime() - parseLocal(nowLocal).getTime()) / 60000);
		if (mins < 60) return `in ${mins} min`;
		const h = Math.floor(mins / 60);
		return h < 6 ? `in ${h}h${mins % 60 ? ` ${mins % 60}m` : ''}` : formatTime(o.start);
	}
</script>

<section class="card">
	<div class="date">
		<span class="num">{date.getDate()}</span>
		<div class="words">
			<span class="weekday">{weekday}</span>
			<span class="month">{monthName}</span>
		</div>
	</div>

	{#if allDay.length}
		<ul class="allday">
			{#each allDay as o (o.id)}
				<li>
					<button type="button" onclick={() => onopen(o)} style:--cal={colorOf(o.calendar)}>
						{o.title || '(no title)'}
					</button>
				</li>
			{/each}
		</ul>
	{/if}

	<h3>Up next</h3>
	{#if upcoming.length}
		<ul class="next">
			{#each upcoming.slice(0, 4) as o (o.id)}
				<li>
					<button type="button" onclick={() => onopen(o)} style:--cal={colorOf(o.calendar)}>
						<span class="bar"></span>
						<span class="what">
							<span class="t">{o.title || '(no title)'}</span>
							<span class="when">{formatTime(o.start)} – {formatTime(o.end)}</span>
						</span>
						<span class="rel" class:now={o.start <= nowLocal}>{relative(o)}</span>
					</button>
				</li>
			{/each}
		</ul>
		{#if upcoming.length > 4}<p class="more">+{upcoming.length - 4} more today</p>{/if}
	{:else}
		<p class="clear">That's it for today.</p>
		{#if tomorrowEvents.length}
			<h3>Tomorrow</h3>
			<ul class="next">
				{#each tomorrowEvents.slice(0, 3) as o (o.id)}
					<li>
						<button type="button" onclick={() => onopen(o)} style:--cal={colorOf(o.calendar)}>
							<span class="bar"></span>
							<span class="what">
								<span class="t">{o.title || '(no title)'}</span>
								<span class="when">{o.all_day ? 'All day' : `${formatTime(o.start)} – ${formatTime(o.end)}`}</span>
							</span>
						</button>
					</li>
				{/each}
			</ul>
			{#if tomorrowEvents.length > 3}<p class="more">+{tomorrowEvents.length - 3} more tomorrow</p>{/if}
		{/if}
	{/if}
</section>

<style>
	.card {
		background: linear-gradient(
			160deg,
			color-mix(in srgb, var(--accent) 10%, var(--surface)),
			var(--surface) 60%
		);
		border: 1px solid var(--border);
		border-radius: 14px;
		padding: 1rem;
	}
	.date {
		display: flex;
		align-items: center;
		gap: 0.75rem;
	}
	.num {
		font-family: var(--display);
		font-size: 3.4rem;
		line-height: 0.85;
		color: var(--accent);
	}
	.words {
		display: flex;
		flex-direction: column;
	}
	.weekday {
		font-weight: 600;
		font-size: 1rem;
	}
	.month {
		color: var(--muted);
	}
	h3 {
		margin: 1rem 0 0.4rem;
		font-size: 0.68rem;
		font-weight: 600;
		letter-spacing: 0.08em;
		text-transform: uppercase;
		color: var(--muted);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	button {
		all: unset;
		box-sizing: border-box;
		width: 100%;
		cursor: pointer;
	}
	.allday {
		display: flex;
		flex-wrap: wrap;
		gap: 0.3rem;
		margin-top: 0.75rem;
	}
	.allday li {
		max-width: 100%;
	}
	.allday button {
		display: block;
		padding: 0.15rem 0.6rem;
		border-radius: 999px;
		background: var(--cal);
		color: white;
		font-size: 0.75rem;
		font-weight: 500;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.next {
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
	}
	.next button {
		display: flex;
		align-items: center;
		gap: 0.6rem;
		padding: 0.4rem 0.4rem;
		border-radius: 8px;
	}
	.next button:hover {
		background: var(--hover);
	}
	.bar {
		width: 3px;
		align-self: stretch;
		border-radius: 3px;
		background: var(--cal);
	}
	.what {
		display: flex;
		flex-direction: column;
		min-width: 0;
		flex: 1;
	}
	.t {
		font-weight: 500;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.when {
		font-size: 0.75rem;
		color: var(--muted);
	}
	.rel {
		font-size: 0.72rem;
		color: var(--muted);
		white-space: nowrap;
	}
	.rel.now {
		color: var(--now);
		font-weight: 600;
	}
	.clear,
	.more {
		margin: 0.25rem 0 0;
		color: var(--muted);
		font-size: 0.8rem;
	}
</style>
