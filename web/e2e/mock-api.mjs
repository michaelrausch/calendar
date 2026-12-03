// In-memory stand-in for the Rust API, for UI tests and screenshots (npm run mock-api).
// Mirrors the real contract: X-Requested-With on writes, If-Match/409 on edits.
import http from 'node:http';

const cals = [
	{ id: 'personal', name: 'Personal', color: '#2563eb', description: null, components: ['event'], ctag: '1' },
	{ id: 'work', name: 'Work', color: '#e5484d', description: null, components: ['event'], ctag: '1' },
	{ id: 'family', name: 'Family', color: '#30a46c', description: null, components: ['event'], ctag: '1' },
	{ id: 'tasks', name: 'Tasks', color: '#f5a524', description: null, components: ['todo'], ctag: '1' }
];

let n = 0;
const ev = (calendar, title, start, end, extra = {}) => ({
	id: `${calendar}/${++n}.ics/x`, calendar, resource: `${n}.ics`, uid: `u${n}`, recurrence_id: null,
	title, location: null, description: null, start, end, all_day: !start.includes('T'), recurring: false,
	repeat: null, busy: true, status: null, etag: '"e"', ...extra
});

const events = [];
for (const d of ['2026-11-30', '2026-12-02', '2026-12-04']) {
	events.push(ev('work', 'Standup', `${d}T09:00:00`, `${d}T09:15:00`, { recurring: true, recurrence_id: d }));
}
events.push(
	ev('work', 'Design review', '2026-12-01T10:30:00', '2026-12-01T11:30:00', { location: 'Room 4 / https://meet.example.com/abc', description: 'Walk through the new calendar UI.\nBring screenshots.' }),
	ev('personal', 'Lunch with Sam', '2026-12-01T12:30:00', '2026-12-01T13:30:00', { location: 'Ortega Fish Shack' }),
	ev('work', 'Focus: Phase 3', '2026-12-01T14:00:00', '2026-12-01T16:30:00'),
	ev('family', 'School pickup', '2026-12-01T15:00:00', '2026-12-01T15:30:00'),
	ev('personal', 'Climbing', '2026-12-02T18:00:00', '2026-12-02T20:00:00'),
	ev('work', '1:1 with Priya', '2026-12-03T11:00:00', '2026-12-03T11:30:00'),
	ev('work', 'Call with NY office', '2026-12-04T09:00:00', '2026-12-04T10:00:00', { location: 'Zoom' }),
	ev('family', 'Dinner at Mum’s', '2026-12-05T18:30:00', '2026-12-05T21:00:00'),
	ev('personal', 'Farmers market', '2026-12-06T09:00:00', '2026-12-06T10:30:00'),
	ev('work', 'Sprint planning', '2026-12-03T13:00:00', '2026-12-03T14:30:00'),
	ev('personal', 'Gym', '2026-11-30T07:00:00', '2026-11-30T08:00:00'),
	ev('personal', 'Gym', '2026-12-03T07:00:00', '2026-12-03T08:00:00'),
	ev('family', 'Ella’s birthday', '2026-12-03', '2026-12-04'),
	ev('personal', 'Holiday in Wanaka', '2026-12-19', '2026-12-28'),
	ev('family', 'Christmas', '2026-12-25', '2026-12-26', { recurring: true, recurrence_id: '20261225' }),
	ev('work', 'Team offsite', '2026-12-10', '2026-12-12'),
	ev('work', 'Quarterly review', '2026-12-08T10:00:00', '2026-12-08T12:00:00'),
	ev('personal', 'Dentist', '2026-12-09T08:30:00', '2026-12-09T09:30:00'),
	ev('family', 'Carols by candlelight', '2026-12-13T19:00:00', '2026-12-13T21:00:00'),
	ev('work', 'Release 1.0', '2026-12-16', '2026-12-17')
);

