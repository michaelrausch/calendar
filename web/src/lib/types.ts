/** A wall-clock value in the configured zone: `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS`. */
export type Local = string;

export interface Me {
	name: string | null;
	email: string | null;
	timezone: string;
	/** For sunrise/sunset; `null` when not configured. */
	location: { latitude: number; longitude: number } | null;
	/** Quick links for the Today view, from the config. */
	shortcuts?: Shortcut[];
	/** The AI features are configured (`[ai]`). */
	ai?: boolean;
	/** Whether a calendar server is connected; without one there is nothing to show. */
	connected?: boolean;
	/** Whether they've answered the first-run questions (time zone, location). */
	onboarded?: boolean;
}

/** Where someone stands with paying (`GET /api/billing`). */
export interface Billing {
	/** False on servers that don't charge; everything else is then irrelevant. */
	enabled: boolean;
	access: 'free' | 'trial' | 'subscribed' | 'locked';
	/** Unix seconds: when the trial ends, or a scheduled cancellation takes effect. */
	until: number | null;
	/** Paddle's status, e.g. `past_due`. */
	status: string | null;
	client_token: string | null;
	sandbox: boolean;
}

/** The result of connecting a calendar server. */
export interface ConnectedAccount {
	url: string;
	username: string;
	/** Names of the calendars found. */
	calendars: string[];
}

export interface Shortcut {
	name: string;
	url: string;
	color: string | null;
}

export type ComponentKind = 'event' | 'todo';

export interface CalendarInfo {
	id: string;
	name: string;
	color: string | null;
	description: string | null;
	components: ComponentKind[];
	ctag: string | null;
}

export interface Occurrence {
	id: string;
	calendar: string;
	resource: string;
	uid: string;
	recurrence_id: string | null;
	title: string;
	location: string | null;
	description: string | null;
	start: Local;
	end: Local;
	all_day: boolean;
	recurring: boolean;
	/** The series' RRULE, for repeating events. */
	repeat: string | null;
	/** `false` when the event is marked free (it doesn't block the time). */
	busy: boolean;
	status: string | null;
	etag: string | null;
	/** Path of the public share page when the event is shared. */
	share_url: string | null;
}

/** Open-Meteo's forecast as `/api/weather` passes it on. Times are local `YYYY-MM-DDTHH:MM`. */
export interface Weather {
	current: {
		time: string;
		temperature_2m: number;
		apparent_temperature: number;
		relative_humidity_2m: number;
		weather_code: number;
		is_day: number;
		wind_speed_10m: number;
		precipitation: number;
	};
	current_units?: Record<string, string>;
	hourly: {
		time: string[];
		temperature_2m: number[];
		weather_code: number[];
		precipitation_probability: (number | null)[];
		is_day: number[];
	};
	daily: {
		time: string[];
		weather_code: number[];
		temperature_2m_max: number[];
		temperature_2m_min: number[];
		precipitation_probability_max: (number | null)[];
		sunrise: string[];
		sunset: string[];
		uv_index_max: (number | null)[];
	};
}

export type TodoStatus = 'NEEDS-ACTION' | 'IN-PROCESS' | 'COMPLETED' | 'CANCELLED';

export interface Todo {
	id: string;
	calendar: string;
	resource: string;
	uid: string;
	title: string;
	description: string | null;
	location: string | null;
	start: Local | null;
	due: Local | null;
	priority: number | null;
	status: TodoStatus | string;
	percent: number | null;
	completed: Local | null;
	categories: string[];
	recurring: boolean;
	/** The repeat rule (RRULE value), e.g. `FREQ=WEEKLY;BYDAY=MO`. */
	repeat?: string | null;
	/** UID of the parent task, for a subtask. */
	parent?: string | null;
	/** Reminders in minutes before the due time (negative: after). */
	reminders?: number[];
	etag: string | null;
}

// ---- request and response bodies of the write API ----

export interface EventBody {
	title?: string;
	location?: string;
	description?: string;
	/** Busy (the default) or free. */
	busy?: boolean;
	/** An RRULE (`FREQ=WEEKLY;BYDAY=MO`); `""` stops it repeating. */
	repeat?: string;
	/** `YYYY-MM-DD` (all-day, end exclusive) or `YYYY-MM-DDTHH:MM`. */
	start?: string;
	end?: string;
	/** Repeating events: where the edited occurrence started, so `start`/`end` move the whole series. */
	occurrence?: string;
	/** Move to this calendar. */
	calendar?: string;
}

export interface TodoBody {
	title?: string;
	description?: string;
	/** `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`; `""` clears. */
	due?: string;
	/** 1 high … 9 low; 0 clears. */
	priority?: number;
	/** RRULE value; `""` stops it repeating. */
	repeat?: string;
	/** Replaces the tags; `[]` removes them. */
	categories?: string[];
	/** Parent task's UID; `""` makes it top-level. */
	parent?: string;
	/** Minutes before the due time; `[]` removes them. */
	reminders?: number[];
}

/** Where an item lives after a write. */
export interface Saved {
	calendar: string;
	resource: string;
	uid: string;
	etag: string | null;
}

export interface Completed extends Saved {
	result: 'completed' | 'reopened' | 'advanced';
	next_due: string | null;
}

// ---- the AI features (`/api/ai`) ----

/** An event read from typed or pasted text. Empty strings mean "not given". */
export interface ParsedEvent {
	title: string;
	location: string;
	description: string;
	/** A calendar id, or `""` for the default. */
	calendar: string;
	all_day: boolean;
	/** `YYYY-MM-DDTHH:MM`, or `YYYY-MM-DD` (end exclusive) when all-day. */
	start: string;
	end: string;
}

export interface ParsedTodo {
	title: string;
	description: string;
	calendar: string;
	/** `""` for none. */
	due: string;
	/** 0 for none. */
	priority: number;
}

export interface Parsed {
	events: ParsedEvent[];
	todos: ParsedTodo[];
}

/** What every proposal carries, whatever it does. */
interface AiActionBase {
	id: string;
	/** For the card: the item's title, its time now (or the new one), what changes, and its calendar's name. */
	title: string;
	when: string | null;
	changes: string[];
	calendar_name: string;
	calendar: string;
	etag: string | null;
}

/** A new item: no resource yet. */
type AiCreate<K, B> = AiActionBase & { kind: K; resource: null; body: B };
/** A change to a listed item, with the body for the matching write API call (none for deletes). */
type AiChange<K, B = never> = AiActionBase & { kind: K; resource: string } & ([B] extends [never] ? object : { body: B });

/**
 * A change the assistant proposes; nothing happens until the user applies it.
 * Mirrors the server's `Change` enum (`src/ai/assistant/propose.rs`).
 */
export type AiAction =
	| AiCreate<'create_event', EventBody & { title: string; start: string; end: string }>
	| AiChange<'update_event', EventBody>
	| AiChange<'delete_event'>
	| AiCreate<'create_todo', TodoBody & { title: string }>
	| AiChange<'update_todo', TodoBody & { calendar?: string }>
	| AiChange<'complete_todo', { done: boolean }>
	| AiChange<'delete_todo'>;

export type AiActionKind = AiAction['kind'];

export interface ChatReply {
	conversation: string;
	reply: string;
	actions: AiAction[];
}

export interface TimeSuggestion {
	start: string;
	end: string;
	reason: string;
}

export interface TaskStep {
	title: string;
	/** `YYYY-MM-DD` or `""`. */
	due: string;
	priority: number;
}
