// Sunrise/sunset and the time-of-day theme.
//
// Sun position after the standard NOAA/Astronomical Almanac approximation
// (as popularised by suncalc), accurate to about a minute, which is plenty
// for picking a colour scheme.

export type Phase = 'dawn' | 'day' | 'dusk' | 'night';

export interface Location {
	latitude: number;
	longitude: number;
}

export interface SunTimes {
	sunrise: Date;
	sunset: Date;
}

const rad = Math.PI / 180;
const DAY_MS = 86_400_000;
const J1970 = 2_440_588;
const J2000 = 2_451_545;
const J0 = 0.0009;
const OBLIQUITY = rad * 23.4397;
/** Sun's upper limb on the horizon, allowing for refraction. */
const HORIZON = rad * -0.833;

const toDays = (d: Date) => d.valueOf() / DAY_MS - 0.5 + J1970 - J2000;
const fromJulian = (j: number) => new Date((j + 0.5 - J1970) * DAY_MS);

/**
 * Sunrise and sunset for the day containing `date` at `loc`, or `null` when
 * the sun doesn't rise or set that day (polar day or night).
 */
export function sunTimes(date: Date, loc: Location): SunTimes | null {
	const lw = rad * -loc.longitude;
	const phi = rad * loc.latitude;
	const d = toDays(date);

	const n = Math.round(d - J0 - lw / (2 * Math.PI));
	const ds = J0 + lw / (2 * Math.PI) + n;
	const M = rad * (357.5291 + 0.98560028 * ds);
	const C = rad * (1.9148 * Math.sin(M) + 0.02 * Math.sin(2 * M) + 0.0003 * Math.sin(3 * M));
	const L = M + C + rad * 102.9372 + Math.PI;
	const dec = Math.asin(Math.sin(OBLIQUITY) * Math.sin(L));
	const transit = (a: number) => J2000 + a + 0.0053 * Math.sin(M) - 0.0069 * Math.sin(2 * L);

	const cosW = (Math.sin(HORIZON) - Math.sin(phi) * Math.sin(dec)) / (Math.cos(phi) * Math.cos(dec));
	if (cosW < -1 || cosW > 1) return null;
	const w = Math.acos(cosW);
	const noon = transit(ds);
	const set = transit(J0 + (w + lw) / (2 * Math.PI) + n);
	return { sunrise: fromJulian(noon - (set - noon)), sunset: fromJulian(set) };
}

/** How long dawn and dusk last either side of sunrise and sunset. */
const TWILIGHT_MS = 45 * 60_000;

/**
 * The theme phase at `now`. Without a location (or in polar day/night) the
 * sun is assumed to rise at 06:30 and set at 19:30 local time.
 */
export function phaseAt(now: Date, loc: Location | null, wallClock: { hour: number; minute: number }): Phase {
	const times = loc ? sunTimes(now, loc) : null;
	if (times) {
		const t = now.valueOf();
		const rise = times.sunrise.valueOf();
		const set = times.sunset.valueOf();
		if (Math.abs(t - rise) <= TWILIGHT_MS) return 'dawn';
		if (Math.abs(t - set) <= TWILIGHT_MS) return 'dusk';
		return t > rise && t < set ? 'day' : 'night';
	}
	const m = wallClock.hour * 60 + wallClock.minute;
	if (m >= 5 * 60 + 45 && m < 7 * 60 + 15) return 'dawn';
	if (m >= 18 * 60 + 45 && m < 20 * 60 + 15) return 'dusk';
	return m >= 7 * 60 + 15 && m < 18 * 60 + 45 ? 'day' : 'night';
}

// ---- the sky: a background gradient that follows the sun continuously ----

/** Top, middle and bottom colours of the background gradient. */
export type Sky = [top: string, mid: string, low: string];

type Rgb = [number, number, number];
type Lab = [number, number, number];

const hexToRgb = (hex: string): Rgb => {
	const n = parseInt(hex.slice(1), 16);
	return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const toLinear = (c: number) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const fromLinear = (c: number) => 255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);

/** sRGB hex to OKLab, so blends stay vivid instead of going muddy midway. */
function toLab(hex: string): Lab {
	const [r, g, b] = hexToRgb(hex).map(toLinear);
	const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
	const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
	const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
	return [
		0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
		1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
		0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s
	];
}
function fromLab([L, a, b]: Lab): string {
	const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
	const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
	const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
	const rgb = [
		4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
		-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
		-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s
	].map((c) => Math.round(Math.min(255, Math.max(0, fromLinear(c)))));
	return '#' + rgb.map((c) => c.toString(16).padStart(2, '0')).join('');
}
const mix = (a: string, b: string, t: number) => {
	const [x, y] = [toLab(a), toLab(b)];
	return fromLab([0, 1, 2].map((i) => x[i] + (y[i] - x[i]) * t) as Lab);
};

