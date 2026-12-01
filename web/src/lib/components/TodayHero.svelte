<script lang="ts">
	import { formatTime, parseLocal } from '#lib/dates.ts';
	import { span, type LedePart } from '#lib/today.ts';
	import type { Weather } from '#lib/types.ts';
	import { dailyAt, degrees, describeWeather, hourLabel } from '#lib/weather.ts';
	import WeatherIcon from './WeatherIcon.svelte';

	interface Props {
		today: string;
		/** Wall-clock now in the configured zone (`YYYY-MM-DDTHH:MM:SS`). */
		nowLocal: string;
		/** `null` while loading or when there's no location. */
		weather: Weather | null;
		/** The forecast couldn't be fetched (and there's no earlier one to show). */
		weatherFailed: boolean;
		hasLocation: boolean;
		lede: LedePart[];
		tally: string;
	}
	let { today, nowLocal, weather, weatherFailed, hasLocation, lede, tally }: Props = $props();

	const todayWx = $derived(dailyAt(weather, today));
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

<style>
	/* The hero wears the live sky. */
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
	@media (prefers-reduced-motion: reduce) {
		* {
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
	}
</style>
