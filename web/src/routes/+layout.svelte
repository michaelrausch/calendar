<script lang="ts">
	import '@fontsource-variable/geist';
	import '@fontsource/instrument-serif/400.css';
	import '@fontsource/instrument-serif/400-italic.css';
	import favicon from '#lib/assets/favicon.svg';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();
</script>

<svelte:head>
	<link rel="icon" href={favicon} />
</svelte:head>

{@render children()}

<style>
	:global(:root) {
		/* Day: a clear blue sky, frosted white cards, warm sunlight in the corner. */
		--canvas: #eef3f9;
		--surface: #ffffff;
		--surface-2: #f4f7fb;
		--grid: #ffffff;
		--offhours: rgb(60 90 140 / 0.05);
		--text: #151a22;
		--muted: #687384;
		--faint: #a9b3c1;
		--border: #dde5ef;
		--hover: rgb(30 60 110 / 0.05);
		--selected: rgb(37 99 235 / 0.1);
		--accent: #2563eb;
		--accent-ink: #ffffff;
		--danger: #d1453b;
		--now: #e5484d;
		--shadow: 0 1px 2px rgb(30 50 90 / 0.04), 0 10px 28px -18px rgb(30 70 140 / 0.18);
		/* Sunlight (or moonlight) in the top corner of the page and the Today card. */
		--glow: rgb(255 200 110 / 0.42);
		--radius: 16px;
		--font: 'Geist Variable', system-ui, -apple-system, sans-serif;
		--display: 'Instrument Serif', Georgia, serif;
		/* Event chips: how much calendar colour goes into the fill and the text. */
		--chip-fill: 14%;
		--chip-ink: color-mix(in srgb, var(--cal) 62%, #1c1b19);
		color-scheme: light;
		/* The sky colours are set from lib/sun.ts (skyAt) and blend minute by minute. */
		--sky-top: #8fbaf0;
		--sky-mid: #d3e5f8;
		--sky-low: #f4efe6;
		--sky: linear-gradient(180deg, var(--sky-top) 0%, var(--sky-mid) 38%, var(--sky-low) 72%, var(--canvas) 100%);
	}
	/* Fade the theme between phases: these are registered as colours below, so they animate.
	   Only once the first theme is on screen (theme-ready), so loading never fades in from day. */
	:global(:root.theme-ready) {
		transition:
			--sky-top 0.9s ease,
			--sky-mid 0.9s ease,
			--sky-low 0.9s ease,
			--glow 0.9s ease,
			--canvas 0.7s ease,
			--surface 0.7s ease,
			--surface-2 0.7s ease,
			--grid 0.7s ease,
			--text 0.7s ease,
			--muted 0.7s ease,
			--faint 0.7s ease,
			--border 0.7s ease;
	}

	/* The theme follows the sun (see lib/sun.ts): data-theme is dawn, day, dusk or night.
	   Day is the default above. */
	:global(:root[data-theme='dawn']) {
		/* Soft peach morning light. */
		--canvas: #f6e9df;
		--surface: #fffaf6;
		--surface-2: #fbf0e8;
		--grid: #fffaf6;
		--offhours: rgb(200 120 80 / 0.07);
		--text: #2a1f1a;
		--muted: #8a7468;
		--faint: #c4ada0;
		--border: #efdcce;
		--hover: rgb(120 60 30 / 0.06);
		--selected: rgb(37 99 235 / 0.1);
		--shadow: 0 1px 2px rgb(120 60 30 / 0.04), 0 10px 28px -18px rgb(150 80 40 / 0.18);
		--glow: rgb(255 150 140 / 0.4);
	}
	:global(:root[data-theme='dusk']) {
		/* Deep plum evening with a warm glow. */
		color-scheme: dark;
		--canvas: #1a1320;
		--surface: #221a29;
		--surface-2: #2a2131;
		--grid: #1e1725;
		--offhours: rgb(0 0 0 / 0.22);
		--text: #f3e9e4;
		--muted: #ad9aa8;
		--faint: #6b5a6a;
		--border: #3a2e40;
		--hover: rgb(255 220 200 / 0.06);
		--selected: rgb(120 170 255 / 0.18);
		--accent: #7cb0ff;
		--accent-ink: #12101a;
		--danger: #ff7a6b;
		--now: #ffb36b;
		--shadow: 0 1px 2px rgb(0 0 0 / 0.3), 0 12px 32px -16px rgb(0 0 0 / 0.6);
		--chip-fill: 22%;
		--chip-ink: color-mix(in srgb, var(--cal) 30%, #fff4ee);
		--glow: rgb(255 120 80 / 0.16);
	}
	:global(:root[data-theme='night']) {
		color-scheme: dark;
		--canvas: #0c0c0e;
		--surface: #151518;
		--surface-2: #1b1b1f;
		--grid: #121215;
		--offhours: rgb(0 0 0 / 0.28);
		--text: #eeedea;
		--muted: #8f8d88;
		--faint: #55534f;
		--border: #26262b;
		--hover: rgb(255 255 255 / 0.05);
		--selected: rgb(96 165 250 / 0.16);
		--accent: #60a5fa;
		--accent-ink: #0c0c0e;
		--danger: #ff6b61;
		--now: #ff6b61;
		--shadow: 0 1px 2px rgb(0 0 0 / 0.3), 0 12px 32px -16px rgb(0 0 0 / 0.6);
		--chip-fill: 20%;
		--chip-ink: color-mix(in srgb, var(--cal) 30%, #ffffff);
		--glow: rgb(110 140 255 / 0.1);
	}
	/* In daylight the panels are frosted glass, so the sky and sunlight show through. */
	:global(:root[data-theme='day'] .panel),
	:global(:root[data-theme='dawn'] .panel) {
		background: color-mix(in srgb, var(--surface) 74%, transparent);
		-webkit-backdrop-filter: blur(28px) saturate(1.6);
		backdrop-filter: blur(28px) saturate(1.6);
		border-color: rgb(255 255 255 / 0.65);
	}
	/* Registered so the transition on :root animates them (and everything using them) smoothly. */
	@property --sky-top { syntax: '<color>'; inherits: true; initial-value: #8fbaf0; }
	@property --sky-mid { syntax: '<color>'; inherits: true; initial-value: #d3e5f8; }
	@property --sky-low { syntax: '<color>'; inherits: true; initial-value: #f4efe6; }
	@property --glow { syntax: '<color>'; inherits: true; initial-value: transparent; }
	@property --canvas { syntax: '<color>'; inherits: true; initial-value: #eef3f9; }
	@property --surface { syntax: '<color>'; inherits: true; initial-value: #ffffff; }
	@property --surface-2 { syntax: '<color>'; inherits: true; initial-value: #f4f7fb; }
	@property --grid { syntax: '<color>'; inherits: true; initial-value: #ffffff; }
	@property --text { syntax: '<color>'; inherits: true; initial-value: #151a22; }
	@property --muted { syntax: '<color>'; inherits: true; initial-value: #687384; }
	@property --faint { syntax: '<color>'; inherits: true; initial-value: #a9b3c1; }
	@property --border { syntax: '<color>'; inherits: true; initial-value: #dde5ef; }
	:global(html, body) {
		margin: 0;
		height: 100%;
		background:
			radial-gradient(70rem 42rem at 92% -12%, var(--glow), transparent 62%),
			var(--sky, var(--canvas));
		background-color: var(--canvas);
		background-attachment: fixed;
		color: var(--text);
		font-family: var(--font);
		font-size: 14px;
		-webkit-font-smoothing: antialiased;
		font-feature-settings: 'ss01', 'tnum';
	}
	:global(*, *::before, *::after) {
		box-sizing: border-box;
	}
	:global(button) {
		font: inherit;
		color: inherit;
	}
	:global(:focus-visible) {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	:global(::selection) {
		background: var(--selected);
	}

	/* ---- event-calendar theme ---- */
	/* `:root .ec` outranks the library's own `.ec` rule, which loads after this stylesheet.
	   Every library colour maps onto our tokens, so its light/dark classes aren't needed. */
	:global(:root .ec) {
		color-scheme: inherit;
		--ec-color-400: var(--faint);
		--ec-color-300: var(--border);
		--ec-color-200: var(--surface-2);
		--ec-color-100: var(--surface-2);
		--ec-color-50: var(--surface);
		--ec-bg-color: transparent;
		--ec-border-color: var(--border);
		--ec-text-color: var(--text);
		--ec-today-bg-color: transparent;
		--ec-highlight-color: var(--selected);
		--ec-popup-bg-color: var(--surface);
		--ec-now-indicator-color: var(--now);
		--ec-bg-event-color: var(--border);
		--ec-bg-event-opacity: 1;
		--ec-event-col-gap: 3px;
		font-family: var(--font);
	}
	:global(.ec-toolbar) {
		display: none;
	}
	:global(.ec-main) {
		border: none;
		scrollbar-width: thin;
	}
	:global(.ec-header) {
		background: var(--surface);
	}
	:global(.ec-col-head.ec-today) {
		background: transparent !important;
	}

	/* Depth for the time grid: a recessed well, soft half-hour lines, shaded off-hours,
	   a lit-up today column and a hover column. */
	:global(.ec-time-grid .ec-body) {
		background: var(--grid);
		box-shadow: inset 0 8px 12px -12px rgb(0 0 0 / 0.25);
	}
	:global(.ec-time-grid .ec-lines > div > div) {
		border-block-end: 1px solid color-mix(in srgb, var(--border) 40%, transparent);
	}
	:global(.ec-time-grid .ec-day) {
		transition: background-color 0.15s;
	}
	:global(.ec-time-grid .ec-body .ec-day:hover) {
		background-color: color-mix(in srgb, var(--accent) 3%, transparent);
	}
	:global(.ec-time-grid .ec-body .ec-day.ec-today) {
		background: linear-gradient(
			180deg,
			color-mix(in srgb, var(--accent) 9%, transparent),
			color-mix(in srgb, var(--accent) 4%, transparent) 40%,
			color-mix(in srgb, var(--accent) 6%, transparent)
		);
		box-shadow:
			inset 1px 0 0 color-mix(in srgb, var(--accent) 25%, transparent),
			inset -1px 0 0 color-mix(in srgb, var(--accent) 25%, transparent);
	}
	:global(.ec-bg-event.off-hours) {
		background: var(--offhours) !important;
		opacity: 1 !important;
		pointer-events: none;
	}
	:global(.ec-time-grid .ec-sidebar) {
		text-align: right;
		padding-inline-end: 0.5rem;
		font-variant-numeric: tabular-nums;
	}
	:global(.ec-now-indicator) {
		box-shadow: 0 0 10px 1px color-mix(in srgb, var(--now) 55%, transparent);
	}
	:global(.ec-col-head) {
		font-size: 0.72rem;
		font-weight: 500;
		letter-spacing: 0.06em;
		text-transform: uppercase;
		color: var(--muted);
		padding: 0.5rem 0;
		border-color: transparent !important;
	}
	:global(.ec-col-head .dh-wd) {
		display: block;
		font-size: 0.66rem;
		letter-spacing: 0.1em;
	}
	:global(.ec-col-head .dh-num) {
		display: inline-grid;
		place-items: center;
		min-width: 2rem;
		height: 2rem;
		margin-top: 0.15rem;
		border-radius: 999px;
		font-family: var(--display);
		font-size: 1.45rem;
		letter-spacing: 0;
		text-transform: none;
		color: var(--text);
	}
	:global(.ec-col-head.ec-today) {
		color: var(--accent);
	}
	:global(.ec-col-head.ec-today .dh-num) {
		background: var(--accent);
		color: var(--accent-ink);
	}
	:global(.ec-sidebar) {
		font-size: 0.7rem;
		color: var(--faint);
	}
	:global(.ec-day.ec-today) {
		background: color-mix(in srgb, var(--accent) 4%, transparent);
	}
	:global(.ec-month-view .ec-day-head) {
		font-size: 0.8rem;
		padding: 0.35rem 0.5rem;
		color: var(--muted);
	}
	:global(.ec-month-view .ec-today .ec-day-head) {
		color: var(--accent-ink);
	}
	:global(.ec-month-view .ec-today .ec-day-head > time),
	:global(.ec-month-view .ec-today .ec-day-head > span) {
		background: var(--accent);
		border-radius: 999px;
		padding: 0.1rem 0.45rem;
		font-weight: 600;
	}
	:global(.ec-other-month) {
		background: var(--surface-2);
	}
	:global(.ec-other-month .ec-day-head) {
		color: var(--faint);
	}
	:global(.ec-sat),
	:global(.ec-sun) {
		background-color: color-mix(in srgb, var(--surface-2) 70%, transparent);
	}

	/* Events: tinted chips with a coloured edge, coloured per calendar via --cal. */
	:global(.ec-event) {
		--cal: var(--accent);
		background: color-mix(in srgb, var(--cal) var(--chip-fill), var(--surface)) !important;
		color: var(--chip-ink) !important;
		border-left: 3px solid var(--cal);
		border-radius: 6px;
		box-shadow: none;
		padding: 1px 6px;
		font-size: 0.78rem;
		font-weight: 500;
		transition:
			transform 0.12s ease,
			box-shadow 0.12s ease;
		cursor: pointer;
	}
	:global(.ec-event:hover) {
		box-shadow: 0 4px 14px -6px color-mix(in srgb, var(--cal) 60%, transparent);
		transform: translateY(-1px);
		z-index: 5;
	}
	:global(.ec-event-time) {
		font-weight: 400;
		opacity: 0.8;
		font-variant-numeric: tabular-nums;
	}
	:global(.ec-all-day .ec-event),
	:global(.ec-month-view .ec-event.all-day) {
		background: var(--cal) !important;
		color: white !important;
		border-left: none;
	}
	/* Due tasks: an outlined chip, so they read differently from events. */
	:global(.ec-event.task-chip),
	:global(.ec-all-day .ec-event.task-chip),
	:global(.ec-month-view .ec-event.task-chip) {
		background: color-mix(in srgb, var(--cal) 8%, var(--surface)) !important;
		color: var(--chip-ink) !important;
		border: 1.5px dashed color-mix(in srgb, var(--cal) 70%, transparent);
	}
	:global(.ec-event.cancelled) {
		text-decoration: line-through;
		opacity: 0.55;
	}
	:global(.ec-list .ec-event) {
		background: transparent !important;
		border-left: none;
		color: var(--text) !important;
		font-size: 0.9rem;
	}
	:global(.ec-list .ec-day-head) {
		background: var(--surface-2);
		font-weight: 600;
	}
	:global(.ec-popup) {
		border-radius: 12px;
		border: 1px solid var(--border);
		box-shadow: var(--shadow);
	}
	:global(.ec-now-indicator) {
		height: 2px;
	}
	:global(.ec-now-indicator::before) {
		width: 9px;
		height: 9px;
	}
</style>
