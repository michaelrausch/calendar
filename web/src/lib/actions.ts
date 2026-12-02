// What the page does when the user changes something: save to the API, tell
// them how it went, and reload what's on screen.

import type { Calendar } from '@event-calendar/core';
import type { SvelteSet } from 'svelte/reactivity';

import { ApiError, api } from './api.ts';
import { occOf } from './calendarOptions.ts';
import { formatDate, formatTime, isDateOnly, toDate, toLocal } from './dates.ts';
import { draftBody, type Draft } from './draft.ts';
import type { QuickAdd } from './quickadd.ts';
import { KEYS, save } from './storage.ts';
import { toast } from './toasts.svelte.ts';
import type { Completed, Occurrence, Todo, TodoBody } from './types.ts';

/** "Could not save: <reason>". */
export function describe(e: unknown, what: string): string {
	return `${what}: ${e instanceof ApiError || e instanceof Error ? e.message : String(e)}`;
}

/** Turn an API failure into a message; a conflict also calls `onConflict`, since our copy is stale. */
export function failureMessage(e: unknown, what: string, onConflict: () => void): string {
	if (e instanceof ApiError && e.status === 409) {
		onConflict();
		return 'This was changed somewhere else. It has been reloaded; try again.';
	}
	return describe(e, what);
}

/** A due date for messages: "Tue 1 Dec" or "Tue 1 Dec, 5:00 pm". */
export const dueText = (due: string) => (isDateOnly(due) ? formatDate(due) : `${formatDate(due)}, ${formatTime(due)}`);

type Failure = (e: unknown, what: string) => string;

// ---- events ----

export interface EventContext {
	/** Reload the events on screen. */
	reload(): Promise<void>;
	failure: Failure;
	selected(): Occurrence | null;
	select(o: Occurrence | null): void;
	closeDraft(): void;
}

export function eventActions(ctx: EventContext) {
	async function remove(o: { calendar: string; resource: string; etag: string | null; title: string }) {
		try {
			await api.deleteEvent(o.calendar, o.resource, o.etag);
		} catch (e) {
			throw new Error(ctx.failure(e, 'Could not delete'));
		}
		toast(`Deleted “${o.title || 'Untitled'}”`, 'success');
		ctx.select(null);
		ctx.closeDraft();
		await ctx.reload();
	}

	return {
		/** Save the editor's draft; throws a message for the editor to show. */
		async saveDraft(d: Draft) {
			try {
				if (d.mode === 'create') {
					await api.createEvent(d.calendar, draftBody(d));
					save(KEYS.lastCalendar, d.calendar);
					toast(`Created “${d.title.trim() || 'Untitled'}”`, 'success');
				} else {
					const o = d.original!;
					await api.updateEvent(o.calendar, o.resource, o.etag, draftBody(d));
					toast('Saved', 'success');
				}
			} catch (e) {
				throw new Error(ctx.failure(e, 'Could not save'));
			}
			ctx.closeDraft();
			await ctx.reload();
		},

		async deleteDraft(d: Draft) {
			const o = d.original!;
			await remove({ ...o, title: d.title });
		},

		async deleteFromDetails(o: Occurrence) {
			try {
				await remove(o);
			} catch (e) {
				toast(e instanceof Error ? e.message : String(e), 'error');
			}
		},

		async share(o: Occurrence) {
			try {
				const r = await api.shareEvent(o.calendar, o.resource, o.etag);
				if (ctx.selected()?.id === o.id) ctx.select({ ...o, etag: r.etag, share_url: r.url });
				toast('Share link created and copied', 'success');
			} catch (e) {
				toast(ctx.failure(e, 'Could not share'), 'error');
			}
			await ctx.reload();
		},

		async unshare(o: Occurrence) {
			try {
				const r = await api.unshareEvent(o.calendar, o.resource, o.etag);
				if (ctx.selected()?.id === o.id) ctx.select({ ...o, etag: r.etag, share_url: null });
				toast('Stopped sharing. The old link no longer works.', 'success');
			} catch (e) {
				toast(ctx.failure(e, 'Could not stop sharing'), 'error');
			}
			await ctx.reload();
		},

		/** Persist a drag or resize; put the event back if the server says no. */
		async reschedule(event: Calendar.Event, revert: () => void, verb: string) {
			const o = occOf(event);
			if (!o) return revert();
			const start = event.allDay ? toDate(event.start) : toLocal(event.start).slice(0, 16);
			const end = event.allDay
				? toDate(event.end ?? new Date(event.start.getTime() + 86_400_000))
				: toLocal(event.end ?? event.start).slice(0, 16);
			try {
				await api.updateEvent(o.calendar, o.resource, o.etag, { start, end });
				toast(`${verb} “${o.title || 'Untitled'}”`, 'success');
			} catch (e) {
				revert();
				toast(ctx.failure(e, `Could not save`), 'error');
			}
			await ctx.reload();
		}
	};
}

