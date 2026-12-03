<script lang="ts">
	import { ApiError, api } from '#lib/api.ts';
	import SetupCard from './SetupCard.svelte';

	interface Props {
		greeting: string;
		name: string | null;
		/** The zone the browser reports, as the starting choice. */
		onfinished: () => void;
		onsignout: () => void;
	}
	let { greeting, name, onfinished, onsignout }: Props = $props();

	const detected = Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
	const zones: string[] = (Intl as unknown as { supportedValuesOf?: (k: string) => string[] }).supportedValuesOf?.('timeZone') ?? [detected];

	let timezone = $state(detected);
	let location = $state<{ latitude: number; longitude: number } | null>(null);
	let locating = $state(false);
	let busy = $state(false);
	let error = $state<string | null>(null);

	function locate() {
		if (!navigator.geolocation) {
			error = 'Your browser can’t share its location.';
			return;
		}
		locating = true;
		error = null;
		navigator.geolocation.getCurrentPosition(
			(p) => {
				// Two decimals (about a kilometre) is plenty for sunrise and sunset.
				location = { latitude: +p.coords.latitude.toFixed(2), longitude: +p.coords.longitude.toFixed(2) };
				locating = false;
			},
			() => {
				error = 'Couldn’t get your location. You can skip this and add it later.';
				locating = false;
			},
			{ timeout: 10_000 }
		);
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		busy = true;
		error = null;
		try {
			await api.saveSettings({ timezone, location });
			onfinished();
		} catch (err) {
			error = err instanceof ApiError ? err.message : 'Could not reach the server. Try again.';
		} finally {
			busy = false;
		}
	}
</script>

<SetupCard
	title={name ? `${greeting}, ${name}.` : `${greeting}.`}
	lede="Two quick things so the calendar fits your day."
>
	<form onsubmit={save}>
		<label>
			<span>Your time zone</span>
			<input bind:value={timezone} list="zones" autocomplete="off" spellcheck="false" required />
			<datalist id="zones">
				{#each zones as zone (zone)}<option value={zone}></option>{/each}
			</datalist>
		</label>
		<div class="where">
			<span>Where you are <em>(optional)</em></span>
			{#if location}
				<p class="got">Got it: {location.latitude}, {location.longitude}</p>
			{:else}
				<button class="ghost" type="button" onclick={locate} disabled={locating}>
					{locating ? 'Asking…' : 'Use my location'}
				</button>
			{/if}
			<p class="fine">Only used to match the colours to sunrise and sunset, and for your forecast.</p>
		</div>
		{#if error}<p class="error" role="alert">{error}</p>{/if}
		<button class="go" type="submit" disabled={busy}>{busy ? 'Saving…' : 'Continue'}</button>
	</form>
	<button class="link" type="button" onclick={onsignout}>Sign out</button>
</SetupCard>

<style>
	.where {
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
		font-size: 0.8rem;
		color: var(--muted);
	}
	em {
		font-style: normal;
		color: var(--faint);
	}
	.ghost {
		align-self: flex-start;
		padding: 0.5rem 0.9rem;
		border-radius: 999px;
		font: inherit;
		font-size: 0.85rem;
		color: var(--text);
		cursor: pointer;
		background: transparent;
		border: 1px solid color-mix(in oklab, var(--text) 20%, transparent);
	}
	.ghost:hover:not(:disabled) {
		background: color-mix(in oklab, var(--text) 6%, transparent);
	}
	.got {
		margin: 0;
		color: var(--text);
		font-size: 0.9rem;
	}
	.fine {
		margin: 0;
	}
</style>
