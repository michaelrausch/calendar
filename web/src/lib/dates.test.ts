import { describe, expect, it } from 'vitest';
import { wallClock, zonedTime } from './dates.ts';

describe('wallClock', () => {
	it('reads the clock in a zone', () => {
		const at = Date.UTC(2026, 10, 30, 11, 5, 9); // 2026-12-01 00:05:09 in Auckland (NZDT)
		expect(wallClock('Pacific/Auckland', at)).toEqual({
			local: '2026-12-01T00:05:09',
			date: '2026-12-01',
			hour: 0,
			minute: 5
		});
		expect(wallClock('America/New_York', at).local).toBe('2026-11-30T06:05:09');
	});
});

describe('zonedTime', () => {
	it('finds the instant for a wall-clock time in a zone', () => {
		expect(zonedTime('2026-12-01', 9 * 60, 'Pacific/Auckland').toISOString()).toBe('2026-11-30T20:00:00.000Z');
		expect(zonedTime('2026-07-01', 9 * 60, 'Pacific/Auckland').toISOString()).toBe('2026-06-30T21:00:00.000Z');
		expect(zonedTime('2026-12-01', 23 * 60 + 45, 'America/New_York').toISOString()).toBe('2026-12-02T04:45:00.000Z');
	});
});