const DEEP_NIGHT: Sky = ['#070b1c', '#0b0f1f', '#0c0c0e'];
/** Daytime in "always dark" mode: a deep blue rather than black, so day still reads as day. */
export const DARK_DAY_SKY: Sky = ['#132a5c', '#0f1a36', '#0c0c0e'];
/** Just under a minute, to put a hard step where the theme flips light/dark. */
const EPS = 0.001;

/**
 * Keyframes in minutes from sunrise (morning) and sunset (evening). The theme
 * flips between light and dark 45 minutes either side of each (see phaseAt),
 * so the sky steps there too: dark skies behind light text and vice versa.
 */
const MORNING: [number, Sky][] = [
	[-180, DEEP_NIGHT],
	[-100, ['#0e1636', '#141832', '#0e0e14']], // first hint of light
	[-45 - EPS, ['#2a2c62', '#4a2f58', '#18141f']], // blue hour, faint plum glow
	[-45, ['#b4b3dd', '#e6cde0', '#f4e6e6']], // pale periwinkle dawn
	[-20, ['#c3bcea', '#f6c5c0', '#f8e2d8']], // rose
	[0, ['#93b0ea', '#ffc29c', '#f8e2d2']], // sunrise: blue above, apricot below
	[25, ['#8fb8f0', '#ffd9b0', '#f7eadb']], // golden morning
	[60, ['#8ab9f1', '#dbe9f6', '#f5efe5']], // the sky turns properly blue
	[120, ['#86b6f1', '#d3e5f8', '#f4efe6']]
];
const NOON: Sky = ['#7fb1f0', '#cfe3f8', '#f3f0ea'];
const EVENING: [number, Sky][] = [
	[-120, ['#86b4ee', '#d9e6f4', '#f5eee3']],
	[-75, ['#9db7e8', '#f7ddb4', '#f6eadb']], // afternoon gold creeps in
	[-45 - EPS, ['#b8a6dc', '#ffc792', '#f8e0cb']], // golden hour
	[-45, ['#3b2a5c', '#7a3a4c', '#1c1420']], // dusk: violet over an ember glow
	[0, ['#2c2052', '#8a3a44', '#1d1420']], // sunset
	[20, ['#241d4c', '#5a2c54', '#18121f']], // afterglow fades to magenta
	[45, ['#18183e', '#2c2244', '#141020']],
	[45 + EPS, ['#111634', '#161731', '#0e0d12']], // night
	[100, ['#0b1128', '#0f1222', '#0c0c0e']],
	[180, DEEP_NIGHT]
];

/**
 * The background gradient at `now`, blended continuously between keyframes
 * anchored on sunrise and sunset. Falls back to 06:30/19:30 wall-clock time
 * like phaseAt.
 */
export function skyAt(now: Date, loc: Location | null, wallClock: { hour: number; minute: number }): Sky {
	const times = loc ? sunTimes(now, loc) : null;
	let t: number; // minutes since sunrise
	let dayLen: number; // minutes from sunrise to sunset
	if (times) {
		t = (now.valueOf() - times.sunrise.valueOf()) / 60_000;
		dayLen = (times.sunset.valueOf() - times.sunrise.valueOf()) / 60_000;
	} else {
		t = wallClock.hour * 60 + wallClock.minute - (6 * 60 + 30);
		dayLen = 13 * 60;
	}
	// Late evening before midnight vs early morning: pick whichever is nearer.
	if (t < -180 && t + 1440 <= dayLen + 180) t += 1440;

	const frames: [number, Sky][] = [
		...MORNING,
		[dayLen / 2, NOON],
		...EVENING.map(([m, s]): [number, Sky] => [dayLen + m, s])
	];
	// Very short days squeeze the keyframes together: keep them in order.
	const keys = frames.filter(([m], i) => frames.slice(0, i).every(([p]) => p < m));

	if (t <= keys[0][0] || t >= keys[keys.length - 1][0]) return DEEP_NIGHT;
	const i = keys.findIndex(([m]) => m > t);
	const [m0, a] = keys[i - 1];
	const [m1, b] = keys[i];
	const k = (t - m0) / (m1 - m0);
	const ease = k * k * (3 - 2 * k); // smoothstep, so keyframes don't show as kinks
	return [mix(a[0], b[0], ease), mix(a[1], b[1], ease), mix(a[2], b[2], ease)];
}

/** "Good morning" etc. by the wall clock. */
export function greeting(hour: number): string {
	if (hour < 5) return 'Up late';
	if (hour < 12) return 'Good morning';
	if (hour < 17) return 'Good afternoon';
	return 'Good evening';
}