const todos = [
	{ title: 'Review PR #42', due: '2026-11-30T23:00:00', priority: 1, status: 'IN-PROCESS', percent: 50, categories: ['work'] },
	{ title: 'Pay rent', due: '2026-12-01', priority: 1, status: 'NEEDS-ACTION', categories: [] },
	{ title: 'Book flights to Queenstown', due: '2026-12-03', priority: 5, status: 'NEEDS-ACTION', categories: ['travel'] },
	{ title: 'Water the plants', due: '2026-12-02', priority: null, status: 'NEEDS-ACTION', categories: [], recurring: true },
	{ title: 'Renew passport', due: '2026-12-15', priority: 9, status: 'NEEDS-ACTION', categories: [] },
	{ title: 'Buy milk', due: null, priority: null, status: 'NEEDS-ACTION', categories: [] },
	{ title: 'Read “The Overstory”', due: null, priority: null, status: 'NEEDS-ACTION', categories: ['books'] }
].map((t, i) => ({ id: `tasks/t${i}.ics`, calendar: 'tasks', resource: `t${i}.ics`, uid: `t${i}`, description: null, location: null, start: null, completed: null, recurring: false, etag: '"e"', percent: null, ...t }));

// Pristine copies, so tests can start from the same data (POST /__reset).
const initial = { events: structuredClone(events), todos: structuredClone(todos) };
const reset = () => {
	events.splice(0, events.length, ...structuredClone(initial.events));
	todos.splice(0, todos.length, ...structuredClone(initial.todos));
};

const json = (res, body) => {
	res.writeHead(200, { 'content-type': 'application/json' });
	res.end(JSON.stringify(body));
};

const send = (res, status, body) => {
	res.writeHead(status, { 'content-type': 'application/json' });
	res.end(body === undefined ? '' : JSON.stringify(body));
};
const readBody = (req) =>
	new Promise((r) => {
		let b = '';
		req.on('data', (c) => (b += c));
		req.on('end', () => r(b ? JSON.parse(b) : {}));
	});
// Mirror the real API's all-day rule: date-only strings.
const norm = (s) => (s.length === 16 ? `${s}:00` : s);
let etagN = 1;
// Whether a calendar server is connected (the connect screen shows when it isn't).
let connected = true;
// First-run questions answered, and where they stand with paying: free | trial | subscribed | locked.
let onboarded = true;
let access = 'free';

