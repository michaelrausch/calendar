<script lang="ts">
	import type { Snippet } from 'svelte';

	interface Props {
		title: string;
		/** Shown under the title. */
		lede?: string;
		children?: Snippet;
	}
	let { title, lede, children }: Props = $props();
</script>

<!-- The frame shared by the first-run screens: onboarding and the paywall. -->
<main class="setup">
	<section class="card" aria-labelledby="setup-title">
		<span class="orb" aria-hidden="true"></span>
		<h1 id="setup-title">{title}</h1>
		{#if lede}<p class="lede">{lede}</p>{/if}
		{@render children?.()}
	</section>
</main>

<style>
	.setup {
		min-height: 100dvh;
		display: grid;
		place-items: center;
		padding: 2rem 1rem;
	}
	.card {
		width: min(26rem, 100%);
		display: flex;
		flex-direction: column;
		align-items: center;
		text-align: center;
		padding: 2rem 1.75rem 1.5rem;
		border-radius: 26px;
		background: color-mix(in srgb, var(--surface) 72%, transparent);
		-webkit-backdrop-filter: blur(28px) saturate(1.5);
		backdrop-filter: blur(28px) saturate(1.5);
		border: 1px solid color-mix(in oklab, var(--text) 8%, transparent);
		box-shadow: var(--shadow);
	}
	.orb {
		width: 2.6rem;
		height: 2.6rem;
		border-radius: 50%;
		background: conic-gradient(from 210deg, #ff8a5c, #ffcf5c, #7cc4ff, #8b7bff, #ff8a5c);
		box-shadow: 0 10px 26px -10px rgb(255 140 90 / 0.7);
		margin-bottom: 1rem;
	}
	h1 {
		margin: 0;
		font-family: var(--display);
		font-weight: 400;
		font-size: 2.1rem;
		line-height: 1.05;
	}
	.lede {
		margin: 0.5rem 0 1.25rem;
		color: var(--muted);
		text-wrap: balance;
	}
	/* Buttons, fields and notes placed inside by the screens. */
	.card :global(form) {
		width: 100%;
		display: flex;
		flex-direction: column;
		gap: 0.8rem;
		text-align: left;
	}
	.card :global(label) {
		display: flex;
		flex-direction: column;
		gap: 0.25rem;
		font-size: 0.8rem;
		color: var(--muted);
	}
	.card :global(input) {
		font: inherit;
		font-size: 1rem;
		color: var(--text);
		padding: 0.65rem 0.8rem;
		border-radius: 12px;
		border: 1px solid color-mix(in oklab, var(--text) 16%, transparent);
		background: color-mix(in srgb, var(--surface) 85%, transparent);
	}
	.card :global(input:focus-visible) {
		outline: 2px solid var(--accent);
		outline-offset: 1px;
	}
	.card :global(.error) {
		margin: 0;
		padding: 0.6rem 0.8rem;
		border-radius: 12px;
		font-size: 0.85rem;
		color: var(--text);
		background: color-mix(in srgb, #e5484d 16%, transparent);
		border: 1px solid color-mix(in srgb, #e5484d 40%, transparent);
	}
	.card :global(.go) {
		width: 100%;
		margin-top: 0.4rem;
		padding: 0.8rem 1.2rem;
		border: 0;
		border-radius: 999px;
		font: inherit;
		font-weight: 600;
		cursor: pointer;
		background: var(--accent);
		color: var(--accent-ink);
		box-shadow: 0 12px 26px -12px var(--accent);
		transition:
			transform 0.15s,
			filter 0.15s;
	}
	.card :global(.go:hover:not(:disabled)) {
		transform: translateY(-1px);
		filter: brightness(1.07);
	}
	.card :global(.go:focus-visible) {
		outline: 2px solid var(--accent);
		outline-offset: 3px;
	}
	.card :global(.go:disabled) {
		opacity: 0.7;
		cursor: progress;
	}
	.card :global(.fine) {
		margin: 0.9rem 0 0;
		font-size: 0.75rem;
		color: var(--faint);
		text-wrap: balance;
	}
	.card :global(.link) {
		margin-top: 0.6rem;
		border: 0;
		background: none;
		font: inherit;
		font-size: 0.8rem;
		color: var(--muted);
		text-decoration: underline;
		cursor: pointer;
	}
</style>
