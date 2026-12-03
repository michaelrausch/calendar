<script lang="ts">
	import { ApiError, api } from '#lib/api.ts';
	import SetupCard from './SetupCard.svelte';

	interface Props {
		greeting: string;
		name: string | null;
		/** Back from paying and waiting for the confirmation to arrive. */
		confirming: boolean;
		/** Set when the payment form could not be opened. */
		problem: string | null;
		onsignout: () => void;
	}
	let { greeting, name, confirming, problem, onsignout }: Props = $props();

	let busy = $state(false);
	let error = $state<string | null>(null);

	async function subscribe() {
		if (busy) return;
		busy = true;
		error = null;
		try {
			const { url } = await api.checkout();
			// Paddle sends us back here with the transaction in the address.
			window.location.assign(url);
		} catch (err) {
			error = err instanceof ApiError ? err.message : 'Could not reach the server. Try again.';
			busy = false;
		}
	}
</script>

{#if confirming}
	<SetupCard title="Thank you." lede="Confirming your payment. This takes a few seconds." />
{:else}
	<SetupCard
		title={name ? `${greeting}, ${name}.` : `${greeting}.`}
		lede="Your free trial has ended. Subscribe to keep using your calendar. Nothing has been deleted."
	>
		{#if error || problem}<p class="error" role="alert">{error ?? problem}</p>{/if}
		<button class="go" type="button" onclick={subscribe} disabled={busy}>{busy ? 'Opening…' : 'Subscribe'}</button>
		<p class="fine">Payments are handled securely by Paddle. You can cancel any time from your account.</p>
		<button class="link" type="button" onclick={onsignout}>Sign out</button>
	</SetupCard>
{/if}
