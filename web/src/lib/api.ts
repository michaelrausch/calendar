import type {
	CalendarInfo,
	Completed,
	EventBody,
	Me,
	Occurrence,
	Saved,
	Todo,
	TodoBody,
	Weather
} from './types.ts';

export class ApiError extends Error {
	constructor(
		public status: number,
		message: string
	) {
		super(message);
	}
}

let onUnauthorized: () => void = () => {};

/** Called whenever the API says the session is gone (or never existed). */
export function whenUnauthorized(handler: () => void) {
	onUnauthorized = handler;
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
	const res = await fetch(path, {
		...init,
		credentials: 'same-origin',
		headers: {
			Accept: 'application/json',
			// Required by the backend on state-changing requests (CSRF protection).
			'X-Requested-With': 'fetch',
			...init.headers
		}
	});
	if (res.status === 401) {
		// The page shows its sign-in screen; nothing redirects without the user choosing to.
		onUnauthorized();
		throw new ApiError(401, 'not signed in');
	}
	if (!res.ok) {
		let message = `${res.status} ${res.statusText}`;
		try {
			const body = await res.json();
			if (typeof body?.error === 'string') message = body.error;
		} catch {
			/* not JSON */
		}
		throw new ApiError(res.status, message);
	}
	return res.status === 204 ? (undefined as T) : res.json();
}

const qs = (params: Record<string, string | undefined>) =>
	new URLSearchParams(
		Object.entries(params).filter((e): e is [string, string] => e[1] !== undefined)
	).toString();

const ifMatch = (etag?: string | null): Record<string, string> => (etag ? { 'If-Match': etag } : {});

const json = (method: string, body: unknown, etag?: string | null): RequestInit => ({
	method,
	body: JSON.stringify(body),
	headers: { 'Content-Type': 'application/json', ...ifMatch(etag) }
});

/** A DELETE guarded by the item's ETag. */
const del = <T = void>(url: string, etag: string | null) =>
	request<T>(url, { method: 'DELETE', headers: ifMatch(etag) });

const path = (...parts: string[]) => parts.map(encodeURIComponent).join('/');

export const api = {
	createEvent: (calendar: string, body: EventBody) =>
		request<Saved>(`/api/events/${path(calendar)}`, json('POST', body)),
	updateEvent: (calendar: string, resource: string, etag: string | null, body: EventBody) =>
		request<Saved>(`/api/events/${path(calendar, resource)}`, json('PATCH', body, etag)),
	deleteEvent: (calendar: string, resource: string, etag: string | null) =>
		del(`/api/events/${path(calendar, resource)}`, etag),
	/** Turn on the public link (keeps an existing one). */
	shareEvent: (calendar: string, resource: string, etag: string | null) =>
		request<Saved & { url: string }>(`/api/events/${path(calendar, resource)}/share`, json('POST', {}, etag)),
	unshareEvent: (calendar: string, resource: string, etag: string | null) =>
		del<Saved>(`/api/events/${path(calendar, resource)}/share`, etag),
	me: () => request<Me>('/api/me'),
	weather: () => request<Weather>('/api/weather'),
	calendars: () => request<CalendarInfo[]>('/api/calendars'),
	events: (start: string, end: string, calendars: string[]) =>
		request<Occurrence[]>(`/api/events?${qs({ start, end, calendars: calendars.join(',') })}`),
	todos: (calendars: string[], status: 'open' | 'all' = 'open') =>
		request<Todo[]>(`/api/todos?${qs({ calendars: calendars.join(','), status })}`),
	createTodo: (calendar: string, body: TodoBody) =>
		request<Saved>(`/api/todos/${path(calendar)}`, json('POST', body)),
	updateTodo: (calendar: string, resource: string, etag: string | null, body: TodoBody & { calendar?: string }) =>
		request<Saved>(`/api/todos/${path(calendar, resource)}`, json('PATCH', body, etag)),
	completeTodo: (calendar: string, resource: string, etag: string | null, done: boolean) =>
		request<Completed>(`/api/todos/${path(calendar, resource)}/complete`, json('POST', { done }, etag)),
	deleteTodo: (calendar: string, resource: string, etag: string | null) =>
		del(`/api/todos/${path(calendar, resource)}`, etag),
	logout: () => request<void>('/auth/logout', { method: 'POST' })
};
