<script lang="ts">
	import { api } from '#lib/api.ts';

	interface Props {
		/** "Good morning" etc. */
		greeting: string;
		/** Current time; ticks. */
		now: number;
		/** After signing out: a goodbye instead of a welcome. */
		farewell?: boolean;
	}
	let { greeting, now, farewell = false }: Props = $props();

	const time = $derived(new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(now));
	const date = $derived(
		new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' }).format(now)
	);
	let going = $state(false);

	let info = $state<{ signups: boolean; terms_url: string | null; privacy_url: string | null } | null>(null);
	api.authInfo().then((i) => (info = i), () => {});
</script>

<main class="signin">
	<div class="clock" aria-hidden="true">
		<span class="time">{time}</span>
		<span class="date">{date}</span>
	</div>

	<section class="card" aria-labelledby="signin-title">
		<span class="orb" aria-hidden="true"></span>
		<h1 id="signin-title">{farewell ? 'See you soon.' : `${greeting}.`}</h1>
		<p class="lede">
			{farewell ? 'You’re signed out.' : 'Your calendar, tasks and the day ahead, all in one place.'}
		</p>
		<a class="go" class:going href="/auth/login" onclick={() => (going = true)}>
			<svg viewBox="0 0 20 20" aria-hidden="true"
				><circle cx="7" cy="10" r="3.5" /><path d="M10.5 10H18M15 10v3M17.5 10v2" /></svg
			>
			{going ? 'Opening sign-in…' : farewell ? 'Sign in again' : 'Sign in'}
		</a>
		{#if info?.signups && !farewell}
			<a class="alt" href="/auth/login?signup=1">New here? Create an account</a>
		{/if}
		<p class="fine">
			Secure single sign-on.
			{#if info?.terms_url || info?.privacy_url}
				By signing in you agree to the
				{#if info.terms_url}<a href={info.terms_url} target="_blank" rel="noopener">terms</a>{/if}
				{#if info.terms_url && info.privacy_url}and{/if}
				{#if info.privacy_url}<a href={info.privacy_url} target="_blank" rel="noopener">privacy policy</a>{/if}.
			{/if}
		</p>
	</section>
</main>

<style>
	.signin {
		min-height: 100dvh;
		display: grid;
		place-content: center;
		justify-items: center;
		gap: 2.25rem;
		padding: 2rem 1rem;
	}
	.clock {
		display: flex;
		flex-direction: column;
		align-items: center;
		animation: rise 0.8s cubic-bezier(0.2, 0.8, 0.2, 1) both;
	}
	.time {
		font-family: var(--display);
		font-size: clamp(4.5rem, 14vw, 8.5rem);
		line-height: 0.9;
		letter-spacing: -0.03em;
	}
	.date {
		margin-top: 0.4rem;
		font-family: var(--display);
		font-style: italic;
		font-size: clamp(1.2rem, 3vw, 1.6rem);
		color: color-mix(in oklab, var(--text) 70%, transparent);
	}
	.card {
		width: min(25rem, 100%);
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
		animation: rise 0.8s 0.08s cubic-bezier(0.2, 0.8, 0.2, 1) both;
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
		font-size: 2.3rem;
		line-height: 1.05;
	}
	.lede {
		margin: 0.5rem 0 1.5rem;
		color: var(--muted);
		text-wrap: balance;
	}
	.go {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 0.55rem;
		width: 100%;
		padding: 0.8rem 1.2rem;
		border-radius: 999px;
		font-weight: 600;
		text-decoration: none;
		background: var(--accent);
		color: var(--accent-ink);
		box-shadow: 0 12px 26px -12px var(--accent);
		transition:
			transform 0.15s,
			filter 0.15s;
	}
	.go:hover {
		transform: translateY(-1px);
		filter: brightness(1.07);
	}
	.go:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 3px;
	}
	.go.going {
		opacity: 0.8;
		pointer-events: none;
	}
	.go svg {
		width: 1.1rem;
		height: 1.1rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.8;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.fine {
		margin: 0.9rem 0 0;
		font-size: 0.75rem;
		color: var(--faint);
	}
	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(12px);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.clock,
		.card {
			animation: none;
		}
	}
	.alt {
		margin-top: 0.7rem;
		font-size: 0.85rem;
		color: var(--muted);
	}
	.fine a {
		color: inherit;
	}
</style>
