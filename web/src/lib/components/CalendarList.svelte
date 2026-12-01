<script lang="ts">
	import type { CalendarInfo } from '#lib/types.ts';

	interface Props {
		title: string;
		calendars: CalendarInfo[];
		colorOf: (id: string) => string;
		isVisible: (id: string) => boolean;
		ontoggle: (id: string) => void;
	}
	let { title, calendars, colorOf, isVisible, ontoggle }: Props = $props();
</script>

{#if calendars.length}
	<section>
		<h2>{title}</h2>
		<ul>
			{#each calendars as cal (cal.id)}
				<li>
					<label title={cal.description ?? cal.name} style:--cal={colorOf(cal.id)}>
						<input type="checkbox" checked={isVisible(cal.id)} onchange={() => ontoggle(cal.id)} />
						<span class="box">
							<svg viewBox="0 0 16 16"><path d="m4 8.5 2.5 2.5L12 5.5" /></svg>
						</span>
						<span class="name">{cal.name}</span>
					</label>
				</li>
			{/each}
		</ul>
	</section>
{/if}

<style>
	h2 {
		font-size: 0.68rem;
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.08em;
		color: var(--muted);
		margin: 0 0 0.35rem 0.4rem;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	label {
		display: flex;
		align-items: center;
		gap: 0.6rem;
		padding: 0.4rem;
		border-radius: 8px;
		cursor: pointer;
		transition: background 0.15s;
	}
	label:hover {
		background: var(--hover);
	}
	input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.box {
		width: 1rem;
		height: 1rem;
		border-radius: 5px;
		border: 1.6px solid var(--cal);
		display: grid;
		place-items: center;
		flex: none;
		transition: background 0.15s;
	}
	svg {
		width: 0.7rem;
		height: 0.7rem;
		fill: none;
		stroke: white;
		stroke-width: 2.4;
		stroke-linecap: round;
		stroke-linejoin: round;
		opacity: 0;
	}
	input:checked + .box {
		background: var(--cal);
	}
	input:checked + .box svg {
		opacity: 1;
	}
	input:focus-visible + .box {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	input:not(:checked) ~ .name {
		color: var(--muted);
	}
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
</style>
