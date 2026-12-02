// The user's calendars and task lists: which are shown, their colours, and
// where new items go by default.

import { SvelteSet } from 'svelte/reactivity';

import { api } from './api.ts';
import { calendarColor } from './colors.ts';
import { KEYS, load, save, type StorageKey } from './storage.ts';
import type { CalendarInfo } from './types.ts';

export class Calendars {
	all = $state<CalendarInfo[]>([]);
	/** Ids the user has hidden. */
	readonly hidden = new SvelteSet<string>(load<string[]>(KEYS.hiddenCalendars, []));

	readonly events = $derived(this.all.filter((c) => c.components.includes('event')));
	/** Task lists that aren't also event calendars (those are listed with the calendars). */
	readonly taskOnly = $derived(this.all.filter((c) => !c.components.includes('event')));
	readonly tasks = $derived(this.all.filter((c) => c.components.includes('todo')));

	/** The list quick-add uses: the last one used, if it's still visible. */
	readonly defaultTaskList = $derived.by(() => lastUsed(this.tasks, KEYS.lastTaskList, this.isVisible));

	// Arrow functions, so they can be handed to components as they are.
	readonly isVisible = (id: string) => !this.hidden.has(id);
	readonly colorOf = (id: string) => {
		const i = this.all.findIndex((c) => c.id === id);
		return calendarColor(this.all[i], Math.max(i, 0));
	};
	readonly nameOf = (id: string) => this.all.find((c) => c.id === id)?.name ?? id;

	visibleEvents = () => this.events.map((c) => c.id).filter(this.isVisible);
	visibleTasks = () => this.tasks.map((c) => c.id).filter(this.isVisible);

	/** The calendar new events go into: the last one used, if it's still visible. */
	defaultCalendar = () => lastUsed(this.events, KEYS.lastCalendar, this.isVisible);

	/** Fetch the list; throws if the server can't be reached. */
	async load() {
		this.all = (await api.calendars()).map((c) => ({ ...c, name: displayName(c.name) }));
	}

	/** Show or hide a calendar; returns it, so the caller can reload what it holds. */
	toggle(id: string): CalendarInfo | undefined {
		if (this.hidden.has(id)) this.hidden.delete(id);
		else this.hidden.add(id);
		save(KEYS.hiddenCalendars, [...this.hidden]);
		return this.all.find((c) => c.id === id);
	}
}

function lastUsed(lists: CalendarInfo[], key: StorageKey, isVisible: (id: string) => boolean): string | undefined {
	const visible = lists.filter((c) => isVisible(c.id));
	const last = load<string | null>(key, null);
	return (visible.find((c) => c.id === last) ?? visible[0] ?? lists[0])?.id;
}

/** Some clients leave a raw collection id as the name ("DEFAULT_TASK_CALENDAR_NAME"); make it readable. */
export function displayName(name: string): string {
	if (!/^[A-Z0-9_]+$/.test(name) || !name.includes('_')) return name;
	const words = name
		.toLowerCase()
		.split('_')
		.filter((w) => w && w !== 'default' && w !== 'name' && w !== 'calendar');
	const text = words.join(' ') || 'calendar';
	if (text === 'task') return 'Tasks';
	return text[0].toUpperCase() + text.slice(1);
}
