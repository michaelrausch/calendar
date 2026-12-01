<script lang="ts">
	import { dismiss, toasts } from '#lib/toasts.svelte.ts';
</script>

<div class="stack" aria-live="polite">
	{#each toasts as t (t.id)}
		<div class="toast {t.kind}" role={t.kind === 'error' ? 'alert' : 'status'}>
			<span class="dot"></span>
			<span class="msg">{t.message}</span>
			{#if t.action}
				<button
					type="button"
					class="action"
					onclick={() => {
						t.action?.run();
						dismiss(t.id);
					}}>{t.action.label}</button
				>
			{/if}
			<button type="button" class="x" aria-label="Dismiss" onclick={() => dismiss(t.id)}>×</button>
		</div>
	{/each}
</div>

<style>
	.stack {
		position: fixed;
		left: 50%;
		bottom: 1.25rem;
		transform: translateX(-50%);
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 0.5rem;
		z-index: 100;
		pointer-events: none;
	}
	.toast {
		pointer-events: auto;
		display: flex;
		align-items: center;
		gap: 0.6rem;
		padding: 0.55rem 0.6rem 0.55rem 0.9rem;
		border-radius: 999px;
		background: var(--text);
		color: var(--surface);
		box-shadow: 0 12px 30px -10px rgb(0 0 0 / 0.45);
		font-size: 0.88rem;
		animation: rise 0.25s cubic-bezier(0.2, 0.9, 0.3, 1.2);
		max-width: min(32rem, calc(100vw - 2rem));
	}
	@keyframes rise {
		from {
			opacity: 0;
			transform: translateY(10px) scale(0.98);
		}
	}
	.dot {
		width: 0.5rem;
		height: 0.5rem;
		border-radius: 50%;
		background: var(--accent);
		flex: none;
	}
	.success .dot {
		background: #30a46c;
	}
	.error .dot {
		background: var(--danger);
	}
	.action {
		border: none;
		background: none;
		color: var(--accent);
		font-weight: 600;
		cursor: pointer;
		padding: 0 0.25rem;
	}
	.x {
		border: none;
		background: none;
		color: inherit;
		opacity: 0.5;
		cursor: pointer;
		font-size: 1.1rem;
		line-height: 1;
		padding: 0 0.3rem;
	}
	.x:hover {
		opacity: 1;
	}
</style>
