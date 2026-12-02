// Single-key shortcuts for the page (listed in the README).

import type { View } from './calendarOptions.ts';
import type { Shortcut } from './types.ts';

export interface KeyTargets {
	/** A dialog is open: shortcuts are off. */
	busy: boolean;
	showToday: boolean;
	/** Quick links on the Today view; keys 1–9 open them. */
	shortcuts: Shortcut[] | undefined;
	prev(): void;
	next(): void;
	gotoToday(): void;
	setView(v: View): void;
	refresh(): void;
	create(): void;
	/** Open or close the assistant (⌘K / Ctrl+K, or `/`), when the AI features are configured. */
	assistant?: () => void;
}

export function handleKey(e: KeyboardEvent, t: KeyTargets): void {
	// ⌘K / Ctrl+K works everywhere, even while typing, like Spotlight.
	if (t.assistant && (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'k') {
		e.preventDefault();
		t.assistant();
		return;
	}
	const target = e.target as HTMLElement;
	if (e.metaKey || e.ctrlKey || e.altKey || t.busy) return;
	if (target.closest('input, textarea, select, [contenteditable]')) return;
	const actions: Record<string, () => void> = {
		ArrowLeft: () => !t.showToday && t.prev(),
		ArrowRight: () => !t.showToday && t.next(),
		t: () => !t.showToday && t.gotoToday(),
		h: () => t.setView('today'),
		d: () => t.setView('timeGridDay'),
		w: () => t.setView('timeGridWeek'),
		m: () => t.setView('dayGridMonth'),
		a: () => t.setView('listWeek'),
		r: () => t.refresh(),
		n: () => t.create(),
		c: () => t.create()
	};
	if (t.assistant) actions['/'] = t.assistant;
	// 1–9 open the Today view's shortcuts.
	const link = t.showToday && /^[1-9]$/.test(e.key) ? t.shortcuts?.[Number(e.key) - 1] : undefined;
	if (link) {
		e.preventDefault();
		window.open(link.url, '_blank', 'noopener,noreferrer');
		return;
	}
	const action = actions[e.key];
	if (action) {
		e.preventDefault();
		action();
	}
}
