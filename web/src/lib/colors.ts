import type { CalendarInfo } from './types.ts';

const fallback = ['#3b82f6', '#22c55e', '#f97316', '#a855f7', '#ef4444', '#14b8a6', '#eab308', '#ec4899'];

/** A calendar's own colour, or a stable fallback based on its position. */
export function calendarColor(cal: CalendarInfo | undefined, index: number): string {
	return cal?.color ?? fallback[index % fallback.length];
}

/** Black or white text, whichever reads better on `hex`. */
export function textOn(hex: string): string {
	const n = parseInt(hex.slice(1), 16);
	const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255];
	return 0.299 * r + 0.587 * g + 0.114 * b > 160 ? '#111' : '#fff';
}
