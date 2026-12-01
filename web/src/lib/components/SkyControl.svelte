<script lang="ts">
	import type { Theme } from '#lib/theme.svelte.ts';

	interface Props {
		theme: Theme;
	}
	let { theme }: Props = $props();

	let open = $state(false);

	const minutesLabel = (m: number) =>
		new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(
			new Date(2000, 0, 1, Math.floor(m / 60), m % 60)
		);
	const nowMinutes = $derived(theme.clock.hour * 60 + theme.clock.minute);
</script>

<div class="sky-wrap">
	<button
		type="button"
		class="sky {theme.phase}"
		class:previewing={theme.previewMinutes !== null}
		title="{theme.label} · click to preview other times"
		aria-label="{theme.label}. Preview other times of day"
		aria-expanded={open}
		onclick={() => (open = !open)}
	>
		{#if theme.phase === 'day'}
			<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="3" /><path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1 1M11.6 11.6l1 1M3.4 12.6l1-1M11.6 4.4l1-1" /></svg>
		{:else if theme.phase === 'night'}
			<svg viewBox="0 0 16 16"><path d="M13.5 9.5A5.5 5.5 0 0 1 6.5 2.5a5.5 5.5 0 1 0 7 7Z" /></svg>
		{:else}
			<!-- Sun on the horizon -->
			<svg viewBox="0 0 16 16"><path d="M4.5 11a3.5 3.5 0 0 1 7 0M1.5 11h13M8 3.5V5.5M3.2 6.2l1.2 1.2M12.8 6.2l-1.2 1.2M3 13.5h10" /></svg>
		{/if}
	</button>
	{#if open}
		<div class="sky-panel" role="dialog" aria-label="Preview time of day">
			<div class="sky-head">
				<span class="sky-time">{minutesLabel(theme.previewMinutes ?? nowMinutes)}</span>
				<span class="sky-phase">{theme.phase}</span>
				{#if theme.previewMinutes !== null}<span class="sky-badge">Preview</span>{/if}
			</div>
			<input
				type="range"
				min="0"
				max="1425"
				step="15"
				value={theme.previewMinutes ?? nowMinutes - (nowMinutes % 15)}
				oninput={(e) => (theme.previewMinutes = Number(e.currentTarget.value))}
				aria-label="Time of day"
			/>
			<div class="sky-scale" aria-hidden="true"><span>12am</span><span>6am</span><span>12pm</span><span>6pm</span><span>12am</span></div>
			<p class="sky-note">{theme.label}</p>
			<div class="sky-mode" role="radiogroup" aria-label="Theme">
				<button
					type="button"
					role="radio"
					aria-checked={theme.mode === 'auto'}
					class:on={theme.mode === 'auto'}
					onclick={() => theme.setMode('auto')}>Follow the sun</button
				>
				<button
					type="button"
					role="radio"
					aria-checked={theme.mode === 'dark'}
					class:on={theme.mode === 'dark'}
					onclick={() => theme.setMode('dark')}>Always dark</button
				>
			</div>
			<div class="sky-actions">
				<button
					type="button"
					class="btn"
					disabled={theme.previewMinutes === null}
					onclick={() => (theme.previewMinutes = null)}
				>
					Back to now
				</button>
				<button type="button" class="btn" onclick={() => (open = false)}>Close</button>
			</div>
		</div>
	{/if}
</div>

<style>
	svg {
		width: 1rem;
		height: 1rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.btn {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		border: 1px solid var(--border);
		background: var(--surface);
		border-radius: 999px;
		padding: 0.38rem 0.85rem;
		font-weight: 500;
		cursor: pointer;
		text-decoration: none;
		transition: background 0.15s;
	}
	.btn:hover {
		background: var(--hover);
	}
	.sky-wrap {
		position: relative;
	}
	.sky {
		width: 2.1rem;
		height: 2.1rem;
		display: grid;
		place-items: center;
		border-radius: 999px;
		border: none;
		background: none;
		cursor: pointer;
	}
	.sky:hover {
		background: var(--hover);
	}
	.sky.previewing {
		box-shadow: 0 0 0 2px var(--accent);
	}
	.sky-panel {
		position: absolute;
		right: 0;
		top: calc(100% + 0.5rem);
		z-index: 50;
		width: 18rem;
		padding: 0.9rem 1rem;
		border-radius: 14px;
		background: var(--surface);
		border: 1px solid var(--border);
		box-shadow: var(--shadow), 0 20px 40px -20px rgb(0 0 0 / 0.35);
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
	}
	.sky-head {
		display: flex;
		align-items: baseline;
		gap: 0.5rem;
	}
	.sky-time {
		font-family: var(--display);
		font-size: 1.6rem;
	}
	.sky-phase {
		color: var(--muted);
		text-transform: capitalize;
	}
	.sky-badge {
		margin-left: auto;
		font-size: 0.68rem;
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.06em;
		color: var(--accent);
	}
	.sky-panel input[type='range'] {
		width: 100%;
		accent-color: var(--accent);
		/* The track shows the day: night, dawn, day, dusk, night. */
		background: linear-gradient(90deg, #1b2140 0%, #1b2140 22%, #f4b38b 27%, #bcd6f5 35%, #bcd6f5 75%, #c9708a 82%, #1b2140 88%);
		border-radius: 999px;
		height: 0.5rem;
		appearance: none;
		-webkit-appearance: none;
	}
	.sky-panel input[type='range']::-webkit-slider-thumb {
		-webkit-appearance: none;
		width: 1.1rem;
		height: 1.1rem;
		border-radius: 50%;
		background: var(--surface);
		border: 2px solid var(--accent);
		box-shadow: 0 1px 4px rgb(0 0 0 / 0.3);
		cursor: grab;
	}
	.sky-panel input[type='range']::-moz-range-thumb {
		width: 1rem;
		height: 1rem;
		border-radius: 50%;
		background: var(--surface);
		border: 2px solid var(--accent);
		cursor: grab;
	}
	.sky-scale {
		display: flex;
		justify-content: space-between;
		font-size: 0.65rem;
		color: var(--faint);
	}
	.sky-note {
		margin: 0;
		font-size: 0.75rem;
		color: var(--muted);
	}
	.sky-mode {
		display: flex;
		padding: 3px;
		border-radius: 999px;
		background: var(--surface-2);
		border: 1px solid var(--border);
	}
	.sky-mode button {
		flex: 1;
		border: none;
		background: transparent;
		padding: 0.3rem 0.6rem;
		border-radius: 999px;
		font-size: 0.78rem;
		font-weight: 500;
		color: var(--muted);
		cursor: pointer;
	}
	.sky-mode button.on {
		background: var(--surface);
		color: var(--text);
		box-shadow:
			0 1px 2px rgb(0 0 0 / 0.08),
			0 0 0 1px var(--border);
	}
	.sky-actions {
		display: flex;
		justify-content: flex-end;
		gap: 0.4rem;
	}
	.sky-actions .btn:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.sky.day {
		color: #e8a317;
	}
	.sky.dawn {
		color: #e7814f;
	}
	.sky.dusk {
		color: #ffb36b;
	}
	.sky.night {
		color: #a9b8ff;
	}
</style>
