<script lang="ts">
	import { tick } from 'svelte';

	import { ApiError, api, applyAction } from '#lib/api.ts';
	import { describe } from '#lib/actions.ts';
	import type { AiAction } from '#lib/types.ts';

	interface Props {
		open: boolean;
		colorOf: (id: string) => string;
		/** The corner button was pressed while the panel is closed. */
		ontoggle: () => void;
		onclose: () => void;
		/** Something was applied: reload what's on screen. */
		onchanged: () => void;
	}
	let { open, colorOf, ontoggle, onclose, onchanged }: Props = $props();

	interface Turn {
		role: 'user' | 'assistant';
		text: string;
		actions: AiAction[];
	}
	type Status = { state: 'pending' | 'busy' | 'applied' | 'skipped' | 'failed'; error?: string };

	let dialog: HTMLDialogElement | undefined = $state();
	let log: HTMLElement | undefined = $state();
	let input: HTMLTextAreaElement | undefined = $state();
	let conversation = $state<string | undefined>();
	let turns = $state<Turn[]>([]);
	let status = $state<Record<string, Status>>({});
	let message = $state('');
	let busy = $state(false);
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
			dialog.show();
			tick().then(() => input?.focus());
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

	function onkeydown(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.preventDefault();
			dialog?.close();
		}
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
		{:else if name === 'close'}<path d="m4 4 8 8M12 4l-8 8" />
		{/if}
	</svg>
{/snippet}

<button
	type="button"
	class="launcher"
	class:open
	title={open ? 'Close the assistant (/)' : 'Assistant (/)'}
	aria-label={open ? 'Close the assistant' : 'Open the assistant'}
	aria-expanded={open}
	onclick={() => (open ? dialog?.close() : ontoggle())}
