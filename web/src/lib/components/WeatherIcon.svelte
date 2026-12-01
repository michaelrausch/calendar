<script lang="ts">
	import { describeWeather } from '#lib/weather.ts';

	interface Props {
		/** WMO weather code. */
		code: number;
		day?: boolean;
		size?: number | string;
		/** Gentle motion: turning sun rays, drifting clouds, falling rain. */
		animate?: boolean;
	}
	let { code, day = true, size = 48, animate = true }: Props = $props();

	const kind = $derived(describeWeather(code).kind);
	const cloudy = $derived(kind !== 'clear');
	const dark = $derived(kind === 'storm' || kind === 'rain' || kind === 'cloudy');
	const CLOUD = 'M18 46h28a10 10 0 0 0 1.5-19.9A14 14 0 0 0 21 24.5 11 11 0 0 0 18 46Z';
</script>

<svg viewBox="0 0 64 64" width={size} height={size} class:animate class={kind} aria-hidden="true">
	{#if !cloudy || kind === 'partly'}
		<g transform={kind === 'partly' ? 'translate(23 22) scale(0.68)' : 'translate(32 32)'}>
			{#if day}
				<g class="rays">
					{#each { length: 8 } as _, i (i)}
						<line x1="0" y1="-17" x2="0" y2="-22" transform="rotate({i * 45})" />
					{/each}
				</g>
				<circle r="11.5" class="sun" />
			{:else}
				<path d="M4 -16a16 16 0 1 0 12 26A13 13 0 0 1 4 -16Z" class="moon" />
				{#if !cloudy}
					<circle cx="-16" cy="-12" r="1.3" class="star" />
					<circle cx="17" cy="-17" r="1" class="star s2" />
					<circle cx="-19" cy="10" r="0.9" class="star s3" />
				{/if}
			{/if}
		</g>
	{/if}
	{#if cloudy}
		<g class="cloud-group" transform={kind === 'partly' ? 'translate(6 6)' : 'translate(0 -2)'}>
			{#if kind !== 'partly'}<path d={CLOUD} class="cloud back" transform="translate(-7 -6) scale(0.8)" />{/if}
			<path d={CLOUD} class="cloud" class:dark />
		</g>
		{#if kind === 'rain' || kind === 'drizzle'}
			<g class="drops" class:fine={kind === 'drizzle'}>
				<line x1="25" y1="49" x2="23" y2="55" />
				<line x1="33" y1="49" x2="31" y2="55" class="d2" />
				<line x1="41" y1="49" x2="39" y2="55" class="d3" />
			</g>
		{:else if kind === 'snow'}
			<g class="flakes">
				<circle cx="24" cy="51" r="1.8" />
				<circle cx="32" cy="53" r="1.8" class="d2" />
				<circle cx="40" cy="51" r="1.8" class="d3" />
			</g>
		{:else if kind === 'storm'}
			<path d="M34 43 27 54h6l-3 9 10-13h-6l4-7Z" class="bolt" />
		{:else if kind === 'fog'}
			<g class="fog">
				<line x1="14" y1="50" x2="46" y2="50" />
				<line x1="20" y1="55" x2="52" y2="55" class="d2" />
			</g>
		{/if}
	{/if}
</svg>

<style>
	svg {
		overflow: visible;
		flex: none;
	}
	.sun {
		fill: #ffb72b;
		filter: drop-shadow(0 0 6px rgb(255 183 43 / 0.55));
	}
	.rays {
		stroke: #ffb72b;
		stroke-width: 3;
		stroke-linecap: round;
		transform-box: fill-box;
		transform-origin: center;
	}
	.moon {
		fill: #f4e4a8;
		filter: drop-shadow(0 0 6px rgb(244 228 168 / 0.45));
	}
	.star {
		fill: #f4e4a8;
	}
	.cloud {
		fill: #fbfcfe;
		stroke: rgb(40 50 70 / 0.08);
		stroke-width: 1;
	}
	.cloud.back {
		fill: #d5dcE7;
		stroke: none;
	}
	.cloud.dark {
		fill: #c3cad6;
	}
	.drops line {
		stroke: #5aa3ff;
		stroke-width: 2.6;
		stroke-linecap: round;
	}
	.drops.fine line {
		stroke-width: 1.8;
		stroke-dasharray: 2 3;
	}
	.flakes circle {
		fill: #e8f1ff;
		stroke: #9dbbe6;
		stroke-width: 0.6;
	}
	.bolt {
		fill: #ffcc33;
		filter: drop-shadow(0 0 4px rgb(255 204 51 / 0.6));
	}
	.fog line {
		stroke: #b9c2cf;
		stroke-width: 3;
		stroke-linecap: round;
	}

	@media (prefers-reduced-motion: no-preference) {
		.animate .rays {
			animation: spin 28s linear infinite;
		}
		.animate .star {
			animation: twinkle 3s ease-in-out infinite;
		}
		.animate .s2 {
			animation-delay: 1s;
		}
		.animate .s3 {
			animation-delay: 2s;
		}
		.animate .cloud-group {
			animation: drift 7s ease-in-out infinite alternate;
		}
		.animate .drops line,
		.animate .flakes circle {
			animation: fall 1.2s linear infinite;
		}
		.animate .flakes circle {
			animation-duration: 2.6s;
		}
		.animate .d2 {
			animation-delay: 0.4s !important;
		}
		.animate .d3 {
			animation-delay: 0.8s !important;
		}
		.animate .bolt {
			animation: flash 3.2s ease-in-out infinite;
		}
		.animate .fog line {
			animation: drift 5s ease-in-out infinite alternate;
		}
	}
	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
	@keyframes twinkle {
		50% {
			opacity: 0.25;
		}
	}
	@keyframes drift {
		from {
			translate: -1.5px 0;
		}
		to {
			translate: 1.5px 0;
		}
	}
	@keyframes fall {
		from {
			translate: 0 -3px;
			opacity: 0;
		}
		30% {
			opacity: 1;
		}
		to {
			translate: -1px 6px;
			opacity: 0;
		}
	}
	@keyframes flash {
		0%,
		60%,
		100% {
			opacity: 1;
		}
		64%,
		70% {
			opacity: 0.2;
		}
		67% {
			opacity: 1;
		}
	}
</style>
