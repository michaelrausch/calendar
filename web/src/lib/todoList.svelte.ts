// The tasks in the visible task lists, and how they're shown.

import { api } from './api.ts';
import { KEYS, load, save } from './storage.ts';
import { isOpen } from './todos.ts';
import type { Todo } from './types.ts';

export class TodoList {
	items = $state<Todo[]>([]);
	loading = $state(false);
	/** Also list completed tasks. */
	showCompleted = $state(load(KEYS.showCompleted, false));
	/** Show due tasks as chips on the calendar. */
	onCalendar = $state(load(KEYS.tasksOnCalendar, true));

	readonly openCount = $derived(this.items.filter(isOpen).length);

	#lists: () => string[];

	/** `lists`: the ids of the task lists to load. */
	constructor(lists: () => string[]) {
		this.#lists = lists;
	}

	/** Reload from the server; throws if that fails. */
	async load() {
		const ids = this.#lists();
		if (!ids.length) {
			this.items = [];
			return;
		}
		this.loading = true;
		try {
			this.items = await api.todos(ids, this.showCompleted ? 'all' : 'open');
		} finally {
			this.loading = false;
		}
	}

	byUid = (uid: string | null | undefined) => (uid ? this.items.find((t) => t.uid === uid) : undefined);

	setShowCompleted(show: boolean) {
		this.showCompleted = show;
		save(KEYS.showCompleted, show);
	}

	setOnCalendar(show: boolean) {
		this.onCalendar = show;
		save(KEYS.tasksOnCalendar, show);
	}
}