// ---- tasks ----

export interface TaskContext {
	/** Reload the task list. */
	reload(): Promise<void>;
	failure: Failure;
	/** Tasks shown as ticked while their completion is being saved. */
	completing: SvelteSet<string>;
	closeEditor(): void;
}

export function taskActions(ctx: TaskContext) {
	async function undoComplete(r: Completed) {
		try {
			let etag = r.etag;
			if (!etag) {
				const all = await api.todos([r.calendar], 'all');
				etag = all.find((t) => t.resource === r.resource)?.etag ?? null;
			}
			await api.completeTodo(r.calendar, r.resource, etag, false);
		} catch (e) {
			toast(ctx.failure(e, 'Could not undo'), 'error');
		}
		await ctx.reload();
	}

	return {
		/** Quick-add; rethrows so the input keeps its text on failure. */
		async add(q: QuickAdd, list: string) {
			const body: TodoBody = { title: q.title };
			if (q.due) body.due = q.due;
			if (q.priority) body.priority = q.priority;
			if (q.repeat) body.repeat = q.repeat;
			if (q.tags.length) body.categories = q.tags;
			try {
				await api.createTodo(list, body);
			} catch (e) {
				toast(ctx.failure(e, 'Could not add the task'), 'error');
				throw e;
			}
			save(KEYS.lastTaskList, list);
			toast(`Added “${q.title}”${q.due ? ` · due ${dueText(q.due)}` : ''}`, 'success');
			await ctx.reload();
		},

		async toggle(t: Todo) {
			const done = t.status !== 'COMPLETED';
			if (done) ctx.completing.add(t.id);
			try {
				const r = await api.completeTodo(t.calendar, t.resource, t.etag, done);
				if (r.result === 'advanced') {
					toast(`“${t.title}” is next due ${r.next_due ? dueText(r.next_due) : 'later'}`, 'success');
				} else if (r.result === 'completed') {
					toast(`Done: “${t.title}”`, 'success', { label: 'Undo', run: () => undoComplete(r) });
				}
				// Let the tick show before the row leaves the list.
				if (done) await new Promise((resolve) => setTimeout(resolve, 450));
			} catch (e) {
				toast(ctx.failure(e, 'Could not update the task'), 'error');
			} finally {
				ctx.completing.delete(t.id);
			}
			await ctx.reload();
		},

		/** Save the editor's changes; throws a message for the editor to show. */
		async save(t: Todo, body: TodoBody & { calendar?: string }) {
			if (Object.keys(body).length) {
				try {
					await api.updateTodo(t.calendar, t.resource, t.etag, body);
				} catch (e) {
					throw new Error(ctx.failure(e, 'Could not save'));
				}
				toast('Saved', 'success');
			}
			ctx.closeEditor();
			await ctx.reload();
		},

		async remove(t: Todo) {
			try {
				await api.deleteTodo(t.calendar, t.resource, t.etag);
			} catch (e) {
				throw new Error(ctx.failure(e, 'Could not delete'));
			}
			toast(`Deleted “${t.title}”`, 'success');
			ctx.closeEditor();
			await ctx.reload();
		}
	};
}
