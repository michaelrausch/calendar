<script lang="ts">
	import type { Occurrence } from '#lib/types.ts';
	import { formatSpan } from '#lib/dates.ts';
	import { describeRepeat } from '#lib/repeat.ts';

	interface Props {
		event: Occurrence | null;
		calendarName: (id: string) => string;
		colorOf: (id: string) => string;
		onclose: () => void;
		onedit: (o: Occurrence) => void;
		ondelete: (o: Occurrence) => Promise<void>;
		/** Turn on the public link; resolves once `event` carries its `share_url`. */
		onshare: (o: Occurrence) => Promise<void>;
		onunshare: (o: Occurrence) => Promise<void>;
	}
	let { event, calendarName, colorOf, onclose, onedit, ondelete, onshare, onunshare }: Props = $props();

	let dialog: HTMLDialogElement | undefined = $state();
	let confirmDelete = $state(false);
	let deleting = $state(false);
	let sharing = $state(false);
	let copied = $state(false);

	$effect(() => {
		void event?.id;
		confirmDelete = false;
		deleting = false;
		copied = false;
	});

	const shareLink = $derived(event?.share_url ? new URL(event.share_url, window.location.origin).href : null);
	/** "cal.example.com/e/…/12fdb7bd": enough to recognise, without the long ids. */
	const shortLink = $derived.by(() => {
		if (!shareLink) return '';
		const u = new URL(shareLink);
		const token = u.pathname.split('/').pop() ?? '';
		return `${u.host}/e/…/${token.slice(0, 8)}`;
	});

	async function copy(link: string) {
		try {
			await navigator.clipboard.writeText(link);
			copied = true;
			setTimeout(() => (copied = false), 1800);
		} catch {
			/* clipboard blocked: the link is still visible to select */
		}
	}

	async function share() {
		if (!event || sharing) return;
		sharing = true;
		try {
			await onshare(event);
		} finally {
			sharing = false;
		}
	}

	// Copy the link as soon as it exists after pressing Share.
	let copyNext = false;
	$effect(() => {
		if (shareLink && copyNext) {
			copyNext = false;
			copy(shareLink);
		}
	});

	async function unshare() {
		if (!event || sharing) return;
		sharing = true;
		try {
			await onunshare(event);
		} finally {
			sharing = false;
		}
	}

	async function remove() {
		if (!event) return;
		if (!confirmDelete) {
			confirmDelete = true;
			return;
		}
		deleting = true;
		try {
			await ondelete(event);
		} finally {
			deleting = false;
			confirmDelete = false;
		}
	}

	function onkeydown(e: KeyboardEvent) {
		if (event && e.key === 'e' && !(e.target as HTMLElement).closest('input, textarea')) {
			e.preventDefault();
			onedit(event);
		}
	}

	$effect(() => {
		if (!dialog) return;
		if (event && !dialog.open) dialog.showModal();
		if (!event && dialog.open) dialog.close();
	});

	/** Plain-text links only: anything that looks like a URL becomes clickable. */
	function linkify(text: string): { text: string; href?: string }[] {
		return text
			.split(/(https?:\/\/[^\s<>"]+)/g)
			.filter(Boolean)
			.map((part) => (/^https?:\/\//.test(part) ? { text: part, href: part } : { text: part }));
	}
</script>

<dialog
	bind:this={dialog}
	onclose={onclose}
	onclick={(e) => e.target === dialog && dialog?.close()}
	{onkeydown}
	aria-labelledby="event-title"
>
	{#if event}
		<article style:--cal={colorOf(event.calendar)}>
			<header>
				<span class="swatch" style:background={colorOf(event.calendar)}></span>
				<h2 id="event-title" class:cancelled={event.status === 'CANCELLED'}>
					{event.title || '(no title)'}
				</h2>
				<button type="button" class="close" aria-label="Close" onclick={() => dialog?.close()}>×</button>
			</header>
			<dl>
				<dt>When</dt>
				<dd>
					{formatSpan(event.start, event.end, event.all_day)}
					{#if event.recurring}<span class="badge" title="Part of a repeating series">↻ {event.repeat ? describeRepeat(event.repeat) : 'Repeats'}</span>{/if}
					{#if !event.busy}<span class="badge" title="Doesn't block the time">Free</span>{/if}
				</dd>
				{#if event.location}
					<dt>Where</dt>
					<dd>
						{#each linkify(event.location) as p, i (i)}{#if p.href}<a href={p.href} target="_blank" rel="noreferrer noopener">{p.text}</a>{:else}{p.text}{/if}{/each}
					</dd>
				{/if}
				<dt>Calendar</dt>
				<dd>{calendarName(event.calendar)}</dd>
				{#if event.status && event.status !== 'CONFIRMED'}
					<dt>Status</dt>
					<dd>{event.status.toLowerCase()}</dd>
				{/if}
			</dl>
			{#if event.description}
				<p class="desc">
					{#each linkify(event.description) as p, i (i)}{#if p.href}<a href={p.href} target="_blank" rel="noreferrer noopener">{p.text}</a>{:else}{p.text}{/if}{/each}
				</p>
			{/if}
			{#if shareLink}
				<section class="share" aria-label="Share link">
					<span class="share-ic" aria-hidden="true">
						<svg viewBox="0 0 16 16"
							><path d="M6.6 9.4a2.8 2.8 0 0 0 4 0l2.3-2.3a2.8 2.8 0 0 0-4-4l-.8.8" /><path
								d="M9.4 6.6a2.8 2.8 0 0 0-4 0L3.1 8.9a2.8 2.8 0 0 0 4 4l.8-.8"
							/></svg
						>
					</span>
					<div class="share-body">
						<p class="share-title">Shared publicly</p>
						<p class="share-url" title={shareLink}>{shortLink}</p>
						<p class="share-links">
							<a href={shareLink} target="_blank" rel="noopener">Preview ↗</a>
							<span aria-hidden="true">·</span>
							<button type="button" onclick={unshare} disabled={sharing}>Stop sharing</button>
						</p>
					</div>
					<button type="button" class="copy" class:done={copied} onclick={() => copy(shareLink)}>
						{#if copied}
							<svg viewBox="0 0 16 16" aria-hidden="true"><path d="m3.5 8.5 3 3 6-7" /></svg>Copied
						{:else}
							<svg viewBox="0 0 16 16" aria-hidden="true"
								><rect x="5.5" y="5.5" width="8" height="8" rx="2" /><path
									d="M10.5 3.5v-.5a1.5 1.5 0 0 0-1.5-1.5H4a1.5 1.5 0 0 0-1.5 1.5v5A1.5 1.5 0 0 0 4 10h.5"
								/></svg
							>Copy link
						{/if}
					</button>
				</section>
			{/if}
			<footer>
				<button type="button" class="danger" class:armed={confirmDelete} onclick={remove} disabled={deleting}>
					{confirmDelete ? (event.recurring ? 'Delete every occurrence?' : 'Really delete?') : 'Delete'}
				</button>
				<span class="spacer"></span>
				{#if !shareLink}
					<button
						type="button"
						class="ghost"
						disabled={sharing}
						onclick={() => {
							copyNext = true;
							share();
						}}
						title="Make a link anyone can open to add this event to their calendar"
					>
						<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 10V2M5 5l3-3 3 3M3 9v3.5A1.5 1.5 0 0 0 4.5 14h7a1.5 1.5 0 0 0 1.5-1.5V9" /></svg>
						{sharing ? 'Sharing…' : 'Share'}
					</button>
				{/if}
				<button type="button" class="primary" onclick={() => event && onedit(event)} title="Edit (E)">
					Edit
				</button>
			</footer>
		</article>
	{/if}
</dialog>

<style>
	footer {
		display: flex;
		align-items: center;
		gap: 0.5rem;
		margin-top: 1.25rem;
	}
	.spacer {
		flex: 1;
	}
	footer button {
		border-radius: 999px;
		padding: 0.45rem 1.1rem;
		font-weight: 500;
		cursor: pointer;
		border: 1px solid transparent;
		transition: background 0.15s;
	}
	.primary {
		background: var(--cal);
		color: white;
		box-shadow: 0 6px 16px -8px var(--cal);
	}
	.primary:hover {
		filter: brightness(1.08);
	}
	.ghost {
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		background: var(--surface-2);
		border-color: var(--border);
	}
	.ghost:hover {
		background: color-mix(in srgb, var(--cal) 10%, var(--surface-2));
	}
	.ghost svg,
	.share svg {
		width: 0.95rem;
		height: 0.95rem;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
		flex: none;
	}
	.share {
		display: flex;
		align-items: center;
		gap: 0.8rem;
		margin-top: 1.1rem;
		padding: 0.75rem 0.75rem 0.75rem 0.8rem;
		border-radius: 16px;
		background: color-mix(in srgb, var(--cal) 7%, var(--surface-2));
		border: 1px solid color-mix(in srgb, var(--cal) 16%, var(--border));
		animation: pop 0.22s ease-out;
	}
	.share-ic {
		flex: none;
		width: 2.2rem;
		height: 2.2rem;
		border-radius: 50%;
		display: grid;
		place-items: center;
		background: color-mix(in srgb, var(--cal) 18%, transparent);
		color: color-mix(in srgb, var(--cal) 55%, var(--text));
	}
	.share-body {
		flex: 1;
		min-width: 0;
	}
	.share-body p:not(.share-links) {
		margin: 0;
	}
	.share-title {
		font-weight: 600;
		font-size: 0.88rem;
	}
	.share-url {
		font-size: 0.78rem;
		color: var(--muted);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
	}
	.share-links {
		display: flex;
		gap: 0.35rem;
		margin: 0.15rem 0 0;
		font-size: 0.75rem;
		color: var(--faint);
	}
	.share-links a,
	.share-links button {
		padding: 0;
		border: none;
		background: none;
		font: inherit;
		color: var(--muted);
		text-decoration: none;
		cursor: pointer;
	}
	.share-links a:hover {
		color: var(--text);
	}
	.share-links button:hover {
		color: var(--danger);
	}
	.copy {
		flex: none;
		display: inline-flex;
		align-items: center;
		gap: 0.4rem;
		padding: 0.5rem 0.95rem;
		border: none;
		border-radius: 999px;
		cursor: pointer;
		font-weight: 600;
		font-size: 0.82rem;
		background: var(--cal);
		color: white;
		box-shadow: 0 8px 18px -10px var(--cal);
	}
	.copy:hover {
		filter: brightness(1.08);
	}
	.copy.done {
		background: color-mix(in srgb, #22a06b 85%, var(--surface));
		box-shadow: none;
	}
	.copy:focus {
		outline: none;
	}
	.copy:focus-visible {
		outline: 2px solid var(--cal);
		outline-offset: 2px;
	}
	.danger {
		background: none;
		color: var(--danger);
		padding-inline: 0.6rem;
	}
	.danger:hover,
	.danger.armed {
		background: color-mix(in srgb, var(--danger) 12%, transparent);
	}
	dialog {
		border: 1px solid var(--border);
		border-radius: 20px;
		padding: 0;
		width: min(30rem, calc(100vw - 1rem));
		max-height: calc(100dvh - 1rem);
		background: var(--surface);
		color: var(--text);
		box-shadow: 0 30px 80px -20px rgb(0 0 0 / 0.45);
		overflow-x: hidden;
		overflow-y: auto;
	}
	dialog[open] {
		animation: pop 0.22s cubic-bezier(0.2, 0.9, 0.3, 1.2);
	}
	@keyframes pop {
		from {
			opacity: 0;
			transform: translateY(8px) scale(0.97);
		}
	}
	dialog::backdrop {
		background: rgb(20 18 14 / 0.35);
		backdrop-filter: blur(3px);
	}
	article {
		padding: 0 1.5rem 1.5rem;
	}
	header {
		display: flex;
		align-items: flex-start;
		gap: 0.75rem;
		margin: 0 -1.5rem;
		padding: 1.4rem 1.5rem 1.1rem;
		background: linear-gradient(
			160deg,
			color-mix(in srgb, var(--cal) 22%, var(--surface)),
			color-mix(in srgb, var(--cal) 6%, var(--surface))
		);
		border-bottom: 1px solid color-mix(in srgb, var(--cal) 20%, var(--border));
	}
	.swatch {
		width: 0.75rem;
		height: 0.75rem;
		border-radius: 50%;
		margin-top: 0.75rem;
		flex: none;
		box-shadow: 0 0 0 4px color-mix(in srgb, var(--cal) 25%, transparent);
	}
	h2 {
		font-family: var(--display);
		font-weight: 400;
		font-size: 1.9rem;
		line-height: 1.1;
		margin: 0;
		flex: 1;
		overflow-wrap: anywhere;
	}
	.cancelled {
		text-decoration: line-through;
	}
	.close {
		border: none;
		background: none;
		color: var(--muted);
		font-size: 1.4rem;
		line-height: 1;
		cursor: pointer;
		padding: 0 0.25rem;
	}
	dl {
		display: grid;
		grid-template-columns: auto 1fr;
		gap: 0.4rem 1rem;
		margin: 1rem 0 0;
		font-size: 0.9rem;
	}
	dt {
		color: var(--muted);
	}
	dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.badge {
		display: inline-block;
		margin-left: 0.4rem;
		font-size: 0.75rem;
		color: var(--muted);
	}
	.desc {
		margin: 1rem 0 0;
		padding-top: 0.75rem;
		border-top: 1px solid var(--border);
		white-space: pre-wrap;
		font-size: 0.9rem;
		overflow-wrap: anywhere;
	}
	a {
		color: var(--accent);
	}
</style>
