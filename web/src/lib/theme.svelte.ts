// The theme follows the sun: dawn, day, dusk or night, with sky colours that
// shift through the day. A slider can preview other times of day.

import { zonedTime } from './dates.ts';
import { KEYS, load, save } from './storage.ts';
import { DARK_DAY_SKY, phaseAt, skyAt, sunTimes, type Phase } from './sun.ts';
import type { Me } from './types.ts';

export type ThemeMode = 'auto' | 'dark';

export interface ThemeInputs {
	/** Current instant (ms). */
	now: number;
	/** Today in the configured zone. */
	today: string;
	/** Wall clock now in the configured zone. */
	clock: { hour: number; minute: number };
	timezone: string | undefined;
	location: Me['location'];
}

export class Theme {
	/** Time-of-day preview (minutes after midnight) from the sky slider; `null` = live. */
	previewMinutes = $state<number | null>(null);
	/** Follow the sun, or stay dark all day (dawn and day get the night theme; dusk keeps its own). */
	mode = $state<ThemeMode>(load(KEYS.themeMode, 'auto'));

	#inputs: () => ThemeInputs;

	constructor(inputs: () => ThemeInputs) {
		this.#inputs = inputs;
	}

	/** The moment the theme and greeting are computed for. */
	readonly moment = $derived.by(() => {
		const { now, today, timezone } = this.#inputs();
		return this.previewMinutes === null || !timezone ? new Date(now) : zonedTime(today, this.previewMinutes, timezone);
	});

	/** The wall clock the theme is shown for (the preview's, or the real one). */
	readonly clock = $derived.by(() =>
		this.previewMinutes === null
			? this.#inputs().clock
			: { hour: Math.floor(this.previewMinutes / 60), minute: this.previewMinutes % 60 }
	);

	readonly #sunPhase = $derived.by<Phase>(() => phaseAt(this.moment, this.#inputs().location ?? null, this.clock));
	readonly #forcedDark = $derived(this.mode === 'dark' && (this.#sunPhase === 'day' || this.#sunPhase === 'dawn'));

	readonly phase = $derived<Phase>(this.#forcedDark ? 'night' : this.#sunPhase);

	readonly sky = $derived.by(() =>
		this.#forcedDark ? DARK_DAY_SKY : skyAt(this.moment, this.#inputs().location ?? null, this.clock)
	);

	readonly #sun = $derived.by(() => {
		const { now, location } = this.#inputs();
		return location ? sunTimes(new Date(now), location) : null;
	});

	/** "Day · sunrise 6:01 am, sunset 8:32 pm". */
	readonly label = $derived.by(() => {
		const name = { dawn: 'Dawn', day: 'Day', dusk: 'Dusk', night: 'Night' }[this.phase];
		const sun = this.#sun;
		if (!sun) return `${name} · set a location in the config for real sunrise and sunset`;
		const timeZone = this.#inputs().timezone;
		const t = (d: Date) => new Intl.DateTimeFormat(undefined, { timeZone, hour: 'numeric', minute: '2-digit' }).format(d);
		return `${name} · sunrise ${t(sun.sunrise)}, sunset ${t(sun.sunset)}`;
	});

	setMode(m: ThemeMode) {
		this.mode = m;
		save(KEYS.themeMode, m);
	}

	/** Apply the theme to the document. Call once while a component initialises. */
	apply() {
		$effect(() => {
			document.documentElement.dataset.theme = this.phase;
		});
		$effect(() => {
			const root = document.documentElement.style;
			const sky = this.sky;
			root.setProperty('--sky-top', sky[0]);
			root.setProperty('--sky-mid', sky[1]);
			root.setProperty('--sky-low', sky[2]);
			// For theme-boot.js, so the next load opens in this theme without a flash.
			if (this.previewMinutes === null) save(KEYS.sky, { theme: this.phase, sky, at: Date.now() });
		});
		// Fade theme changes only after the first one has painted.
		$effect(() => {
			const id = requestAnimationFrame(() =>
				requestAnimationFrame(() => document.documentElement.classList.add('theme-ready'))
			);
			return () => cancelAnimationFrame(id);
		});
	}
}
