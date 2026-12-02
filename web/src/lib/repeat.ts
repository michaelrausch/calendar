// How a task repeats: the simple RRULEs the editor can show and build
// ("every 2 weeks on Mon and Thu"). Anything richer (COUNT, UNTIL, BYMONTHDAY …)
// is "custom": shown and kept, but only replaceable, not edited.

export type Freq = 'DAILY' | 'WEEKLY' | 'MONTHLY' | 'YEARLY';

export interface Repeat {
	freq: Freq;
	/** Every `interval` days/weeks/months/years. */
	interval: number;
	/** Weekly only: `MO` … `SU`; empty means the due date's weekday. */
	days: string[];
}

export const DAYS = ['MO', 'TU', 'WE', 'TH', 'FR', 'SA', 'SU'] as const;
const DAY_NAMES: Record<string, string> = { MO: 'Mon', TU: 'Tue', WE: 'Wed', TH: 'Thu', FR: 'Fri', SA: 'Sat', SU: 'Sun' };
const UNITS: Record<Freq, [string, string]> = {
	DAILY: ['day', 'Daily'],
	WEEKLY: ['week', 'Weekly'],
	MONTHLY: ['month', 'Monthly'],
	YEARLY: ['year', 'Yearly']
};

/** `null` for no rule, `'custom'` for one the editor can't represent. */
export function parseRepeat(rule: string | null | undefined): Repeat | 'custom' | null {
	if (!rule?.trim()) return null;
	const parts = new Map<string, string>();
	for (const p of rule.trim().replace(/^RRULE:/i, '').split(';')) {
		const [k, v] = p.split('=');
		if (!k || v === undefined) return 'custom';
		parts.set(k.toUpperCase(), v.toUpperCase());
	}
	const freq = parts.get('FREQ') as Freq | undefined;
	if (!freq || !(freq in UNITS)) return 'custom';
	const interval = parts.has('INTERVAL') ? Number(parts.get('INTERVAL')) : 1;
	if (!Number.isInteger(interval) || interval < 1) return 'custom';
	let days: string[] = [];
	if (parts.has('BYDAY')) {
		days = parts.get('BYDAY')!.split(',');
		if (freq !== 'WEEKLY' || days.some((d) => !DAYS.includes(d as (typeof DAYS)[number]))) return 'custom';
		days = DAYS.filter((d) => days.includes(d));
	}
	for (const k of parts.keys()) if (!['FREQ', 'INTERVAL', 'BYDAY', 'WKST'].includes(k)) return 'custom';
	return { freq, interval, days };
}

export function buildRepeat(r: Repeat): string {
	let rule = `FREQ=${r.freq}`;
	if (r.interval > 1) rule += `;INTERVAL=${r.interval}`;
	if (r.freq === 'WEEKLY' && r.days.length) rule += `;BYDAY=${DAYS.filter((d) => r.days.includes(d)).join(',')}`;
	return rule;
}

/** "Daily", "Every 2 weeks on Mon, Thu", "Every weekday"; "Repeats" for custom rules. */
export function describeRepeat(rule: string | null | undefined): string {
	const r = parseRepeat(rule);
	if (!r) return 'Never';
	if (r === 'custom') return 'Repeats (custom rule)';
	const [unit, simple] = UNITS[r.freq];
	if (r.freq === 'WEEKLY' && r.interval === 1 && r.days.join() === 'MO,TU,WE,TH,FR') return 'Every weekday';
	const base = r.interval === 1 ? simple : `Every ${r.interval} ${unit}s`;
	return r.days.length ? `${base} on ${r.days.map((d) => DAY_NAMES[d]).join(', ')}` : base;
}

export const dayName = (code: string) => DAY_NAMES[code] ?? code;
