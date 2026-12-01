import type { Todo } from './types.ts';

/** Still to do: neither completed nor cancelled (the server's `Todo::is_open`). */
export const isOpen = (t: Pick<Todo, 'status'>) => t.status !== 'COMPLETED' && t.status !== 'CANCELLED';
