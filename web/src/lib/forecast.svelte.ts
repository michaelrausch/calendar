// The weather forecast for the Today view, refreshed at most every ten minutes
// (the server caches too).

import { api } from './api.ts';
import type { Weather } from './types.ts';

const FRESH = 10 * 60_000;
/** After a failure, try again in a minute rather than on every tick. */
const RETRY = 60_000;

export class Forecast {
	current = $state<Weather | null>(null);
	/** Loading failed and there is no earlier forecast to show. */
	failed = $state(false);
	#at = 0;
	#hasLocation: () => boolean;

	/** `hasLocation`: whether the server has a location to forecast for. */
	constructor(hasLocation: () => boolean) {
		this.#hasLocation = hasLocation;
	}

	/** Fetch the forecast unless the one we have is fresh (or `force`). Never throws. */
	async load(force = false) {
		if (!this.#hasLocation() || (!force && Date.now() - this.#at < FRESH)) return;
		this.#at = Date.now();
		try {
			this.current = await api.weather();
			this.failed = false;
		} catch {
			// Keep any forecast we already have.
			this.failed = !this.current;
			this.#at = Date.now() - FRESH + RETRY;
		}
	}
}
