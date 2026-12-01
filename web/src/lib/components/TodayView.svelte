<script lang="ts">
	import type { Occurrence, Shortcut, Todo, Weather } from '#lib/types.ts';
	import { addDays, formatTime, parseLocal, isDateOnly } from '#lib/dates.ts';
	import { degrees, describeWeather, hourLabel } from '#lib/weather.ts';
	import WeatherIcon from './WeatherIcon.svelte';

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
	}
	let {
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

	// ---- schedule ----

	const on = (o: Occurrence, day: string) =>
		o.start.slice(0, 10) <= day && (o.all_day ? o.end > day : o.end > `${day}T00:00:00`);
	const byStart = (a: Occurrence, b: Occurrence) => a.start.localeCompare(b.start);
	const title = (o: { title: string }) => o.title || 'Untitled';

	const tomorrow = $derived(addDays(today, 1));
	const allDay = $derived(events.filter((e) => e.all_day && on(e, today)));
	const timed = $derived(events.filter((e) => !e.all_day && on(e, today)).sort(byStart));
	const tomorrowEvents = $derived(events.filter((e) => on(e, tomorrow)).sort(byStart));
	const current = $derived(timed.find((e) => e.start <= nowLocal && e.end > nowLocal));
	const next = $derived(timed.find((e) => e.start > nowLocal));
	const remaining = $derived(timed.filter((e) => e.end > nowLocal).length);
	/** Where the "now" line goes in the timeline: before the first event not yet over. */
	const nowIndex = $derived.by(() => {
		const i = timed.findIndex((e) => e.end > nowLocal);
		return i === -1 ? timed.length : i;
	});

	const minutesBetween = (a: string, b: string) =>
		Math.round((parseLocal(b).getTime() - parseLocal(a).getTime()) / 60_000);

	function span(mins: number): string {
		if (mins < 60) return `${mins} min`;
		const h = Math.floor(mins / 60);
		const m = mins % 60;
		return m ? `${h} h ${m} min` : `${h} h`;
	}

	function relative(o: Occurrence): string {
		if (o.start <= nowLocal) return o.end > nowLocal ? 'Now' : '';
		const mins = minutesBetween(nowLocal, o.start);
		if (mins < 1) return 'Starting';
		if (mins < 60) return `in ${mins} min`;
		const h = Math.floor(mins / 60);
		return h < 6 ? `in ${h} h${mins % 60 ? ` ${mins % 60} m` : ''}` : '';
	}

	/** How far through a running event we are, 0–1. */
	const progress = (o: Occurrence) =>
		Math.min(1, Math.max(0, minutesBetween(o.start, nowLocal) / Math.max(1, minutesBetween(o.start, o.end))));

	const lede = $derived.by((): { text: string; em?: boolean }[] => {
		if (current)
			return [{ text: 'You’re in ' }, { text: title(current), em: true }, { text: ` until ${formatTime(current.end)}.` }];
		if (next) {
			const rel = relative(next);
			return [
				{ text: 'Next up: ' },
				{ text: title(next), em: true },
				{ text: rel ? `, ${rel}.` : ` at ${formatTime(next.start)}.` }
			];
		}
		if (timed.length) return [{ text: 'That’s everything for today.' }];
		if (allDay.length) return [{ text: 'No meetings today, just ' }, { text: title(allDay[0]), em: true }, { text: '.' }];
		return [{ text: 'A clear day. Nothing on the calendar.' }];
	});

	const tally = $derived.by(() => {
		const n = timed.length + allDay.length;
		if (!n) return '';
		const parts = [`${n} ${n === 1 ? 'event' : 'events'} today`];
		if (remaining && remaining < timed.length) parts.push(`${remaining} still to come`);
		return parts.join(' · ');
	});

	// ---- shortcuts ----

	/** A stable colour from the name when the config gives none. */
	function tileColor(s: Shortcut): string {
		if (s.color) return s.color;
		let h = 0;
		for (const c of s.name) h = (h * 31 + c.charCodeAt(0)) % 360;
		return `hsl(${h} 62% 50%)`;
	}
	const monogram = (name: string) =>
		name
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((w) => w[0].toUpperCase())
			.join('');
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
			.filter((t) => t.due && t.due.slice(0, 10) <= today && t.status !== 'COMPLETED' && t.status !== 'CANCELLED')
			.sort((a, b) => (a.due ?? '').localeCompare(b.due ?? ''))
	);
	const overdue = (t: Todo) => !!t.due && t.due.slice(0, 10) < today;

	// ---- weather ----

	const dayIndex = (day: string) => weather?.daily.time.indexOf(day) ?? -1;
	const daily = (day: string) => {
		const i = dayIndex(day);
		if (!weather || i < 0) return null;
		const d = weather.daily;
		return {
			code: d.weather_code[i],
			hi: d.temperature_2m_max[i],
			lo: d.temperature_2m_min[i],
			rain: d.precipitation_probability_max[i],
			uv: d.uv_index_max[i],
			sunrise: d.sunrise[i],
			sunset: d.sunset[i]
		};
	};
	const todayWx = $derived(daily(today));
	const tomorrowWx = $derived(daily(tomorrow));
	const cur = $derived(weather?.current ?? null);
	const condition = $derived(cur ? describeWeather(cur.weather_code).label : '');
	/** The weather column shows the reading, or a placeholder while it loads. */
	const wxColumn = $derived(!!cur || (hasLocation && !weatherFailed));

	const hours = $derived.by(() => {
		if (!weather) return [];
		const h = weather.hourly;
		const hour = nowLocal.slice(0, 13);
		const i = h.time.findIndex((t) => t.slice(0, 13) >= hour);
		if (i < 0) return [];
		return h.time.slice(i, i + 12).map((t, k) => ({
			time: t,
			label: k === 0 ? 'Now' : hourLabel(t),
			temp: h.temperature_2m[i + k],
			code: h.weather_code[i + k],
			day: h.is_day[i + k] === 1,
			rain: h.precipitation_probability[i + k]
		}));
	});

	/** The sun's path from sunrise to sunset, and where it is now. */
	const daylight = $derived.by(() => {
		if (!todayWx) return null;
		const rise = parseLocal(todayWx.sunrise).getTime();
		const set = parseLocal(todayWx.sunset).getTime();
		const n = parseLocal(nowLocal).getTime();
		const t = (n - rise) / (set - rise);
		const k = Math.min(1, Math.max(0, t));
		// Quadratic Bézier from (12,62) over (110,-22) to (208,62).
		const x = (1 - k) ** 2 * 12 + 2 * (1 - k) * k * 110 + k ** 2 * 208;
		const y = (1 - k) ** 2 * 62 + 2 * (1 - k) * k * -22 + k ** 2 * 62;
		const until = (ms: number) => span(Math.max(1, Math.round(ms / 60_000)));
		return {
			k,
			x,
			y,
			up: t >= 0 && t <= 1,
			sunrise: formatTime(todayWx.sunrise),
			sunset: formatTime(todayWx.sunset),
			note: t < 0 ? `Sunrise in ${until(rise - n)}` : t > 1 ? 'The sun has set' : `Sunset in ${until(set - n)}`
		};
	});
