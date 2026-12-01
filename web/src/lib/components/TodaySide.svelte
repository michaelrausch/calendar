<script lang="ts">
	import { addDays, formatTime, isDateOnly } from '#lib/dates.ts';
	import { initials } from '#lib/names.ts';
	import { title } from '#lib/today.ts';
	import { isOpen } from '#lib/todos.ts';
	import type { Occurrence, Shortcut, Todo, Weather } from '#lib/types.ts';
	import { dailyAt, degrees, describeWeather } from '#lib/weather.ts';
	import WeatherIcon from './WeatherIcon.svelte';

	interface Props {
		today: string;
		/** Quick links; keys 1–9 open them (handled by the page). */
		shortcuts: Shortcut[];
		todos: Todo[];
		tomorrowEvents: Occurrence[];
		weather: Weather | null;
		completing: { has(id: string): boolean };
		colorOf: (id: string) => string;
		onopen: (o: Occurrence) => void;
		onopentask: (t: Todo) => void;
		oncomplete: (t: Todo) => void;
	}
	let { today, shortcuts, todos, tomorrowEvents, weather, completing, colorOf, onopen, onopentask, oncomplete }: Props =
		$props();

	// ---- shortcuts ----

	/** A stable colour from the name when the config gives none. */
	function tileColor(s: Shortcut): string {
		if (s.color) return s.color;
		let h = 0;
		for (const c of s.name) h = (h * 31 + c.charCodeAt(0)) % 360;
		return `hsl(${h} 62% 50%)`;
	}
	const host = (url: string) => {
		try {
			return new URL(url).hostname.replace(/^www\./, '');
		} catch {
			return url;
		}
	};

	// ---- tasks ----

	const dueTasks = $derived(
		todos
			.filter((t) => t.due && t.due.slice(0, 10) <= today && isOpen(t))
			.sort((a, b) => (a.due ?? '').localeCompare(b.due ?? ''))
	);
	const overdue = (t: Todo) => !!t.due && t.due.slice(0, 10) < today;

	// ---- tomorrow ----

	const tomorrowWx = $derived(dailyAt(weather, addDays(today, 1)));
</script>