http
	.createServer(async (req, res) => {
		const url = new URL(req.url, 'http://x');
		if (url.pathname === '/__reset' && req.method === 'POST') {
			reset();
			connected = true;
			onboarded = true;
			access = 'free';
			return send(res, 204);
		}
		// Test hook: set up a person who hasn't onboarded, or whose billing is in some state.
		if (url.pathname === '/__state' && req.method === 'POST') {
			const body = await readBody(req);
			if ('onboarded' in body) onboarded = body.onboarded;
			if ('access' in body) access = body.access;
			return send(res, 204);
		}
		if (url.pathname === '/api/settings' && req.method === 'PUT') {
			const body = await readBody(req);
			if (!body.timezone) return send(res, 400, { error: 'bad time zone' });
			onboarded = true;
			return send(res, 204);
		}
		if (url.pathname === '/api/billing' && req.method === 'GET') {
			return json(res, {
				enabled: access !== 'free',
				access,
				// Nine days after the fixed clock the specs use (1 Dec 2026, 10:00 Auckland).
				until: access === 'trial' ? Date.parse('2026-12-10T10:00:00+13:00') / 1000 : null,
				status: access === 'subscribed' ? 'active' : null,
				client_token: null,
				sandbox: true
			});
		}
		if (url.pathname === '/auth/info') return json(res, { signups: true, terms_url: 'https://example.com/terms', privacy_url: 'https://example.com/privacy' });
		if (url.pathname === '/api/profile' && req.method === 'DELETE') return send(res, 204);
		if (url.pathname === '/api/billing/checkout' && req.method === 'POST') return json(res, { url: '/?_ptxn=txn_test' });
		if (url.pathname === '/api/billing/portal' && req.method === 'POST') return json(res, { url: '/?portal=1' });
		// Test hook: start from a signed-in person with no calendar server connected.
		if (url.pathname === '/__unconnect' && req.method === 'POST') {
			connected = false;
			return send(res, 204);
		}
		if (url.pathname === '/api/account' && req.method === 'PUT') {
			const body = await readBody(req);
			if (!body.url || !body.username || !body.password) return send(res, 400, { error: 'enter the server address, username and password' });
			if (body.password !== 'good') {
				return send(res, 400, { error: 'The server rejected that username or password. Services like iCloud, Fastmail and Google need an app-specific password, not your usual one.' });
			}
			connected = true;
			return send(res, 200, { url: `https://${body.url}/`, username: body.username, calendars: ['Personal', 'Work'] });
		}
		const tm =url.pathname.match(/^\/api\/todos\/([^/]+)(?:\/([^/]+))?(\/complete)?$/);
		if (tm && req.method !== 'GET') {
			if (!req.headers['x-requested-with']) return send(res, 403, { error: 'csrf' });
			const [, cal, resource, complete] = tm;
			const body = await readBody(req);
			const saved = (t) => ({ calendar: t.calendar, resource: t.resource, uid: t.uid, etag: t.etag });
			if (req.method === 'POST' && !resource) {
				if (!body.title?.trim()) return send(res, 400, { error: 'a task needs a title' });
				const i = todos.length;
				const t = { id: `${cal}/new${i}.ics`, calendar: cal, resource: `new${i}.ics`, uid: `new${i}`, title: body.title, description: null, location: null, start: null, due: body.due ? norm(body.due) : null, priority: body.priority || null, status: 'NEEDS-ACTION', percent: null, completed: null, categories: [], recurring: false, etag: `"t${etagN++}"` };
				todos.push(t);
				return send(res, 201, saved(t));
			}
			const idx = todos.findIndex((t) => t.calendar === cal && t.resource === resource);
			if (idx < 0) return send(res, 404, { error: 'not found' });
			const t = todos[idx];
			if (req.headers['if-match'] !== t.etag) return send(res, 409, { error: 'changed elsewhere' });
			if (req.method === 'DELETE') {
				todos.splice(idx, 1);
				return send(res, 204);
			}
			t.etag = `"t${etagN++}"`;
			if (complete) {
				if (body.done && t.recurring && t.due) {
					// Stand-in for the real rule: move on three days.
					const d = new Date(`${t.due.slice(0, 10)}T00:00:00Z`);
					d.setUTCDate(d.getUTCDate() + 3);
					t.due = d.toISOString().slice(0, 10) + t.due.slice(10);
					return send(res, 200, { ...saved(t), result: 'advanced', next_due: t.due });
				}
				t.status = body.done ? 'COMPLETED' : 'NEEDS-ACTION';
				t.completed = body.done ? '2026-12-01T10:00:00' : null;
				return send(res, 200, { ...saved(t), result: body.done ? 'completed' : 'reopened', next_due: null });
			}
			if ('title' in body) t.title = body.title;
			if ('description' in body) t.description = body.description || null;
			if ('due' in body) t.due = body.due ? norm(body.due) : null;
			if ('priority' in body) t.priority = body.priority || null;
			if (body.calendar) t.calendar = body.calendar;
			t.id = `${t.calendar}/${t.resource}`;
			return send(res, 200, saved(t));
		}
		const m = url.pathname.match(/^\/api\/events\/([^/]+)(?:\/([^/]+))?$/);
		if (m && req.method !== 'GET') {
			if (!req.headers['x-requested-with']) return send(res, 403, { error: 'csrf' });
			const [, cal, resource] = m;
			const body = await readBody(req);
			if (req.method === 'POST') {
				const o = ev(cal, body.title ?? '', norm(body.start), norm(body.end), { location: body.location || null, description: body.description || null, etag: `"e${etagN++}"` });
				events.push(o);
				return send(res, 201, { calendar: cal, resource: o.resource, uid: o.uid, etag: o.etag });
			}
			const idx = events.findIndex((o) => o.calendar === cal && o.resource === resource);
			if (idx < 0) return send(res, 404, { error: 'not found' });
			if (req.headers['if-match'] !== events[idx].etag) return send(res, 409, { error: 'changed elsewhere' });
			if (req.method === 'DELETE') {
				events.splice(idx, 1);
				return send(res, 204);
			}
			const o = events[idx];
			for (const k of ['title', 'location', 'description']) if (k in body) o[k] = body[k] || (k === 'title' ? '' : null);
			if (body.start) Object.assign(o, { start: norm(body.start), end: norm(body.end), all_day: !body.start.includes('T') });
			if (body.calendar) o.calendar = body.calendar;
			o.etag = `"e${etagN++}"`;
			o.id = `${o.calendar}/${o.resource}/x`;
			return send(res, 200, { calendar: o.calendar, resource: o.resource, uid: o.uid, etag: o.etag });
		}
		if (url.pathname === '/api/me') return json(res, { connected, onboarded, name: 'Michael Rausch', email: 'me@example.com', timezone: 'Pacific/Auckland', location: { latitude: -41.29, longitude: 174.78 }, shortcuts: [
			{ name: 'Outlook', url: 'https://outlook.live.com/mail/', color: '#0f6cbd' },
			{ name: 'Proton Mail', url: 'https://mail.proton.me/', color: '#6d4aff' },
			{ name: 'Messenger', url: 'https://www.messenger.com/', color: '#0a7cff' }
		] });
		if (url.pathname === '/api/calendars') return json(res, cals);
		if (url.pathname === '/api/weather') {
			// Open-Meteo's shape, for 1–3 Dec 2026 in Auckland.
			const days = ['2026-12-01', '2026-12-02', '2026-12-03'];
			const hours = days.flatMap((d) => Array.from({ length: 24 }, (_, h) => `${d}T${String(h).padStart(2, '0')}:00`));
			return json(res, {
				current: { time: '2026-12-01T10:00', temperature_2m: 17.4, apparent_temperature: 16.1, relative_humidity_2m: 64, weather_code: 2, is_day: 1, wind_speed_10m: 18.2, precipitation: 0 },
				hourly: {
					time: hours,
					temperature_2m: hours.map((_, i) => 12 + 6 * Math.sin(((i % 24) - 9) / 4)),
					weather_code: hours.map((_, i) => [0, 1, 2, 3, 61, 80][i % 6]),
					precipitation_probability: hours.map((_, i) => (i * 7) % 60),
					is_day: hours.map((_, i) => (i % 24 >= 6 && i % 24 < 21 ? 1 : 0))
				},
				daily: {
					time: days,
					weather_code: [2, 61, 0],
					temperature_2m_max: [21, 18, 23],
					temperature_2m_min: [12, 11, 13],
					precipitation_probability_max: [10, 70, 0],
					sunrise: days.map((d) => `${d}T05:47`),
					sunset: days.map((d) => `${d}T20:49`),
					uv_index_max: [7.2, 4.1, 8.0]
				}
			});
		}
		if (url.pathname === '/api/events') {
			const s = url.searchParams.get('start'), e = url.searchParams.get('end');
			const ids = (url.searchParams.get('calendars') ?? '').split(',');
			return json(res, events.filter((o) => ids.includes(o.calendar) && o.start < e && o.end > s));
		}
		if (url.pathname === '/api/todos') {
			const all = url.searchParams.get('status') === 'all';
			return json(res, todos.filter((t) => all || (t.status !== 'COMPLETED' && t.status !== 'CANCELLED')));
		}
		res.writeHead(404).end();
	})
	.listen(Number(process.env.PORT ?? 8099), '127.0.0.1');
