<script lang="ts">
	import Mochi from './Mochi.svelte';
	import { tick } from 'svelte';

	import { ApiError, api, applyAction } from '#lib/api.ts';
	import { describe } from '#lib/actions.ts';
	import type { AiAction } from '#lib/types.ts';

	interface Props {
		colorOf: (id: string) => string;
		/** Something was applied: reload what's on screen. */
		onchanged: () => void;
	}
	let { colorOf, onchanged }: Props = $props();

	/** Open (⌘K, `/` or the header button) or close the overlay. The conversation is kept while it's closed. */
	export function toggle() {
		open = !open;
	}

	interface Turn {
		role: 'user' | 'assistant';
		text: string;
		actions: AiAction[];
	}
	type Status = { state: 'pending' | 'busy' | 'applied' | 'skipped' | 'failed'; error?: string };

	let open = $state(false);
	let dialog: HTMLDialogElement | undefined = $state();
	let log: HTMLElement | undefined = $state();
	let input: HTMLTextAreaElement | undefined = $state();
	let conversation = $state<string | undefined>();
	let turns = $state<Turn[]>([]);
	let status = $state<Record<string, Status>>({});
	let message = $state('');
	let busy = $state(false);
	/** Mochi is briefly happy after an answer or an applied change. */
	let cheer = $state(false);
	let cheerTimer: ReturnType<typeof setTimeout> | undefined;
	function celebrate() {
		cheer = true;
		clearTimeout(cheerTimer);
		cheerTimer = setTimeout(() => (cheer = false), 1800);
	}
	const mood = $derived(busy ? 'thinking' : cheer ? 'happy' : 'idle');
	let error = $state<string | null>(null);
	/** Decisions not yet reported to the assistant. */
	let applied: string[] = [];
	let skipped: string[] = [];

	const examples = [
		{ icon: 'clock', text: 'When am I free for two hours this week?' },
		{ icon: 'move', text: 'Move my Friday meetings to next week' },
		{ icon: 'list', text: 'What do I have on tomorrow?' },
		{ icon: 'check', text: 'Plan time for my overdue tasks' }
	] as const;

	$effect(() => {
		if (!dialog) return;
		if (open && !dialog.open) {
			dialog.showModal();
			tick().then(() => {
				input?.focus();
				input?.select();
				scrollDown();
			});
		}
		if (!open && dialog.open) dialog.close();
	});

	function reset() {
		conversation = undefined;
		turns = [];
		status = {};
		applied = [];
		skipped = [];
		error = null;
		input?.focus();
	}

	async function scrollDown() {
		await tick();
		log?.scrollTo({ top: log.scrollHeight, behavior: 'smooth' });
	}

	/** Grow the box with its text, up to a few lines. */
	function fit() {
		if (!input) return;
		input.style.height = 'auto';
		input.style.height = `${Math.min(input.scrollHeight, 160)}px`;
	}

	async function send(e?: Event) {
		e?.preventDefault();
		const text = message.trim();
		if (!text || busy) return;
		busy = true;
		error = null;
		turns.push({ role: 'user', text, actions: [] });
		message = '';
		tick().then(fit);
		scrollDown();
		const report = { applied: [...applied], skipped: [...skipped] };
		try {
			const r = await api.ai.chat({ conversation, message: text, ...report });
			conversation = r.conversation;
			applied = applied.filter((id) => !report.applied.includes(id));
			skipped = skipped.filter((id) => !report.skipped.includes(id));
			for (const a of r.actions) status[a.id] = { state: 'pending' };
			turns.push({ role: 'assistant', text: r.reply, actions: r.actions });
			celebrate();
		} catch (err) {
			error = describe(err, 'The assistant could not answer');
			// Put the message back so it can be sent again.
			turns.pop();
			message = text;
			tick().then(fit);
			if (err instanceof ApiError && err.status === 400 && /expired/.test(err.message)) {
				conversation = undefined;
				error = 'That conversation expired, so this starts a new one. Send again.';
			}
		}
		busy = false;
		scrollDown();
		tick().then(() => input?.focus());
	}

	async function apply(a: AiAction) {
		const s = status[a.id]?.state;
		if (s !== 'pending' && s !== 'failed') return;
		status[a.id] = { state: 'busy' };
		try {
			const r = await applyAction(a);
			status[a.id] = { state: 'applied' };
			celebrate();
			applied.push(a.id);
			// Later proposals for the same item need its new ETag (and place, if it moved).
			if (r && 'resource' in r) {
				for (const t of turns)
					for (const b of t.actions)
						if (b !== a && b.resource && b.calendar === a.calendar && b.resource === a.resource) {
							b.etag = r.etag;
							b.calendar = r.calendar;
						}
			}
			onchanged();
		} catch (err) {
			const conflict = err instanceof ApiError && err.status === 409;
			status[a.id] = {
				state: 'failed',
				error: conflict ? 'This changed since the assistant looked at it. Ask again.' : describe(err, 'Could not apply')
			};
			if (conflict) onchanged();
		}
	}

	function skip(a: AiAction) {
		status[a.id] = { state: 'skipped' };
		skipped.push(a.id);
	}

	async function applyAll(t: Turn) {
		for (const a of t.actions) if (status[a.id]?.state === 'pending') await apply(a);
	}

	const pendingIn = (t: Turn) => t.actions.filter((a) => status[a.id]?.state === 'pending').length;
	const doneIn = (t: Turn) => t.actions.filter((a) => status[a.id]?.state === 'applied').length;

	const kinds: Record<AiAction['kind'], { label: string; icon: 'plus' | 'edit' | 'trash' | 'check'; tone: string }> = {
		create_event: { label: 'New event', icon: 'plus', tone: 'create' },
		update_event: { label: 'Change event', icon: 'edit', tone: 'update' },
		delete_event: { label: 'Delete event', icon: 'trash', tone: 'delete' },
		create_todo: { label: 'New task', icon: 'plus', tone: 'create' },
		update_todo: { label: 'Change task', icon: 'edit', tone: 'update' },
		complete_todo: { label: 'Mark done', icon: 'check', tone: 'done' },
		delete_todo: { label: 'Delete task', icon: 'trash', tone: 'delete' }
	};

	/** The reply as paragraphs and "- " lists. */
	function blocks(text: string): ({ kind: 'p'; text: string } | { kind: 'ul'; items: string[] })[] {
		const out: ({ kind: 'p'; text: string } | { kind: 'ul'; items: string[] })[] = [];
		for (const line of text.split('\n')) {
			const item = /^\s*(?:[-•*]|\d+[.)])\s+(.*)$/.exec(line);
			const last = out.at(-1);
			if (item) {
				if (last?.kind === 'ul') last.items.push(item[1]);
				else out.push({ kind: 'ul', items: [item[1]] });
			} else if (!line.trim()) {
				out.push({ kind: 'p', text: '' });
			} else if (last?.kind === 'p' && last.text) {
				last.text += `\n${line}`;
			} else {
				out.push({ kind: 'p', text: line });
			}
		}
		return out.filter((b) => b.kind === 'ul' || b.text);
	}

	/** A click on the backdrop (outside the card) closes it. */
	function onbackdrop(e: MouseEvent) {
		if (e.target === dialog) open = false;
	}
