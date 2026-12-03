<script lang="ts">
	import { ApiError, api } from '#lib/api.ts';

	interface Props {
		/** "Good morning" etc. */
		greeting: string;
		/** Their first name, if the identity provider gave one. */
		name: string | null;
		/** Called once a server is connected and the person presses Continue. */
		onconnected: () => void;
		onsignout: () => void;
	}
	let { greeting, name, onconnected, onsignout }: Props = $props();

	let url = $state('');
	let username = $state('');
	let password = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	/** Calendar names found, once connected. */
	let found = $state<string[] | null>(null);

	async function connect(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		busy = true;
		error = null;
		try {
			const result = await api.connectAccount({ url, username, password });
			// Not needed any more; don't keep it around in the page.
			password = '';
			found = result.calendars;
		} catch (err) {
			error = err instanceof ApiError ? err.message : 'Could not reach the server. Try again.';
		} finally {
			busy = false;
		}
	}
</script>

<main class="connect">
	<section class="card" aria-labelledby="connect-title">
		<span class="orb" aria-hidden="true"></span>
		{#if found}
			<h1 id="connect-title">Connected.</h1>
			<p class="lede">
				{#if found.length === 0}
					Signed in, but that account has no calendars yet. You can add some on your calendar service.
				{:else}
					Found {found.length === 1 ? 'your calendar' : `${found.length} calendars`}:
					{found.join(', ')}.
				{/if}
			</p>
			<button class="go" type="button" onclick={onconnected}>Continue</button>
		{:else}
			<h1 id="connect-title">{name ? `${greeting}, ${name}.` : `${greeting}.`}</h1>
			<p class="lede">Connect the calendar you want to use. Any CalDAV service works: iCloud, Fastmail, Nextcloud, Radicale…</p>
			<form onsubmit={connect}>
				<label>
					<span>Server address</span>
					<input
						bind:value={url}
						type="text"
						inputmode="url"
						autocapitalize="off"
						autocomplete="url"
						spellcheck="false"
						placeholder="caldav.example.com"
						required
					/>
				</label>
				<label>
					<span>Username</span>
					<input bind:value={username} type="text" autocapitalize="off" autocomplete="username" spellcheck="false" required />
				</label>
				<label>
					<span>Password</span>
					<input bind:value={password} type="password" autocomplete="current-password" required />
				</label>
				{#if error}<p class="error" role="alert">{error}</p>{/if}
				<button class="go" type="submit" disabled={busy}>{busy ? 'Connecting…' : 'Connect'}</button>
			</form>
			<p class="fine">
				iCloud, Fastmail and Google need an app-specific password. We store it encrypted and only use it to read and
				change your calendar.
			</p>
			<button class="link" type="button" onclick={onsignout}>Sign out</button>
		{/if}
	</section>
</main>

<style>
	.connect {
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
	form {
		width: 100%;
		display: flex;
		flex-direction: column;
		gap: 0.8rem;
		text-align: left;
	}
	label {
		display: flex;
		flex-direction: column;
		gap: 0.25rem;
		font-size: 0.8rem;
		color: var(--muted);
	}
	input {
		font: inherit;
		font-size: 1rem;
		color: var(--text);
		padding: 0.65rem 0.8rem;
		border-radius: 12px;
		border: 1px solid color-mix(in oklab, var(--text) 16%, transparent);
		background: color-mix(in srgb, var(--surface) 85%, transparent);
	}
	input:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 1px;
	}
	.error {
		margin: 0;
		padding: 0.6rem 0.8rem;
		border-radius: 12px;
		font-size: 0.85rem;
		color: var(--text);
		background: color-mix(in srgb, #e5484d 16%, transparent);
		border: 1px solid color-mix(in srgb, #e5484d 40%, transparent);
	}
	.go {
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
	.go:hover:not(:disabled) {
		transform: translateY(-1px);
		filter: brightness(1.07);
	}
	.go:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 3px;
	}
	.go:disabled {
		opacity: 0.7;
		cursor: progress;
	}
	.fine {
		margin: 0.9rem 0 0;
		font-size: 0.75rem;
		color: var(--faint);
		text-wrap: balance;
	}
	.link {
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
