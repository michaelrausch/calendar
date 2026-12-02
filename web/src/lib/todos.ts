import type { Todo } from './types.ts';

/** Still to do: neither completed nor cancelled (the server's `Todo::is_open`). */
export const isOpen = (t: Pick<Todo, 'status'>) => t.status !== 'COMPLETED' && t.status !== 'CANCELLED';

/**
 * Subtasks by their parent's UID, in list order. Only parents in `todos` count, and a task
 * whose chain of parents leads back to itself (A in B, B in A) is left out, so the result is
 * always a tree: such tasks show at the top level rather than vanishing or recursing forever.
 */
export function childrenOf(todos: Todo[]): Map<string, Todo[]> {
	const byUid = new Map(todos.map((t) => [t.uid, t]));
	const inCycle = (t: Todo) => {
		const seen = new Set<string>();
		for (let p = t.parent; p && byUid.has(p); p = byUid.get(p)!.parent) {
			if (p === t.uid) return true;
			if (seen.has(p)) return false; // a loop further up that doesn't pass through t
			seen.add(p);
		}
		return false;
	};
	const map = new Map<string, Todo[]>();
	for (const t of todos) {
		if (!t.parent || !byUid.has(t.parent) || inCycle(t)) continue;
		map.set(t.parent, [...(map.get(t.parent) ?? []), t]);
	}
	return map;
}

/** Every tag in use, sorted, ignoring case differences. */
export function allTags(todos: Todo[]): string[] {
	const seen = new Map<string, string>();
	for (const t of todos) for (const c of t.categories) if (!seen.has(c.toLowerCase())) seen.set(c.toLowerCase(), c);
	return [...seen.values()].sort((a, b) => a.localeCompare(b));
}
