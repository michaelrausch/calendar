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
	etag: string | null;
}

// ---- request and response bodies of the write API ----

export interface EventBody {
	title?: string;
	location?: string;
	description?: string;
	/** `YYYY-MM-DD` (all-day, end exclusive) or `YYYY-MM-DDTHH:MM`. */
	start?: string;
	end?: string;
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
