import { describe, expect, it } from 'vitest';
import { greeting, phaseAt, skyAt, sunTimes } from './sun.ts';

const wellington = { latitude: -41.29, longitude: 174.78 };
const hhmm = (d: Date, timeZone: string) =>
	new Intl.DateTimeFormat('en-GB', { timeZone, hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(d);

describe('sunTimes', () => {
	it('matches published Wellington times within a few minutes', () => {
		// timeanddate.com: 21 Dec 2026 sunrise 05:44, sunset 20:57 NZDT.
		const t = sunTimes(new Date('2026-12-21T12:00:00+13:00'), wellington)!;
		const mins = (s: string) => Number(s.slice(0, 2)) * 60 + Number(s.slice(3));
		expect(Math.abs(mins(hhmm(t.sunrise, 'Pacific/Auckland')) - mins('05:44'))).toBeLessThanOrEqual(3);
		expect(Math.abs(mins(hhmm(t.sunset, 'Pacific/Auckland')) - mins('20:57'))).toBeLessThanOrEqual(3);
	});

	it('returns null in polar night', () => {
		expect(sunTimes(new Date('2026-12-21T12:00:00Z'), { latitude: 78.2, longitude: 15.6 })).toBeNull();
	});
});

describe('phaseAt', () => {
	const at = (iso: string) => phaseAt(new Date(iso), wellington, { hour: 0, minute: 0 });
	it('follows the sun', () => {
		expect(at('2026-12-21T05:40:00+13:00')).toBe('dawn');
		expect(at('2026-12-21T12:00:00+13:00')).toBe('day');
		expect(at('2026-12-21T21:10:00+13:00')).toBe('dusk');
		expect(at('2026-12-21T23:30:00+13:00')).toBe('night');
		expect(at('2026-12-21T03:00:00+13:00')).toBe('night');
	});
	it('uses fixed hours without a location', () => {
		const p = (hour: number, minute = 0) => phaseAt(new Date(), null, { hour, minute });
		expect([p(6, 30), p(12), p(19, 30), p(23)]).toEqual(['dawn', 'day', 'dusk', 'night']);
	});
});

describe('skyAt', () => {
	const sky = (hour: number, minute = 0) => skyAt(new Date(), null, { hour, minute });
	const lum = (hex: string) => parseInt(hex.slice(1, 3), 16) + parseInt(hex.slice(3, 5), 16) + parseInt(hex.slice(5, 7), 16);
	it('is light by day and dark by night', () => {
		// A clear blue at the top of the sky by day, with a light middle behind the text.
		expect(lum(sky(13)[0])).toBeGreaterThan(450);
		expect(lum(sky(13)[1])).toBeGreaterThan(600);
		expect(lum(sky(1)[0])).toBeLessThan(120);
		expect(lum(sky(23)[0])).toBeLessThan(120);
	});
	it('changes a little from minute to minute', () => {
		const a = sky(17, 0)[1];
		const b = sky(17, 1)[1];
		const diff = [1, 3, 5].reduce((d, i) => d + Math.abs(parseInt(a.slice(i, i + 2), 16) - parseInt(b.slice(i, i + 2), 16)), 0);
		expect(diff).toBeLessThan(12);
	});
});

describe('greeting', () => {
	it('changes through the day', () => {
		expect([2, 8, 13, 19].map(greeting)).toEqual(['Up late', 'Good morning', 'Good afternoon', 'Good evening']);
	});
});
