// WMO weather codes (as Open-Meteo reports them) → words and an icon kind.

export type WeatherKind = 'clear' | 'partly' | 'cloudy' | 'fog' | 'drizzle' | 'rain' | 'snow' | 'storm';

const CODES: Record<number, [string, WeatherKind]> = {
	0: ['Clear', 'clear'],
	1: ['Mostly clear', 'partly'],
	2: ['Partly cloudy', 'partly'],
	3: ['Overcast', 'cloudy'],
	45: ['Foggy', 'fog'],
	48: ['Freezing fog', 'fog'],
	51: ['Light drizzle', 'drizzle'],
	53: ['Drizzle', 'drizzle'],
	55: ['Heavy drizzle', 'drizzle'],
	56: ['Freezing drizzle', 'drizzle'],
	57: ['Freezing drizzle', 'drizzle'],
	61: ['Light rain', 'rain'],
	63: ['Rain', 'rain'],
	65: ['Heavy rain', 'rain'],
	66: ['Freezing rain', 'rain'],
	67: ['Freezing rain', 'rain'],
	71: ['Light snow', 'snow'],
	73: ['Snow', 'snow'],
	75: ['Heavy snow', 'snow'],
	77: ['Snow grains', 'snow'],
	80: ['Showers', 'rain'],
	81: ['Showers', 'rain'],
	82: ['Heavy showers', 'rain'],
	85: ['Snow showers', 'snow'],
	86: ['Heavy snow showers', 'snow'],
	95: ['Thunderstorms', 'storm'],
	96: ['Thunderstorms with hail', 'storm'],
	99: ['Thunderstorms with hail', 'storm']
};

export function describeWeather(code: number): { label: string; kind: WeatherKind } {
	const [label, kind] = CODES[code] ?? ['Unknown', 'cloudy'];
	return { label, kind };
}

/** "3 pm" from a local `YYYY-MM-DDTHH:MM`. */
export function hourLabel(local: string): string {
	const h = Number(local.slice(11, 13));
	return new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).format(new Date(2000, 0, 1, h));
}

export const degrees = (t: number) => `${Math.round(t)}°`;
