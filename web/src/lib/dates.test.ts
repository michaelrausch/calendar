import { describe, expect, it } from 'vitest';
import { zonedTime } from './dates.ts';

describe('zonedTime', () => {
	it('finds the instant for a wall-clock time in a zone', () => {
		expect(zonedTime('2026-12-01', 9 * 60, 'Pacific/Auckland').toISOString()).toBe('2026-11-30T20:00:00.000Z');
		expect(zonedTime('2026-07-01', 9 * 60, 'Pacific/Auckland').toISOString()).toBe('2026-06-30T21:00:00.000Z');
		expect(zonedTime('2026-12-01', 23 * 60 + 45, 'America/New_York').toISOString()).toBe('2026-12-02T04:45:00.000Z');
	});
});