</script>

<div class="today">
	<section class="hero" class:no-wx={!wxColumn} class:no-sun={!daylight}>
		{#if wxColumn}
		<div class="weather">
			{#if cur}
				<WeatherIcon code={cur.weather_code} day={cur.is_day === 1} size="5.5rem" />
				<div class="reading">
					<span class="temp">{degrees(cur.temperature_2m)}</span>
					<span class="cond">{condition}</span>
					{#if todayWx}
						<span class="hl">H {degrees(todayWx.hi)} · L {degrees(todayWx.lo)} · Feels {degrees(cur.apparent_temperature)}</span>
					{/if}
				</div>
			{:else}
				<div class="wx-skeleton" aria-label="Loading the weather"><span></span><span></span></div>
			{/if}
		</div>
		{/if}

		<div class="summary">
			<p class="lede">
				{#each lede as part, i (i)}{#if part.em}<em>{part.text}</em>{:else}{part.text}{/if}{/each}
			</p>
			{#if tally}<p class="tally">{tally}</p>{/if}
			{#if !hasLocation}
				<p class="wx-missing">Add a <code>[location]</code> to the config for weather and sunrise times.</p>
			{:else if weatherFailed}
				<p class="wx-missing">Weather is unavailable right now; it will try again shortly.</p>
			{/if}
			{#if cur || todayWx}
				<ul class="stats">
					{#if todayWx?.rain != null}<li><span class="k">Rain</span>{todayWx.rain}%</li>{/if}
					{#if cur}<li><span class="k">Wind</span>{Math.round(cur.wind_speed_10m)} km/h</li>{/if}
					{#if cur}<li><span class="k">Humidity</span>{cur.relative_humidity_2m}%</li>{/if}
					{#if todayWx?.uv != null}<li><span class="k">UV</span>{Math.round(todayWx.uv)}</li>{/if}
				</ul>
			{/if}
		</div>

		{#if daylight}
			<figure class="daylight" aria-label="Sunrise {daylight.sunrise}, sunset {daylight.sunset}. {daylight.note}">
				<svg viewBox="0 0 220 74" aria-hidden="true">
					<line x1="0" y1="62" x2="220" y2="62" class="horizon" />
					<path d="M12 62Q110 -22 208 62" class="path" />
					<path d="M12 62Q110 -22 208 62" class="path lit" pathLength="1" stroke-dasharray="{daylight.k} 1" />
					<circle cx={daylight.x} cy={daylight.y} r="6.5" class="sunpos" class:down={!daylight.up} />
				</svg>
				<figcaption>
					<span>↑ {daylight.sunrise}</span>
					<strong>{daylight.note}</strong>
					<span>{daylight.sunset} ↓</span>
				</figcaption>
			</figure>
		{/if}

		{#if hours.length}
			<ol class="hours" aria-label="Next 12 hours">
				{#each hours as h, n (h.time)}
					<li class:first={h.label === 'Now'} style:--n={n}>
						<span class="h">{h.label}</span>
						<WeatherIcon code={h.code} day={h.day} size="1.9rem" animate={false} />
						<span class="t">{degrees(h.temp)}</span>
						<span class="p" class:wet={(h.rain ?? 0) >= 30}>{(h.rain ?? 0) >= 10 ? `${h.rain}%` : ' '}</span>
					</li>
				{/each}
			</ol>
		{/if}
	</section>

	<div class="cols">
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
						{#if i === nowIndex}
							<li class="nowline" aria-label="Now"><span>{formatTime(nowLocal)}</span></li>
						{/if}
						{@const past = o.end <= nowLocal}
						{@const live = o.start <= nowLocal && !past}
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
								{#if relative(o)}<span class="rel" class:live>{relative(o)}</span>{/if}
								{#if live}<span class="bar" style:--p={progress(o)}></span>{/if}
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
									<span class="tile" aria-hidden="true">{monogram(s.name)}</span>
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

	/* ---- hero: wears the live sky ---- */
	.hero {
		position: relative;
		display: grid;
		grid-template-columns: auto 1fr auto;
		grid-template-areas:
			'weather summary daylight'
			'hours hours hours';
		gap: 1.25rem 2rem;
		align-items: center;
		padding: 1.6rem 1.75rem 1.25rem;
		border-radius: 24px;
		overflow: hidden;
		background:
			radial-gradient(26rem 16rem at 100% 0%, var(--glow, transparent), transparent 70%),
			radial-gradient(28rem 16rem at 0% 0%, color-mix(in oklab, var(--sky-mid) 70%, transparent), transparent 70%),
			linear-gradient(160deg, var(--sky-top), color-mix(in oklab, var(--sky-mid) 80%, var(--sky-top)) 65%, var(--sky-low));
		border: 1px solid color-mix(in oklab, var(--text) 8%, transparent);
		box-shadow:
			inset 0 1px 0 rgb(255 255 255 / 0.25),
			0 8px 22px -16px color-mix(in oklab, var(--sky-top) 45%, rgb(0 0 0 / 0.45));
		animation: rise 0.6s cubic-bezier(0.2, 0.8, 0.2, 1) both;
	}
	.weather {
		grid-area: weather;
		display: flex;
		align-items: center;
		gap: 1rem;
	}
	.reading {
		display: flex;
		flex-direction: column;
	}
	.temp {
		font-family: var(--display);
		font-size: clamp(3.6rem, 7vw, 5rem);
		line-height: 0.9;
		letter-spacing: -0.03em;
	}
	.cond {
		font-weight: 600;
		margin-top: 0.3rem;
	}
	.hl {
		font-size: 0.82rem;
		color: color-mix(in oklab, var(--text) 70%, transparent);
	}
	.wx-missing {
		margin: 0.6rem 0 0;
		font-size: 0.78rem;
		color: color-mix(in oklab, var(--text) 50%, transparent);
	}
	.wx-missing code {
		font-size: 0.95em;
		padding: 0.05rem 0.3rem;
		border-radius: 5px;
		background: color-mix(in oklab, var(--text) 8%, transparent);
	}
	/* Without weather or sun data the hero is just the summary. */
	.hero.no-wx {
		grid-template-columns: 1fr auto;
		grid-template-areas: 'summary daylight' 'hours hours';
	}
	.hero.no-wx.no-sun {
		grid-template-columns: 1fr;
		grid-template-areas: 'summary';
		padding-block: 1.4rem;
	}
	.wx-skeleton {
		display: flex;
		gap: 1rem;
		align-items: center;
	}
	.wx-skeleton span {
		display: block;
		border-radius: 999px;
		background: color-mix(in oklab, var(--text) 10%, transparent);
		animation: shimmer 1.4s ease-in-out infinite;
	}
	.wx-skeleton span:first-child {
		width: 4.5rem;
		height: 4.5rem;
	}
	.wx-skeleton span:last-child {
		width: 6rem;
		height: 2.5rem;
		border-radius: 12px;
	}
	.summary {
		grid-area: summary;
		min-width: 0;
	}
	.lede {
		margin: 0;
		font-family: var(--display);
		font-size: clamp(1.45rem, 2.4vw, 1.95rem);
		line-height: 1.15;
		text-wrap: balance;
	}
	.lede em {
		font-style: italic;
		color: color-mix(in oklab, var(--accent) 70%, var(--text));
	}
	.tally {
		margin: 0.45rem 0 0;
		font-size: 0.85rem;
		color: color-mix(in oklab, var(--text) 65%, transparent);
	}
	.stats {
		display: flex;
		flex-wrap: wrap;
		gap: 0.4rem;
		list-style: none;
		margin: 0.85rem 0 0;
		padding: 0;
	}
	.stats li {
		font-size: 0.78rem;
		font-weight: 600;
		padding: 0.22rem 0.65rem;
		border-radius: 999px;
		background: color-mix(in oklab, var(--surface) 45%, transparent);
		border: 1px solid color-mix(in oklab, var(--text) 8%, transparent);
		backdrop-filter: blur(6px);
	}
	.stats .k {
		font-weight: 500;
		color: color-mix(in oklab, var(--text) 60%, transparent);
		margin-right: 0.3rem;
	}

	.daylight {
		grid-area: daylight;
		margin: 0;
		width: 13rem;
	}
	.daylight svg {
		width: 100%;
		overflow: visible;
	}
	.horizon {
		stroke: color-mix(in oklab, var(--text) 18%, transparent);
		stroke-width: 1;
	}
	.path {
		fill: none;
		stroke: color-mix(in oklab, var(--text) 22%, transparent);
		stroke-width: 1.5;
		stroke-dasharray: 3 4;
	}
	.path.lit {
		stroke: #ffb72b;
		stroke-width: 2.5;
		stroke-linecap: round;
	}
	.sunpos {
		fill: #ffb72b;
		stroke: color-mix(in oklab, var(--surface) 80%, transparent);
		stroke-width: 2;
		filter: drop-shadow(0 0 6px rgb(255 183 43 / 0.7));
	}
	.sunpos.down {
		fill: #f4e4a8;
		filter: none;
		opacity: 0.8;
	}
	figcaption {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: 0.5rem;
		font-size: 0.7rem;
		color: color-mix(in oklab, var(--text) 65%, transparent);
		margin-top: 0.15rem;
	}
	figcaption strong {
		font-weight: 600;
		color: var(--text);
		text-align: center;
	}

	.hours {
		grid-area: hours;
		display: flex;
		gap: 0.35rem;
		list-style: none;
		margin: 0;
		padding: 0.15rem 0 0.1rem;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.hours li {
		flex: 1 0 3.6rem;
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.15rem;
		padding: 0.55rem 0.3rem 0.45rem;
		border-radius: 16px;
		background: color-mix(in oklab, var(--surface) 35%, transparent);
		border: 1px solid color-mix(in oklab, var(--text) 6%, transparent);
		animation: rise 0.6s cubic-bezier(0.2, 0.8, 0.2, 1) both;
	}
	.hours li {
		animation-delay: calc(0.04s * var(--n, 0));
	}
	.hours li.first {
		background: color-mix(in oklab, var(--surface) 70%, transparent);
		border-color: color-mix(in oklab, var(--accent) 35%, transparent);
	}
	.hours .h {
		font-size: 0.7rem;
		font-weight: 600;
		color: color-mix(in oklab, var(--text) 70%, transparent);
	}
	.hours .t {
		font-weight: 650;
		font-size: 0.92rem;
	}
	.hours .p {
		font-size: 0.66rem;
		min-height: 0.9rem;
		color: color-mix(in oklab, var(--text) 50%, transparent);
	}
	.hours .p.wet {
		color: #3d8bfd;
		font-weight: 600;
	}

	/* ---- below the hero ---- */
	.cols {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(15rem, 20rem);
		gap: 1.25rem;
		align-items: start;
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
		border: 1px solid color-mix(in srgb, var(--cal) 22%, var(--border));
		border-radius: 14px;
		background: linear-gradient(
			100deg,
			color-mix(in srgb, var(--cal) calc(var(--chip-fill) + 4%), var(--surface)),
			color-mix(in srgb, var(--cal) 4%, var(--surface)) 70%
		);
		overflow: hidden;
		transition:
			transform 0.15s,
			box-shadow 0.15s;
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
		transform: translateY(-1px);
		box-shadow: 0 10px 24px -16px color-mix(in srgb, var(--cal) 80%, black);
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
	@keyframes shimmer {
		50% {
			opacity: 0.45;
		}
	}
	@keyframes pulse {
		50% {
			box-shadow: 0 0 0 4px color-mix(in srgb, var(--now) 25%, transparent);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.today * {
			animation: none !important;
		}
	}

	@media (max-width: 1100px) {
		.hero {
			grid-template-columns: auto 1fr;
			grid-template-areas:
				'weather summary'
				'daylight daylight'
				'hours hours';
		}
		.daylight {
			width: min(100%, 22rem);
			justify-self: center;
		}
	}
	@media (max-width: 760px) {
		.hero {
			grid-template-columns: 1fr;
			grid-template-areas: 'weather' 'summary' 'daylight' 'hours';
			padding: 1.25rem 1.1rem 1rem;
			gap: 1rem;
		}
		.cols {
			grid-template-columns: 1fr;
		}
		.item {
			grid-template-columns: 3.8rem 1fr;
		}
		.nowline {
			margin-left: 4.55rem;
		}
	}
</style>
