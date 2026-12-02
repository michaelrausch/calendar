// Preferences kept in localStorage, as JSON.
//
// static/theme-boot.js reads `sky` and `themeMode` itself before the app loads
// (it can't import this module); keep those two names in step with it.

export const KEYS = {
	hiddenCalendars: 'hiddenCalendars',
	showTasks: 'showTasks',
	showCompleted: 'showCompleted',
	tasksOnCalendar: 'tasksOnCalendar',
	view: 'view',
	themeMode: 'themeMode',
	/** The last theme and sky colours, for theme-boot.js. */
	sky: 'sky',
	lastCalendar: 'lastCalendar',
	lastTaskList: 'lastTaskList',
	/** The last AI briefing and its day, shown while a fresh one loads. */
	briefing: 'briefing'
} as const;

export type StorageKey = (typeof KEYS)[keyof typeof KEYS];

/** The stored value, or `fallback` when it's missing or unreadable. */
export function load<T>(key: StorageKey, fallback: T): T {
	try {
		const v = localStorage.getItem(key);
		return v === null ? fallback : (JSON.parse(v) as T);
	} catch {
		return fallback;
	}
}

export function save(key: StorageKey, value: unknown): void {
	localStorage.setItem(key, JSON.stringify(value));
}
