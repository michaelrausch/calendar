import type {
	AiAction,
	Billing,
	CalendarInfo,
	ChatReply,
	Completed,
	ConnectedAccount,
	EventBody,
	Me,
	Occurrence,
	Parsed,
	Saved,
	TaskStep,
	TimeSuggestion,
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
let onPaymentRequired: () => void = () => {};

/** Called whenever the API says the free trial is over and a subscription is needed. */
export function whenPaymentRequired(handler: () => void) {
	onPaymentRequired = handler;
}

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
	if (res.status === 402) onPaymentRequired();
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
	/** Connect a CalDAV server (a bare domain is fine). Saved only if the login works. */
	connectAccount: (body: { url: string; username: string; password: string }) =>
		request<ConnectedAccount>('/api/account', json('PUT', body)),

	/** The first-run questions, and later changes: time zone and (optionally) where you are. */
	saveSettings: (body: { timezone: string; location: { latitude: number; longitude: number } | null }) =>
		request<void>('/api/settings', json('PUT', body)),

	billing: () => request<Billing>('/api/billing'),
	/** A link that opens Paddle's payment form. */
	checkout: () => request<{ url: string }>('/api/billing/checkout', { method: 'POST' }),
	/** A link to Paddle's page for changing cards, viewing invoices and cancelling. */
	billingPortal: () => request<{ url: string }>('/api/billing/portal', { method: 'POST' }),

	/** Delete the account (and end any subscription). Your calendar server's data is not touched. */
	deleteAccountData: () => request<void>('/api/profile', { method: 'DELETE' }),
	/** What the sign-in page needs; works signed out. */
	authInfo: () => request<{ signups: boolean; terms_url: string | null; privacy_url: string | null }>('/auth/info'),

	/** Ends the session. `redirect` is where to go next to end the identity provider's session too. */
	logout: () => request<{ redirect: string | null }>('/auth/logout', { method: 'POST' }),

	/** The AI features; they fail with a 400 when `[ai]` isn't configured. */
	ai: {
		/** Read events and tasks from typed or pasted text (nothing is saved). */
		parse: (text: string) => request<Parsed>('/api/ai/parse', json('POST', { text })),
		briefing: () => request<{ text: string }>('/api/ai/briefing'),
		chat: (body: { conversation?: string; message: string; applied?: string[]; skipped?: string[] }) =>
			request<ChatReply>('/api/ai/chat', json('POST', body)),
		suggestTimes: (body: { title: string; location?: string; duration_minutes: number; from?: string; days?: number }) =>
			request<{ suggestions: TimeSuggestion[] }>('/api/ai/suggest-times', json('POST', body)),
		breakdown: (body: { title: string; description?: string; due?: string }) =>
			request<{ steps: TaskStep[] }>('/api/ai/breakdown', json('POST', body)),
		describe: (body: { title: string; location?: string; start: string; end: string; description?: string }) =>
			request<{ description: string }>('/api/ai/describe', json('POST', body))
	}
};

/** Apply a change the assistant proposed, through the normal write API. */
export function applyAction(a: AiAction): Promise<Saved | Completed | void> {
	switch (a.kind) {
		case 'create_event':
			return api.createEvent(a.calendar, a.body);
		case 'update_event':
			return api.updateEvent(a.calendar, a.resource, a.etag, a.body);
		case 'delete_event':
			return api.deleteEvent(a.calendar, a.resource, a.etag);
		case 'create_todo':
			return api.createTodo(a.calendar, a.body);
		case 'update_todo':
			return api.updateTodo(a.calendar, a.resource, a.etag, a.body);
		case 'complete_todo':
			return api.completeTodo(a.calendar, a.resource, a.etag, a.body.done);
		case 'delete_todo':
			return api.deleteTodo(a.calendar, a.resource, a.etag);
		default:
			return a satisfies never;
	}
}
