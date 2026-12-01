// Natural-language quick-add for tasks: "Pay rent tomorrow !high",
// "Call mum fri 5pm", "Book flights 25 dec", "Renew passport in 2 weeks".

import { addDays, parseLocal } from './dates.ts';

export interface QuickAdd {
	title: string;
	/** `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`, in the configured zone. */
	due: string | null;
	/** 1 (high), 5 (medium) or 9 (low), or an explicit `!1`…`!9`. */
	priority: number | null;
}

export interface Now {
	/** Today, `YYYY-MM-DD`. */
	date: string;
	hour: number;
	minute: number;
}

const WEEKDAYS: Record<string, number> = {
	sun: 0, sunday: 0,
	mon: 1, monday: 1,
	tue: 2, tues: 2, tuesday: 2,
	wed: 3, weds: 3, wednesday: 3,
	thu: 4, thur: 4, thurs: 4, thursday: 4,
	fri: 5, friday: 5,
	sat: 6, saturday: 6
};

const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec'];
const MONTH = '(jan|feb|mar|apr|may|jun|jul|aug|sep|sept|oct|nov|dec)[a-z]*';

const pad = (n: number) => String(n).padStart(2, '0');

/** Remove the first match of `re` from `text`; return the match and the rest. */
function take(text: string, re: RegExp): [RegExpExecArray | null, string] {
	const m = re.exec(text);
	if (!m) return [null, text];
	return [m, `${text.slice(0, m.index)} ${text.slice(m.index + m[0].length)}`];
}

/** A word boundary that also works around punctuation like `!`. */
const B = '(?<=^|\\s)';
const E = '(?=\\s|$)';
/** "due", "on" or "by" in front of a date is part of the date. */
const LEAD = '(?:(?:due|on|by)\\s+)?';

export function parseQuickAdd(input: string, now: Now): QuickAdd {
	let text = ` ${input} `;
	let priority: number | null = null;
	let date: string | null = null;
	let time: string | null = null;

	// Priority: !!!, !!, !, !high, !med, !low, !h, !m, !l, !1 … !9
	let m: RegExpExecArray | null;
	[m, text] = take(text, new RegExp(`${B}!(!{0,2}|high|hi|h|medium|med|m|low|lo|l|[1-9])${E}`, 'i'));
	if (m) {
		const p = m[1].toLowerCase();
		priority = /^[1-9]$/.test(p)
			? Number(p)
			: ['!!', 'high', 'hi', 'h'].includes(p)
				? 1
				: ['!', 'medium', 'med', 'm'].includes(p)
					? 5
					: 9;
	}

	// Time: 5pm, 5:30pm, 17:30, "at 9"
	[m, text] = take(text, new RegExp(`${B}(?:at\\s+)?(\\d{1,2})(?::([0-5]\\d))?\\s*(am|pm)${E}`, 'i'));
	if (m) {
		let h = Number(m[1]) % 12;
		if (m[3].toLowerCase() === 'pm') h += 12;
		if (Number(m[1]) <= 12) time = `${pad(h)}:${m[2] ?? '00'}`;
	} else {
		[m, text] = take(text, new RegExp(`${B}(?:at\\s+)?([01]?\\d|2[0-3]):([0-5]\\d)${E}`, 'i'));
		if (m) time = `${pad(Number(m[1]))}:${m[2]}`;
		else {
			[m, text] = take(text, new RegExp(`${B}at\\s+([01]?\\d|2[0-3])${E}`, 'i'));
			if (m) time = `${pad(Number(m[1]))}:00`;
		}
	}

	// Dates.
	const rules: [RegExp, (m: RegExpExecArray) => string | null][] = [
		[new RegExp(`${B}${LEAD}(today|tod)${E}`, 'i'), () => now.date],
		[
			new RegExp(`${B}${LEAD}tonight${E}`, 'i'),
			() => {
				time ??= '19:00';
				return now.date;
			}
		],
		[new RegExp(`${B}${LEAD}(tomorrow|tomorow|tmrw|tmr|tom)${E}`, 'i'), () => addDays(now.date, 1)],
		[new RegExp(`${B}${LEAD}next\\s+week${E}`, 'i'), () => nextWeekday(now.date, 1, true)],
		[new RegExp(`${B}${LEAD}next\\s+month${E}`, 'i'), () => firstOfNextMonth(now.date)],
		[
			new RegExp(`${B}${LEAD}in\\s+(\\d{1,3})\\s*(days?|d|weeks?|w)${E}`, 'i'),
			(m) => addDays(now.date, Number(m[1]) * (m[2].toLowerCase().startsWith('w') ? 7 : 1))
		],
		[
			new RegExp(`${B}${LEAD}(next\\s+)?(${Object.keys(WEEKDAYS).join('|')})${E}`, 'i'),
			(m) => nextWeekday(now.date, WEEKDAYS[m[2].toLowerCase()], !!m[1])
		],
		[new RegExp(`${B}${LEAD}(\\d{4})-(\\d{2})-(\\d{2})${E}`), (m) => validDate(+m[1], +m[2], +m[3])],
		[
			new RegExp(`${B}${LEAD}(\\d{1,2})(?:st|nd|rd|th)?\\s+${MONTH}${E}`, 'i'),
			(m) => upcoming(now.date, monthIndex(m[2]), Number(m[1]))
		],
		[
			new RegExp(`${B}${LEAD}${MONTH}\\s+(\\d{1,2})(?:st|nd|rd|th)?${E}`, 'i'),
			(m) => upcoming(now.date, monthIndex(m[1]), Number(m[2]))
		],
		// Day/month, as written in New Zealand.
		[new RegExp(`${B}${LEAD}(\\d{1,2})/(\\d{1,2})${E}`), (m) => upcoming(now.date, Number(m[2]) - 1, Number(m[1]))]
	];
	for (const [re, resolve] of rules) {
		const [found, rest] = take(text, re);
		if (!found) continue;
		const d = resolve(found);
		if (d) {
			date = d;
			text = rest;
			break;
		}
	}

	// A time with no date means the next time that clock time comes round.
	if (time && !date) {
		const [h, mm] = time.split(':').map(Number);
		date = h * 60 + mm > now.hour * 60 + now.minute ? now.date : addDays(now.date, 1);
	}

	return {
		title: text.replace(/\s+/g, ' ').trim(),
		due: date ? (time ? `${date}T${time}` : date) : null,
		priority
	};
}

function nextWeekday(today: string, weekday: number, skipThisWeek: boolean): string {
	const current = parseLocal(today).getDay();
	let diff = (weekday - current + 7) % 7;
	if (skipThisWeek && diff === 0) diff = 7;
	return addDays(today, diff);
}

function firstOfNextMonth(today: string): string {
	const d = parseLocal(today);
	return validDate(d.getMonth() === 11 ? d.getFullYear() + 1 : d.getFullYear(), ((d.getMonth() + 1) % 12) + 1, 1)!;
}

function monthIndex(name: string): number {
	return MONTHS.indexOf(name.toLowerCase().slice(0, 3));
}

/** The next time (today or later) that this day of the year comes round. */
function upcoming(today: string, month: number, day: number): string | null {
	const year = Number(today.slice(0, 4));
	const thisYear = validDate(year, month + 1, day);
	if (thisYear && thisYear >= today) return thisYear;
	return validDate(year + 1, month + 1, day);
}

function validDate(y: number, m: number, d: number): string | null {
	const date = new Date(y, m - 1, d);
	if (date.getFullYear() !== y || date.getMonth() !== m - 1 || date.getDate() !== d) return null;
	return `${y}-${pad(m)}-${pad(d)}`;
}