<aside class="side">
	{#if shortcuts.length}
		<section class="card">
			<h3>Shortcuts</h3>
			<ul class="shortcuts">
				{#each shortcuts as s, i (s.url + i)}
					<li>
						<a
							href={s.url}
							target="_blank"
							rel="noopener noreferrer"
							style:--tile={tileColor(s)}
							title="{s.name} · {host(s.url)}{i < 9 ? ` (${i + 1})` : ''}"
						>
							<span class="tile" aria-hidden="true">{initials(s.name)}</span>
							<span class="label">{s.name}</span>
							{#if i < 9}<kbd>{i + 1}</kbd>{/if}
						</a>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
	{#if dueTasks.length}
		<section class="card">
			<h3>Due today</h3>
			<ul class="tasks">
				{#each dueTasks.slice(0, 6) as t (t.id)}
					{@const done = completing.has(t.id)}
					<li style:--cal={colorOf(t.calendar)}>
						<button
							type="button"
							class="check"
							class:done
							aria-label="Mark “{t.title}” done"
							onclick={() => oncomplete(t)}
						>
							<svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4 8.5 2.5 2.5L12 5.5" /></svg>
						</button>
						<button type="button" class="task" class:done onclick={() => onopentask(t)}>
							<span>{t.title || 'Untitled'}</span>
							{#if overdue(t)}<span class="late">Overdue</span>{:else if t.due && !isDateOnly(t.due)}<span class="due"
									>{formatTime(t.due)}</span
								>{/if}
						</button>
					</li>
				{/each}
			</ul>
			{#if dueTasks.length > 6}<p class="more">+{dueTasks.length - 6} more</p>{/if}
		</section>
	{/if}

	<section class="card tomorrow">
		<div class="tm-head">
			<h3>Tomorrow</h3>
			{#if tomorrowWx}
				<span class="tm-wx">
					<WeatherIcon code={tomorrowWx.code} size="1.6rem" animate={false} />
					{degrees(tomorrowWx.hi)}<span class="lo">/{degrees(tomorrowWx.lo)}</span>
				</span>
			{/if}
		</div>
		{#if tomorrowWx}<p class="tm-cond">{describeWeather(tomorrowWx.code).label}{tomorrowWx.rain ? ` · ${tomorrowWx.rain}% rain` : ''}</p>{/if}
		{#if tomorrowEvents.length}
			<ul class="tm-list">
				{#each tomorrowEvents.slice(0, 5) as o (o.id)}
					<li>
						<button type="button" style:--cal={colorOf(o.calendar)} onclick={() => onopen(o)}>
							<span class="pip"></span>
							<span class="tm-title">{title(o)}</span>
							<span class="tm-time">{o.all_day ? 'All day' : formatTime(o.start)}</span>
						</button>
					</li>
				{/each}
			</ul>
			{#if tomorrowEvents.length > 5}<p class="more">+{tomorrowEvents.length - 5} more</p>{/if}
		{:else}
			<p class="more">Nothing planned yet.</p>
		{/if}
	</section>
</aside>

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
	.side {
		display: flex;
		flex-direction: column;
		gap: 1rem;
	}
	.card {
		padding: 1rem 1rem 0.9rem;
		border-radius: 18px;
		background: var(--surface-2);
		border: 1px solid var(--border);
		animation: rise 0.6s 0.1s cubic-bezier(0.2, 0.8, 0.2, 1) both;
	}
	.shortcuts {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(5.2rem, 1fr));
		gap: 0.4rem;
	}
	.shortcuts a {
		position: relative;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.4rem;
		padding: 0.7rem 0.3rem 0.55rem;
		border-radius: 14px;
		text-decoration: none;
		color: var(--text);
		transition:
			background 0.15s,
			transform 0.15s;
	}
	.shortcuts a:hover {
		background: color-mix(in srgb, var(--tile) 10%, transparent);
		transform: translateY(-1px);
	}
	.shortcuts a:hover .tile {
		box-shadow: 0 10px 20px -10px var(--tile);
	}
	.tile {
		width: 2.6rem;
		height: 2.6rem;
		border-radius: 12px;
		display: grid;
		place-items: center;
		font-weight: 700;
		font-size: 0.95rem;
		letter-spacing: 0.02em;
		color: white;
		background: linear-gradient(145deg, color-mix(in srgb, var(--tile) 80%, white), var(--tile) 55%, color-mix(in srgb, var(--tile) 80%, black));
		box-shadow:
			inset 0 1px 0 rgb(255 255 255 / 0.3),
			0 6px 14px -10px var(--tile);
		transition: box-shadow 0.15s;
	}
	.label {
		font-size: 0.75rem;
		font-weight: 500;
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.shortcuts kbd {
		position: absolute;
		top: 0.35rem;
		right: 0.45rem;
		font: 600 0.6rem/1 var(--font);
		color: var(--faint);
		opacity: 0;
		transition: opacity 0.15s;
	}
	.shortcuts:hover kbd {
		opacity: 1;
	}
	.tasks {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
	}
	.tasks li {
		display: flex;
		align-items: center;
		gap: 0.55rem;
	}
	.check {
		flex: none;
		width: 1.15rem;
		height: 1.15rem;
		padding: 0;
		border-radius: 50%;
		border: 1.5px solid color-mix(in srgb, var(--cal) 70%, var(--muted));
		background: transparent;
		display: grid;
		place-items: center;
		cursor: pointer;
	}
	.check svg {
		width: 0.75rem;
		height: 0.75rem;
		fill: none;
		stroke: white;
		stroke-width: 2.2;
		stroke-linecap: round;
		stroke-linejoin: round;
		opacity: 0;
	}
	.check:hover svg {
		opacity: 0.5;
		stroke: var(--cal);
	}
	.check.done {
		background: var(--cal);
		border-color: var(--cal);
	}
	.check.done svg {
		opacity: 1;
		stroke: white;
	}
	.task {
		flex: 1;
		min-width: 0;
		display: flex;
		justify-content: space-between;
		gap: 0.5rem;
		padding: 0.35rem 0.4rem;
		border: none;
		border-radius: 8px;
		background: none;
		text-align: left;
		cursor: pointer;
	}
	.task:hover {
		background: var(--hover);
	}
	.task span:first-child {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.task.done span:first-child {
		text-decoration: line-through;
		color: var(--muted);
	}
	.late,
	.due {
		flex: none;
		font-size: 0.72rem;
		font-weight: 600;
		color: var(--muted);
	}
	.late {
		color: var(--danger);
	}
	.tm-head {
		display: flex;
		justify-content: space-between;
		align-items: center;
	}
	.tm-head h3 {
		margin: 0;
	}
	.tm-wx {
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		font-weight: 650;
	}
	.tm-wx .lo {
		color: var(--muted);
		font-weight: 500;
	}
	.tm-cond {
		margin: 0.15rem 0 0.6rem;
		font-size: 0.8rem;
		color: var(--muted);
	}
	.tm-list {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.tm-list button {
		width: 100%;
		display: flex;
		align-items: center;
		gap: 0.55rem;
		padding: 0.35rem 0.4rem;
		border: none;
		border-radius: 8px;
		background: none;
		text-align: left;
		cursor: pointer;
	}
	.tm-list button:hover {
		background: var(--hover);
	}
	.pip {
		flex: none;
		width: 0.5rem;
		height: 0.5rem;
		border-radius: 50%;
		background: var(--cal);
	}
	.tm-title {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.tm-time {
		font-size: 0.75rem;
		color: var(--muted);
		font-variant-numeric: tabular-nums;
	}
	.more {
		margin: 0.4rem 0 0;
		font-size: 0.8rem;
		color: var(--muted);
	}

	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(8px);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		* {
			animation: none !important;
		}
	}
</style>