</script>

{#snippet icon(name: string)}
	<svg viewBox="0 0 16 16" aria-hidden="true">
		{#if name === 'plus'}<path d="M8 3v10M3 8h10" />
		{:else if name === 'edit'}<path d="M10.5 2.5l3 3L6 13H3v-3z" />
		{:else if name === 'trash'}<path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.6 8.5h5.8l.6-8.5" />
		{:else if name === 'check'}<path d="m3 8.5 3 3 7-7" />
		{:else if name === 'clock'}<circle cx="8" cy="8" r="5.5" /><path d="M8 5v3l2 1.3" />
		{:else if name === 'move'}<path d="M2.5 8h11M10 4.5 13.5 8 10 11.5" />
		{:else if name === 'list'}<path d="M5.5 4.5h8M5.5 8h8M5.5 11.5h8M2.5 4.5h.01M2.5 8h.01M2.5 11.5h.01" />
		{:else if name === 'send'}<path d="M8 13V3M3.5 7.5 8 3l4.5 4.5" />
		{:else if name === 'new'}<path d="M8 3.5v9M3.5 8h9" />
		{/if}
	</svg>
{/snippet}

<button
	type="button"
	class="launcher"
	title="Ask Mochi (⌘K or /)"
	aria-label="Open Mochi, the assistant"
	onclick={() => (open = true)}
>
	<Mochi size={58} {mood} />
</button>

<dialog bind:this={dialog} class="spot" onclose={() => (open = false)} onclick={onbackdrop} aria-label="Assistant">
	{#if open}
		<form onsubmit={send}>
			<div class="composer">
				<span class="spark"><Mochi size={44} {mood} /></span>
				<textarea
					bind:this={input}
					bind:value={message}
					rows="1"
					maxlength="4000"
					placeholder="Ask Mochi anything…"
					aria-label="Ask Mochi"
					oninput={fit}
					onkeydown={(e) => {
						if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) send(e);
					}}
				></textarea>
				{#if turns.length}
					<button type="button" class="new" title="Start a new conversation" onclick={reset} disabled={busy}>
						New chat
					</button>
				{/if}
				{#if message.trim()}
					<button type="submit" class="send" aria-label="Send" disabled={busy}>
						{@render icon('send')}
					</button>
				{:else}
					<kbd title="Close">esc</kbd>
				{/if}
			</div>
		</form>

		{#if !turns.length && !busy && !error}
			<div class="examples" aria-label="Suggestions">
				{#each examples as ex (ex.text)}
					<button
						type="button"
						class="example"
						onclick={() => {
							message = ex.text;
							send();
						}}
					>
						<span class="ex-icon">{@render icon(ex.icon)}</span>
						{ex.text}
					</button>
				{/each}
			</div>
		{/if}

		{#if turns.length || busy || error}
		<div class="log" bind:this={log}>
			{#each turns as t, k (k)}
				{#if t.role === 'user'}
					<div class="msg user"><p>{t.text}</p></div>
				{:else}
					<div class="msg assistant">
						{#each blocks(t.text) as b, j (j)}
							{#if b.kind === 'p'}
								<p>{b.text}</p>
							{:else}
								<ul>
									{#each b.items as item, i (i)}<li>{item}</li>{/each}
								</ul>
							{/if}
						{/each}

						{#if t.actions.length}
							<section class="changes" aria-label="Proposed changes">
								<div class="changes-head">
									<span>
										{t.actions.length === 1 ? 'Proposed change' : `${t.actions.length} proposed changes`}
										{#if doneIn(t)}<span class="count">· {doneIn(t)} applied</span>{/if}
									</span>
									{#if pendingIn(t) > 1}
										<button type="button" class="primary small" onclick={() => applyAll(t)}>
											Apply all {pendingIn(t)}
										</button>
									{/if}
								</div>
								{#each t.actions as a (a.id)}
									{@const s = status[a.id] ?? { state: 'pending' }}
									{@const kind = kinds[a.kind]}
									<article class="card {kind.tone} {s.state}" style:--cal={colorOf(a.calendar)}>
										<span class="kind-icon">{@render icon(s.state === 'applied' ? 'check' : kind.icon)}</span>
										<div class="card-body">
											<span class="kind">{kind.label}</span>
											<strong class="card-title">{a.title}</strong>
											{#if a.when}<span class="when">{a.when}</span>{/if}
											{#if a.changes.length && s.state !== 'applied'}
												<ul class="diff">
													{#each a.changes as c, i (i)}<li>{c}</li>{/each}
												</ul>
											{/if}
											{#if s.error}<span class="err" role="alert">{s.error}</span>{/if}
											<div class="card-foot">
												<span class="cal"><span class="dot"></span>{a.calendar_name}</span>
												{#if s.state === 'pending' || s.state === 'failed'}
													<button type="button" class="ghost small" onclick={() => skip(a)}>Skip</button>
													<button
														type="button"
														class="small"
														class:primary={kind.tone !== 'delete'}
														class:danger={kind.tone === 'delete'}
														onclick={() => apply(a)}
													>
														{s.state === 'failed' ? 'Retry' : kind.tone === 'delete' ? 'Delete' : 'Apply'}
													</button>
												{:else if s.state === 'busy'}
													<span class="state">Applying…</span>
												{:else if s.state === 'applied'}
													<span class="state ok">Applied</span>
												{:else}
													<span class="state">Skipped</span>
												{/if}
											</div>
										</div>
									</article>
								{/each}
							</section>
						{/if}
					</div>
				{/if}
			{/each}

			{#if busy}
				<div class="msg assistant thinking" aria-live="polite">
					<span class="dots"><span></span><span></span><span></span></span>
					Mochi is peeking at your calendar…
				</div>
			{/if}

			{#if error}
				<div class="msg failed" role="alert">
					<p>{error}</p>
					<button type="button" class="ghost small" onclick={() => send()} disabled={busy || !message.trim()}>
						Send again
					</button>
				</div>
			{/if}
		</div>
		{/if}
	{/if}
</dialog>

<style>
	/* Spotlight: a bar near the top centre of a dimmed page; the conversation grows downward from it. */
	dialog.spot {
		inset: 0;
		margin: 14vh auto 0;
		padding: 0;
		width: min(40rem, calc(100vw - 2rem));
		height: fit-content;
		max-height: calc(100dvh - 14vh - 1.5rem);
		border: 1px solid var(--border);
		border-radius: 22px;
		background: var(--surface);
		color: var(--text);
		box-shadow: 0 40px 100px -24px rgb(0 0 0 / 0.55);
		overflow: hidden;
	}
	dialog.spot[open] {
		display: flex;
		flex-direction: column;
		animation: drop 0.18s cubic-bezier(0.2, 0.9, 0.3, 1.1);
	}
	dialog.spot::backdrop {
		background: rgb(20 18 14 / 0.3);
		backdrop-filter: blur(6px);
	}
	@keyframes drop {
		from {
			opacity: 0;
			transform: translateY(-8px) scale(0.98);
		}
	}
	svg {
		width: 1rem;
		height: 1rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
	}

	/* The round button in the bottom-right corner. */
	.launcher {
		position: fixed;
		right: 1rem;
		bottom: 1rem;
		z-index: 30;
		width: 4.25rem;
		height: 4.25rem;
		border-radius: 38%;
		border: none;
		cursor: pointer;
		display: grid;
		place-items: end center;
		overflow: hidden;
		padding: 0;
		background:
			radial-gradient(circle at 30% 20%, rgb(255 255 255 / 0.18), transparent 45%),
			#141210;
		box-shadow:
			inset 0 0 0 2px rgb(255 255 255 / 0.08),
			0 12px 26px -10px rgb(0 0 0 / 0.6);
		transition: transform 0.18s cubic-bezier(0.2, 0.9, 0.3, 1.3);
	}
	.launcher:hover {
		transform: scale(1.06);
	}

	/* ---- conversation ---- */
	/* Grows with the chat, up to what fits below the bar. */
	.log {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		padding: 1.1rem 1.25rem 1.25rem;
		border-top: 1px solid var(--border);
		display: flex;
		flex-direction: column;
		gap: 1rem;
		scrollbar-width: thin;
	}
	.examples {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 0.5rem;
		padding: 0.85rem 1rem 1rem;
		border-top: 1px solid var(--border);
	}
	.example {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 0.45rem;
		text-align: left;
		padding: 0.7rem 0.75rem;
		border-radius: 12px;
		border: 1px solid var(--border);
		background: var(--surface-2);
		color: var(--text);
		font-size: 0.84rem;
		line-height: 1.35;
		cursor: pointer;
		transition:
			border-color 0.15s,
			transform 0.15s;
	}
	.example:hover {
		border-color: color-mix(in srgb, var(--accent) 50%, var(--border));
		transform: translateY(-1px);
	}
	.ex-icon {
		color: var(--accent);
		display: grid;
	}

	.msg {
		display: flex;
		flex-direction: column;
		gap: 0.45rem;
		line-height: 1.5;
		font-size: 0.93rem;
		animation: rise 0.2s ease-out;
	}
	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(4px);
		}
	}
	.msg p {
		margin: 0;
		white-space: pre-wrap;
	}
	.msg ul {
		margin: 0;
		padding-left: 1.1rem;
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
	}
	.msg.user {
		align-self: flex-end;
		max-width: 85%;
		padding: 0.55rem 0.85rem;
		border-radius: 16px 16px 4px 16px;
		background: var(--accent);
		color: var(--accent-ink);
	}
	.msg.assistant {
		align-self: stretch;
		padding-left: 0.85rem;
		border-left: 2px solid color-mix(in srgb, var(--accent) 35%, transparent);
	}
	.thinking {
		flex-direction: row;
		align-items: center;
		gap: 0.6rem;
		color: var(--muted);
		font-size: 0.85rem;
	}
	.dots {
		display: inline-flex;
		gap: 0.25rem;
	}
	.dots span {
		width: 5px;
		height: 5px;
		border-radius: 50%;
		background: var(--accent);
		animation: bounce 1s ease-in-out infinite;
	}
	.dots span:nth-child(2) {
		animation-delay: 0.15s;
	}
	.dots span:nth-child(3) {
		animation-delay: 0.3s;
	}
	@keyframes bounce {
		50% {
			transform: translateY(-4px);
			opacity: 0.4;
		}
	}
	.msg.failed {
		align-items: flex-start;
		padding: 0.6rem 0.8rem;
		border-radius: 12px;
		color: var(--danger);
		background: color-mix(in srgb, var(--danger) 8%, var(--surface));
		border: 1px solid color-mix(in srgb, var(--danger) 25%, transparent);
		font-size: 0.85rem;
	}

	/* ---- proposed changes ---- */
	.changes {
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
		margin-top: 0.25rem;
	}
	.changes-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 0.5rem;
		font-size: 0.7rem;
		font-weight: 600;
		letter-spacing: 0.07em;
		text-transform: uppercase;
		color: var(--muted);
		min-height: 1.75rem;
	}
	.count {
		color: var(--accent);
		text-transform: none;
		letter-spacing: 0;
		font-weight: 500;
		font-size: 0.78rem;
	}
	.card {
		--tone: var(--accent);
		display: flex;
		gap: 0.7rem;
		padding: 0.7rem 0.75rem;
		border-radius: 14px;
		border: 1px solid var(--border);
		background: var(--surface);
		box-shadow: 0 1px 2px rgb(0 0 0 / 0.04);
		transition:
			opacity 0.2s,
			background 0.2s;
	}
	.card.update {
		--tone: #3e7bfa;
	}
	.card.done {
		--tone: #30a46c;
	}
	.card.delete {
		--tone: var(--danger);
	}
	.card.applied {
		--tone: #30a46c;
		background: color-mix(in srgb, #30a46c 6%, var(--surface));
	}
	.card.skipped {
		opacity: 0.55;
	}
	.card.skipped .card-title {
		text-decoration: line-through;
	}
	.card.failed {
		border-color: color-mix(in srgb, var(--danger) 40%, var(--border));
	}
	.kind-icon {
		width: 1.9rem;
		height: 1.9rem;
		flex: none;
		border-radius: 50%;
		display: grid;
		place-items: center;
		color: var(--tone);
		background: color-mix(in srgb, var(--tone) 13%, var(--surface));
	}
	.card-body {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 0.1rem;
	}
	.kind {
		font-size: 0.66rem;
		font-weight: 600;
		letter-spacing: 0.07em;
		text-transform: uppercase;
		color: var(--tone);
	}
	.card-title {
		font-size: 0.95rem;
		overflow-wrap: anywhere;
	}
	.when {
		font-size: 0.8rem;
		color: var(--muted);
		font-variant-numeric: tabular-nums;
	}
	.diff {
		list-style: none;
		margin: 0.3rem 0 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 0.15rem;
		font-size: 0.84rem;
	}
	.diff li::before {
		content: '→ ';
		color: var(--tone);
	}
	.err {
		font-size: 0.8rem;
		color: var(--danger);
		margin-top: 0.2rem;
	}
	.card-foot {
		display: flex;
		align-items: center;
		gap: 0.4rem;
		margin-top: 0.5rem;
	}
	.cal {
		flex: 1;
		min-width: 0;
		display: inline-flex;
		align-items: center;
		gap: 0.35rem;
		font-size: 0.75rem;
		color: var(--muted);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.dot {
		width: 0.55rem;
		height: 0.55rem;
		flex: none;
		border-radius: 50%;
		background: var(--cal);
	}
	.state {
		font-size: 0.8rem;
		color: var(--muted);
	}
	.state.ok {
		color: #30a46c;
		font-weight: 600;
	}

	/* ---- composer ---- */
	form {
		flex: none;
	}
	.composer {
		display: flex;
		align-items: center;
		gap: 0.75rem;
		padding: 0.85rem 1rem 0.85rem 1.25rem;
	}
	.spark {
		flex: none;
		display: grid;
	}

	textarea {
		flex: 1;
		font: inherit;
		font-size: 1.2rem;
		line-height: 1.4;
		color: var(--text);
		background: none;
		border: none;
		outline: none;
		padding: 0.2rem 0;
		resize: none;
		max-height: 160px;
	}
	kbd {
		flex: none;
		font: inherit;
		font-size: 0.7rem;
		color: var(--muted);
		border: 1px solid var(--border);
		border-radius: 6px;
		padding: 0.1rem 0.4rem;
	}
	.new {
		flex: none;
		border: 1px solid var(--border);
		background: none;
		color: var(--muted);
		font: inherit;
		font-size: 0.78rem;
		border-radius: 999px;
		padding: 0.2rem 0.65rem;
		cursor: pointer;
	}
	.new:hover:not(:disabled) {
		background: var(--hover);
		color: var(--text);
	}
	.new:disabled {
		opacity: 0.5;
		cursor: default;
	}
	textarea::placeholder {
		color: var(--faint);
	}
	.send {
		width: 2.1rem;
		height: 2.1rem;
		flex: none;
		padding: 0;
		border-radius: 50%;
		display: grid;
		place-items: center;
		background: var(--accent);
		color: var(--accent-ink);
		border: none;
		cursor: pointer;
		transition: opacity 0.15s;
	}
	.send:disabled {
		opacity: 0.35;
		cursor: default;
	}
	/* ---- buttons ---- */
	button.small {
		border-radius: 999px;
		padding: 0.28rem 0.8rem;
		font-size: 0.8rem;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
		color: var(--text);
		background: none;
	}
	button.small:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.primary {
		background: var(--accent) !important;
		color: var(--accent-ink) !important;
	}
	.danger {
		background: var(--danger) !important;
		color: white !important;
	}
	.ghost {
		border-color: var(--border) !important;
	}
	.ghost:hover:not(:disabled) {
		background: var(--hover);
	}

	@media (max-width: 520px) {
		dialog.spot {
			margin-top: 4vh;
			width: calc(100vw - 1rem);
			max-height: calc(100dvh - 4vh - 1rem);
		}
		textarea {
			font-size: 1.05rem;
		}
		.examples {
			grid-template-columns: 1fr;
		}
	}
</style>