>
	{#if open}{@render icon('close')}{:else}✦{/if}
</button>

<dialog bind:this={dialog} {onclose} {onkeydown} aria-label="Assistant">
	{#if open}
		<header>
			<span class="badge" aria-hidden="true">✦</span>
			<span class="title">Assistant</span>
			{#if turns.length}
				<button type="button" class="icon" title="New conversation" aria-label="New conversation" onclick={reset} disabled={busy}>
					{@render icon('new')}
				</button>
			{/if}
			<button type="button" class="icon" title="Close (Esc)" aria-label="Close" onclick={() => dialog?.close()}>
				{@render icon('close')}
			</button>
		</header>

		<div class="log" bind:this={log}>
			{#if !turns.length}
				<div class="empty">
					<span class="orb" aria-hidden="true">✦</span>
					<h2>What can I help with?</h2>
					<p>Find free time, plan your week, or move things around.</p>
					<div class="examples">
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
				</div>
			{/if}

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
					Checking your calendar…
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

		<form onsubmit={send}>
			<div class="composer">
				<textarea
					bind:this={input}
					bind:value={message}
					rows="1"
					maxlength="4000"
					placeholder="Ask about your calendar…"
					aria-label="Message"
					oninput={fit}
					onkeydown={(e) => {
						if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) send(e);
					}}
				></textarea>
				<button type="submit" class="send" aria-label="Send" disabled={busy || !message.trim()}>
					{@render icon('send')}
				</button>
			</div>
			<span class="hint">Enter to send · Shift+Enter for a new line · / to close</span>
		</form>
	{/if}
</dialog>

<style>
	/* A chat widget in the bottom-right corner, above its launcher button. */
	dialog {
		position: fixed;
		inset: auto 1rem 5.25rem auto;
		margin: 0;
		width: min(25rem, calc(100vw - 2rem));
		height: min(40rem, calc(100dvh - 7rem));
		max-height: none;
		z-index: 40;
		border: 1px solid var(--border);
		border-radius: 20px;
		padding: 0;
		background: var(--surface);
		color: var(--text);
		box-shadow: 0 30px 80px -20px rgb(0 0 0 / 0.45);
		flex-direction: column;
		overflow: hidden;
		transform-origin: bottom right;
	}
	dialog[open] {
		display: flex;
		animation: pop 0.22s cubic-bezier(0.2, 0.9, 0.3, 1.1);
	}
	@keyframes pop {
		from {
			opacity: 0;
			transform: translateY(10px) scale(0.96);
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

	/* ---- header ---- */
	header {
		display: flex;
		align-items: center;
		gap: 0.65rem;
		padding: 0.85rem 0.75rem 0.85rem 1rem;
		border-bottom: 1px solid var(--border);
		background: linear-gradient(160deg, color-mix(in srgb, var(--accent) 10%, var(--surface)), var(--surface));
	}
	.badge {
		width: 2rem;
		height: 2rem;
		flex: none;
		border-radius: 10px;
		display: grid;
		place-items: center;
		color: white;
		font-size: 0.95rem;
		background:
			radial-gradient(circle at 30% 30%, rgb(255 255 255 / 0.45), transparent 50%),
			conic-gradient(from 200deg, var(--accent), #e5484d, #f5a524, var(--accent));
		box-shadow: 0 6px 14px -6px color-mix(in srgb, var(--accent) 80%, transparent);
	}
	.title {
		flex: 1;
		min-width: 0;
		font-family: var(--display);
		font-size: 1.25rem;
		line-height: 1.1;
	}
	.icon {
		border: none;
		background: none;
		color: var(--muted);
		width: 2rem;
		height: 2rem;
		padding: 0;
		border-radius: 999px;
		display: grid;
		place-items: center;
		cursor: pointer;
	}
	.icon:hover:not(:disabled) {
		background: var(--hover);
		color: var(--text);
	}

	/* ---- conversation ---- */
	.log {
		flex: 1;
		overflow-y: auto;
		padding: 1.1rem 1rem 1.25rem;
		display: flex;
		flex-direction: column;
		gap: 1rem;
		scrollbar-width: thin;
	}
	.empty {
		margin: auto 0;
		display: flex;
		flex-direction: column;
		align-items: center;
		text-align: center;
		gap: 0.5rem;
		padding: 0 0.5rem;
	}
	.orb {
		width: 3rem;
		height: 3rem;
		border-radius: 50%;
		display: grid;
		place-items: center;
		font-size: 1.3rem;
		color: var(--accent);
		background: color-mix(in srgb, var(--accent) 12%, var(--surface));
		box-shadow: 0 0 0 8px color-mix(in srgb, var(--accent) 5%, transparent);
		margin-bottom: 0.35rem;
	}
	.empty h2 {
		margin: 0;
		font-family: var(--display);
		font-weight: normal;
		font-size: 1.5rem;
	}
	.empty p {
		margin: 0 0 0.6rem;
		color: var(--muted);
		font-size: 0.88rem;
		line-height: 1.5;
	}
	.examples {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 0.5rem;
		width: 100%;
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
		padding: 0.6rem 0.85rem 0.75rem;
		border-top: 1px solid var(--border);
		display: flex;
		flex-direction: column;
		gap: 0.35rem;
	}
	.composer {
		display: flex;
		align-items: flex-end;
		gap: 0.4rem;
		padding: 0.35rem 0.35rem 0.35rem 0.85rem;
		border-radius: 18px;
		border: 1px solid var(--border);
		background: var(--surface-2);
		transition:
			border-color 0.15s,
			box-shadow 0.15s;
	}
	.composer:focus-within {
		border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
		box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 15%, transparent);
	}
	textarea {
		flex: 1;
		font: inherit;
		font-size: 0.93rem;
		line-height: 1.4;
		color: var(--text);
		background: none;
		border: none;
		outline: none;
		padding: 0.4rem 0;
		resize: none;
		max-height: 160px;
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
	.hint {
		font-size: 0.68rem;
		color: var(--faint);
		text-align: center;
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

	/* Launcher */
	.launcher {
		position: fixed;
		right: 1rem;
		bottom: 1rem;
		z-index: 41;
		width: 3.25rem;
		height: 3.25rem;
		border-radius: 50%;
		border: none;
		cursor: pointer;
		display: grid;
		place-items: center;
		color: white;
		font-size: 1.3rem;
		background:
			radial-gradient(circle at 30% 30%, rgb(255 255 255 / 0.45), transparent 50%),
			conic-gradient(from 200deg, var(--accent), #e5484d, #f5a524, var(--accent));
		box-shadow: 0 10px 24px -8px color-mix(in srgb, var(--accent) 80%, transparent);
		transition: transform 0.18s cubic-bezier(0.2, 0.9, 0.3, 1.3);
	}
	.launcher:hover {
		transform: scale(1.06);
	}
	.launcher.open {
		transform: rotate(90deg);
	}
	.launcher svg {
		width: 1.2rem;
		height: 1.2rem;
		stroke-width: 2;
	}
	@media (max-width: 520px) {
		dialog {
			inset: 0 0 4.75rem 0;
			width: 100vw;
			height: auto;
			border-radius: 0 0 20px 20px;
		}
		.examples {
			grid-template-columns: 1fr;
		}
	}
</style>
