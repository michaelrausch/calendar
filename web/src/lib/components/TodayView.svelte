<script lang="ts">
	import { wallClock } from '#lib/dates.ts';
	import { dayOf } from '#lib/today.ts';
	import type { Occurrence, Shortcut, Todo, Weather } from '#lib/types.ts';
	import Briefing from './Briefing.svelte';
	import TodayHero from './TodayHero.svelte';
	import TodaySchedule from './TodaySchedule.svelte';
	import TodaySide from './TodaySide.svelte';

	interface Props {
		today: string;
		timezone: string;
		/** Current time; ticks so the view stays live. */
		now: number;
		/** Occurrences for today and tomorrow. */
		events: Occurrence[];
		todos: Todo[];
		/** `null` while loading or when there's no location. */
		weather: Weather | null;
		/** The forecast couldn't be fetched (and there's no earlier one to show). */
		weatherFailed: boolean;
		hasLocation: boolean;
		/** Quick links; keys 1–9 open them (handled by the page). */
		shortcuts: Shortcut[];
		completing: { has(id: string): boolean };
		colorOf: (id: string) => string;
		onopen: (o: Occurrence) => void;
		onopentask: (t: Todo) => void;
		oncomplete: (t: Todo) => void;
		oncreate: () => void;
		/** Show the AI briefing. */
		ai?: boolean;
	}
	let {
		ai = false,
		today,
		timezone,
		now,
		events,
		todos,
		weather,
		weatherFailed,
		hasLocation,
		shortcuts,
		completing,
		colorOf,
		onopen,
		onopentask,
		oncomplete,
		oncreate
	}: Props = $props();

	/** Wall-clock "now" in the configured zone, comparable with API strings. */
	const nowLocal = $derived(wallClock(timezone, now).local);
	const day = $derived(dayOf(events, today, nowLocal));
</script>

<div class="today">
	<TodayHero {today} {nowLocal} {weather} {weatherFailed} {hasLocation} lede={day.lede} tally={day.tally} />

	{#if ai}
		<Briefing {today} {nowLocal} {events} {todos} />
	{/if}

	<div class="cols">
		<TodaySchedule
			allDay={day.allDay}
			timed={day.timed}
			nowIndex={day.nowIndex}
			{nowLocal}
			{colorOf}
			{onopen}
			{oncreate}
		/>
		<TodaySide
			{today}
			{shortcuts}
			{todos}
			tomorrowEvents={day.tomorrow}
			{weather}
			{completing}
			{colorOf}
			{onopen}
			{onopentask}
			{oncomplete}
		/>
	</div>
</div>

<style>
	.today {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 0 0.25rem 1rem;
		display: flex;
		flex-direction: column;
		gap: 1.25rem;
	}
	/* This column scrolls; its cards keep their height instead of being squashed to fit. */
	.today > :global(*) {
		flex-shrink: 0;
	}
	.cols {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(15rem, 20rem);
		gap: 1.25rem;
		align-items: start;
	}
	@media (max-width: 760px) {
		.cols {
			grid-template-columns: 1fr;
		}
	}
</style>
