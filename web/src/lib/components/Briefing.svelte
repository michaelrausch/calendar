<script lang="ts">
	import { untrack } from 'svelte';

	import { api } from '#lib/api.ts';
	import { KEYS, load as loadStored, save } from '#lib/storage.ts';
	import type { Occurrence, Todo } from '#lib/types.ts';

	interface Props {
		today: string;
		/** Wall-clock now (`YYYY-MM-DDTHH:MM:SS`), for the part of the day. */
		nowLocal: string;
		/** Today's and tomorrow's events and the open tasks: a new briefing when they change. */
		events: Occurrence[];
		todos: Todo[];
	}
	let { today, nowLocal, events, todos }: Props = $props();

	// Today's last briefing shows at once; the server's (usually cached) answer replaces it.
	const kept = loadStored<{ day: string; text: string } | null>(KEYS.briefing, null);
	let text = $state<string | null>(untrack(() => (kept?.day === today ? kept.text : null)));
	let loading = $state(false);
	let failed = $state(false);

	const part = $derived.by(() => {
		const h = Number(nowLocal.slice(11, 13));
		return h < 12 ? 'morning' : h < 17 ? 'afternoon' : 'evening';
	});
	/** What the server writes the briefing from; it caches on the same, so refetching is cheap. */
	const key = $derived(
		[
			today,
			part,
			// Whether each event is over, under way or to come: a new briefing as each starts and ends.
			...events.map((o) => `${o.id}@${o.etag}:${o.end <= nowLocal ? 'done' : o.start <= nowLocal ? 'now' : 'next'}`),
			...todos.map((t) => `${t.id}@${t.etag}`)
		].join('|')
	);

	let seq = 0;
	async function load() {
		const mine = ++seq;
		loading = true;
		try {
			const r = await api.ai.briefing();
			if (mine !== seq) return;
			text = r.text;
			failed = false;
			save(KEYS.briefing, { day: today, text: r.text });
		} catch {
			if (mine === seq) failed = true;
		} finally {
			if (mine === seq) loading = false;
		}
	}

	// Wait for the burst of reloads after a change to settle.
	$effect(() => {
		void key;
		const timer = setTimeout(load, 700);
		return () => clearTimeout(timer);
	});
</script>

<section class="briefing" aria-live="polite" aria-busy={loading}>
	<span class="spark" aria-hidden="true">✦</span>
	{#if text}
		<!-- The model marks the important phrases with **…**: odd parts are highlighted. -->
		<p class:stale={loading}>
			{#each text.split(/\*\*(.+?)\*\*/) as part, i (i)}
				{#if i % 2}<mark>{part}</mark>{:else}{part.replaceAll('**', '')}{/if}
			{/each}
		</p>
	{:else if failed}
		<p class="muted">
			Couldn't write today's briefing. <button type="button" class="link" onclick={load}>Try again</button>
		</p>
	{:else}
		<div class="lines" aria-label="Writing today's briefing">
			<span></span><span></span>
		</div>
	{/if}
</section>

<style>
	.briefing {
		display: flex;
		gap: 0.75rem;
		align-items: flex-start;
		padding: 0.9rem 1.1rem;
		border-radius: var(--radius);
		border: 1px solid var(--border);
		background: var(--surface);
	}
	.spark {
		color: var(--muted);
		font-size: 1rem;
		line-height: 1.5;
	}
	p {
		margin: 0;
		line-height: 1.5;
		transition: opacity 0.2s;
	}
	p.stale {
		opacity: 0.6;
	}
	mark {
		background: linear-gradient(transparent 60%, color-mix(in srgb, #f5a524 35%, transparent) 60%);
		color: var(--text);
		font-weight: 600;
		padding: 0 0.1em;
	}
	.muted {
		color: var(--muted);
		font-size: 0.9rem;
	}
	.link {
		border: none;
		background: none;
		padding: 0;
		color: var(--accent);
		cursor: pointer;
		font: inherit;
	}
	.lines {
		flex: 1;
		display: flex;
		flex-direction: column;
		gap: 0.45rem;
		padding-top: 0.35rem;
	}
	.lines span {
		height: 0.7rem;
		border-radius: 999px;
		background: linear-gradient(90deg, var(--hover), var(--border), var(--hover));
		background-size: 200% 100%;
		animation: shimmer 1.4s linear infinite;
	}
	.lines span:last-child {
		width: 60%;
	}
	@keyframes shimmer {
		to {
			background-position: -200% 0;
		}
	}
</style>
