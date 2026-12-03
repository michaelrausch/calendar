# calendar

A self-hosted web calendar for your own [Radicale](https://radicale.org) server. You sign in with any OpenID Connect provider ([Auth0](https://auth0.com), [PocketID](https://pocket-id.org)…), and it can optionally use Claude for AI features.

Radicale is a small, dependable CalDAV server with no real interface for day-to-day use. This app gives it one: a calendar and task manager in the browser, built around a **Today** view. It reads and writes your Radicale collections directly, so your phone's CalDAV apps (iOS Calendar and Reminders, DAVx⁵, Tasks.org, Thunderbird) keep syncing the same data.

## Who it's for

People who already self-host, or want to, and who:

- **run Radicale** (or plan to) and want a good web UI for it instead of a separate hosted calendar,
- **use an OpenID Connect provider** (PocketID, Auth0, or others) for sign-in, so the app has no passwords of its own,
- **want their own calendar on their own server**: the owner (set under `[owner]` in the config) can always log in. Other people can log in only if you turn on `signups` or add them to the database by hand (see [Storage and users](#storage-and-users)),
- **might like AI help** with their schedule, but want it off by default, with the option to switch it on using their own Claude API key.

You run it as one small container (a Rust binary that also serves the built web app) next to Radicale and your identity provider, usually behind your existing reverse proxy.

## What it does

- **Today view:** what's left of the day with a live "now" line, back-to-back and overlapping events, weather and sunrise/sunset ([Open-Meteo](https://open-meteo.com), no key needed), tasks due, tomorrow at a glance, and your own quick-launch shortcuts.
- **Calendar views:** day, week, month and agenda. Click or drag to create, drag to move or resize, and use keyboard shortcuts for everything.
- **Tasks:** due dates, priorities, tags, subtasks, repeats and reminders. All of it is stored as standard iCalendar (RRULE, RELATED-TO, CATEGORIES, VALARM), so phone apps show it too. Quick-add understands plain text such as `Bins every thu` or `Pay rent monthly #bills !high`.
- **Sharing:** turn on a public link for a single event. People who open it get a page with add-to-calendar buttons and an `.ics` download, and you can turn the link off again.
- **Safe edits:** every write uses ETags, so a change made on your phone in the meantime causes a conflict instead of being overwritten. Alarms, attendees and other clients' properties are kept.
- **Theme:** the background follows the real sky (dawn, day, dusk, night) at your location. The layout works on phones as well as desktops.
- **AI (optional, Claude):** turn a sentence or a pasted email into events, get a short daily briefing, chat with an assistant that *proposes* changes for you to apply, suggest free times, draft notes and break tasks into steps. See [AI features](#ai-features-optional).

## Requirements

- A **Radicale** server, with a user that has at least one event calendar (and a task list if you want tasks).
- An **OpenID Connect provider**: an Auth0 tenant, or a self-hosted one such as PocketID.
- **Docker**, or Rust and Node.js to build it yourself.
- Optional: a **Claude API key** for the AI features.

## Deploying with Docker

1. **Create a client in your identity provider.** Make an OIDC client with the callback URL `<public_url>/auth/callback`, and copy its client ID and secret. See [Auth0](#auth0) below if that's your provider.
2. **Write the config.** Run `cp config.example.toml config.toml`, then fill in your Radicale URL and credentials, the OIDC issuer and client, `public_url`, `timezone`, and who the owner is (`[owner]` `subject` or `email`).
   - If you don't know your user ID (`sub`) yet, set `owner.email`, or just try a login: the denied attempt logs the `sub` it saw.
   - Any value can also be set as an environment variable `CALENDAR__<SECTION>__<KEY>`, and secrets can be read from files (`password_file`, `client_secret_file`, `api_key_file`).
3. **Start it:**
   ```sh
   docker compose up -d
   ```
   It listens on `http://localhost:4557`. Put it behind your reverse proxy and set `public_url` to the address you open in the browser. Cookies are marked Secure when that address is https.

### Auth0

1. In the Auth0 dashboard, create an application of type **Regular Web Application**.
2. Under **Allowed Callback URLs** add `<public_url>/auth/callback`; under **Allowed Logout URLs** add `<public_url>/`.
3. Copy the domain, client ID and client secret into the config. The issuer is `https://<your-domain>/` **with the trailing slash**.
4. To let people sign up, set `signups = true`, and enable your sign-up methods (database and/or social connections) in Auth0. New accounts need a verified email: Auth0's database connections send the verification message, and the app asks the person to sign in again afterwards. Signing out also ends the Auth0 session.

Each Auth0 identity is its own account here, so one person who signs up with two different methods gets two accounts unless you link them in Auth0.

## Storage and users

Users, their calendar accounts, settings and login sessions are kept in a SQLite file (`[database] path`, default `calendar.db`; `/data/calendar.db` on a volume in Docker). Logins therefore survive restarts. Back it up with `sqlite3 calendar.db "VACUUM INTO 'backup.db'"`.

- Calendar-server passwords are **encrypted** in the database with `security.encryption_key` (generate one with `openssl rand -base64 32`). Keep the key with your backups but apart from the database file.
- Servers other than the owner's must be on the public internet (see `security.allow_private_hosts`), so nobody can aim the server at your private network.
- The **owner** is created from the config (`[owner]`). The `[radicale]` section is copied into the owner's calendar account the first time it's needed, and later edits to it don't change the saved account.
- The **Signal bot** belongs to the owner alone.
- **Public share links** open the calendar of whoever made them: sharing records the link in the database's `shares` table. Links made before that table existed (by the owner) keep working.
- With `signups = true`, anyone who signs in with a verified email gets a `users` row automatically. They have no calendar account until they connect one (not built yet), so for now they can sign in but see nothing.
- Otherwise, to let someone else in, insert a `users` row with their identity-provider subject and a `caldav_accounts` row (`user_id`, `url`, `username`, `password`). Each person sees only their own account.

## Charging for it (optional)

To run it as a paid service, add a `[billing]` section (see `config.example.toml`)
and set up [Paddle](https://www.paddle.com/) as described there. Paddle is the
merchant of record, so it takes payments, handles VAT and runs the customer
portal. The app only does three things with it:

- **Subscribe**: the app asks Paddle for a transaction for your price, tagged
  with the person's id, and sends them to its checkout link, which is your own
  page (Paddle's *default payment link*); Paddle.js opens the payment form there.
- **Webhooks**: `POST /webhooks/paddle` receives Paddle's `subscription.*` events,
  checks the `Paddle-Signature` (HMAC-SHA256 over `timestamp:body`), and stores
  the subscription's status. Duplicates and out-of-order deliveries are harmless.
  Add the destination in Paddle and use its secret as `webhook_secret`.
- **Billing**: a button in the app opens Paddle's portal for changing cards,
  invoices and cancelling.

Everyone gets `trial_days` (default 14) free from sign-up. After that, calendar
requests answer `402 Payment Required` and the app shows a subscribe screen;
nothing is deleted, and signing out, disconnecting and paying still work.
`active`, `trialing` and `past_due` subscriptions keep access (Paddle retries a
failed card; the app shows an "Update payment" button), `paused` and `canceled`
do not. The owner is never charged, and without `[billing]` nobody is.

New accounts are also asked for their time zone (and, optionally, where they
are) before the calendar first opens.

## Running it for other people

Beyond billing, a few things matter once strangers sign up:

- **Limits**: AI requests cost money, so everyone but the owner is limited to 12
  a minute and `ai.daily_limit` (default 200) a day; over that, the API answers
  `429`. Connecting a calendar server is limited to 10 attempts per 10 minutes.
- **Leaving**: *Account* in the top bar has **Download my data**
  (`GET /api/export`: profile, settings, the calendar server's address and
  username (never the password), share links, subscription status) and
  **Delete account** (`DELETE /api/profile`). Deleting ends any Paddle
  subscription first (if that fails, nothing is deleted), then removes the
  account, settings, share links and session. Events and tasks live on the
  person's own calendar server and aren't touched. The owner's account can't be
  deleted this way.
- **Legal**: set `[legal]` links to your terms and privacy policy; the sign-in
  page shows them. You need to write these yourself.
- **Monitoring**: `/healthz` returns `503` when the database can't be reached,
  so point an uptime monitor or load balancer at it. Logs are structured
  (`RUST_LOG=info`); sign-ups, connections, deletions and Paddle failures are logged.
- **Backups**: everything is in one SQLite file (`database.path`). Back it up
  with `sqlite3 calendar.db ".backup backup.db"` rather than copying the live file.

## Running from source

1. Follow steps 1 and 2 above.
2. **Start a Radicale for development (optional):**
   ```sh
   docker compose -f dev/docker-compose.yml up -d
   ./dev/seed.sh            # creates "Personal" (events) and "Tasks" (todos) for user dev/dev
   ./dev/sample-data.sh     # optional: sample events and tasks
   ```
3. **Build the frontend and run the server.** The Rust server serves the built app:
   ```sh
   (cd web && npm install && npm run build)
   cargo run
   ```
   Then open `public_url` (default `http://localhost:8080`).

### Developing the frontend

Run `cargo run` and, in another terminal, `cd web && npm run dev`.
Vite (on port 5173) proxies `/api` and `/auth` to the backend.

Set `public_url = "http://localhost:5173"` while developing, and register `http://localhost:5173/auth/callback` in your identity provider. This way the login round-trip comes back through Vite.

The backend is Rust (axum) and the frontend is Svelte. See [PLAN.md](PLAN.md) for the design and phases.

## Using it

Keyboard shortcuts:

| Key | Action |
|---|---|
| `←` / `→` | Previous / next period |
| `H` | Today overview (the default view: schedule, weather, tasks due) |
| `T` | Jump to today in the calendar views |
| `D` / `W` / `M` / `A` | Day, week, month or agenda view |
| `R` | Refresh |
| `N` or `C` | New event |
| `E` | Edit the open event |
| `⌘K` / `Ctrl+K` (or `/`) | Open or close the assistant (AI), or use the ✦ button in the bottom-right corner |
| `1`–`9` | Open a shortcut (on the Today view) |
| `⌘↵` / `Ctrl+↵` | Save in the editor |

To create an event, click or drag across empty time. Drag events to move them, and drag their bottom edge to resize.

Tasks can repeat, have subtasks, tags and reminders. Your phone does the reminding. Quick-add understands them:

| Type | Gets |
|---|---|
| `Pay rent monthly #bills !high` | due today, repeats monthly, tagged *bills*, high priority |
| `Bins every thu` | weekly on Thursdays, first due this Thursday |
| `Gym every mon, wed and fri 6pm` | three days a week at 6 pm |
| `Payslip fortnightly`, `every 3 days`, `every weekday`, `yearly` | as written |

### AI features (optional)

Add an `[ai]` section to the config with a Claude API key (see `config.example.toml`) to turn these on. Without it, the AI parts of the interface don't appear.

- **New (`N`):** the new-event editor has a ✦ box at the top. Describe the event in your own words ("lunch with Sam thu 12:30 at Floriditas") or paste an email or booking confirmation, press Enter, and the form fills in for you to check. If the text holds several events or tasks, you get a list to review and add from instead.
- **Briefing:** a few sentences on the Today view about what's left of the day: tight spots, free time, tasks due and the weather. It is cached on the server (and in the browser, so it shows at once), and only rewritten when the day's events or tasks change, the part of the day changes, or the day's weather changes in a way that matters.
- **Assistant (`⌘K` / `Ctrl+K`, `/`, or the ✦ button in the corner):** a Spotlight-style bar over the page; the conversation grows below it, and Esc closes it (the chat is kept until you press New chat). Ask about your schedule, or ask for changes ("move my Friday meetings to next week"). It reads the calendar on the server, but it only *proposes* changes, as cards. A change is made only when you press Apply. Changes go through the normal API with the item's ETag, so an item that changed in the meantime gives a conflict instead of being overwritten.
- **Event editor:** *Suggest times* finds free slots in the week and picks good ones, leaving room for travel. *Write* drafts the notes, for example before you share an event.
- **Task editor:** *Break into steps* suggests subtasks with due dates, which you can add as tasks.

**Privacy:** each feature sends only what it needs to Anthropic's API. For example, the briefing sends today's and tomorrow's events, the tasks due and the weather. Without `[ai]`, nothing about your calendar leaves your server. The weather lookup sends only the configured coordinates to Open-Meteo.

## API

| Method | Path | |
|---|---|---|
| GET | `/auth/login` | Redirects to the identity provider. `?signup=1` opens its signup form (Auth0) when signups are on |
| GET | `/auth/callback` | Where the provider sends you back after login |
| POST | `/auth/logout` | Needs the `X-Requested-With` header. Returns `{redirect}`: where to send the browser to end the provider's session too, or `null` |
| GET | `/api/me` | `{name, email, timezone, location, shortcuts, ai, connected}`; `connected` is false until the user has a calendar account (other calendar routes then return 409) |
| GET | `/api/account` | `{connected, url?, username?}`: the user's calendar server (never the password) |
| PUT | `/api/account` | Connect a CalDAV server: `{url, username, password}`. `url` may be a bare domain (`/.well-known/caldav` is tried). Tests the login by listing calendars and saves it only if that works; replaces any earlier account. Returns `{url, username, calendars: [name]}`. Limited to 10 attempts per 10 minutes. |
| DELETE | `/api/account` | Disconnect it |
| PUT | `/api/settings` | `{timezone, location?}`: the first-run questions (an IANA zone; `location` is `{latitude, longitude}`) |
| GET | `/api/billing` | `{enabled, access, until, status, client_token, sandbox}`; `access` is `free`, `trial`, `subscribed` or `locked` |
| POST | `/api/billing/checkout` | `{url}` that opens Paddle's payment form |
| POST | `/api/billing/portal` | `{url}` of Paddle's customer portal (needs a subscription) |
| GET | `/api/export` | A JSON download of what the service holds about you |
| DELETE | `/api/profile` | Delete your account (cancels any subscription first) |
| GET | `/auth/info` | Public: `{signups, terms_url, privacy_url}` for the sign-in page |
| POST | `/webhooks/paddle` | Paddle's notifications. Public: authenticated by `Paddle-Signature`, not by session |
| GET | `/api/calendars` | `[{id, name, color, description, components: ["event"\|"todo"], ctag}]` |
| GET | `/api/events?start=&end=[&calendars=a,b]` | Occurrences with repeating events expanded, in the configured zone. Range up to 400 days. |
| GET | `/api/todos?[calendars=a,b][&status=open\|all]` | Tasks, sorted by due date, then priority, then title |
| POST | `/api/events/{calendar}` | Create. Body: `{title, location?, description?, start, end}`. Returns `201 {calendar, resource, uid, etag}`. |
| PATCH | `/api/events/{calendar}/{resource}` | Change only the fields given; `""` clears a text field. Body may include `start` and `end` (both or neither) and `calendar` (move to another calendar). Needs `If-Match`. |
| DELETE | `/api/events/{calendar}/{resource}` | Delete. Needs `If-Match`. |
| POST | `/api/events/{calendar}/{resource}/share` | Turn on the event's public link (keeps an existing one). Needs `If-Match`. Returns the saved item plus `url`. |
| DELETE | `/api/events/{calendar}/{resource}/share` | Turn the public link off; links already sent stop working. Needs `If-Match`. |
| POST | `/api/todos/{calendar}` | Create a task. Body: `{title, description?, due?, priority?, repeat?, categories?, parent?, reminders?}`: `repeat` is an RRULE value (`FREQ=WEEKLY;BYDAY=MO`), `parent` a task UID, `reminders` minutes before the due time. Repeat and reminders need a due date. Returns `201 {calendar, resource, uid, etag}`. |
| PATCH | `/api/todos/{calendar}/{resource}` | Change only the fields given; `due: ""` clears the due date, `priority: 0` clears the priority. `calendar` moves it to another list. Needs `If-Match`. |
| POST | `/api/todos/{calendar}/{resource}/complete` | Body `{done}`. Returns the saved item plus `result` (`completed`, `reopened` or `advanced`, for a repeating task moved to its next date) and `next_due`. Needs `If-Match`. |
| DELETE | `/api/todos/{calendar}/{resource}` | Delete. Needs `If-Match`. |
| GET | `/api/weather` | Open-Meteo forecast for `[location]` (current, hourly, 3 days), cached 10 minutes |
| GET | `/e/{calendar}/{event}/{token}` | **Public**: the share page for one event, with add-to-calendar buttons |
| GET | `/e/{calendar}/{event}/{token}/event.ics` | **Public**: that event as an `.ics` file (no alarms, attendees or private properties) |
| POST | `/api/ai/parse` | Body `{text}`. Returns `{events: [{title, location, description, calendar, all_day, start, end}], todos: [{title, description, calendar, due, priority}]}` (`""`/`0` = not given). Saves nothing. |
| GET | `/api/ai/briefing` | `{text}`: the Today view's summary (cached) |
| POST | `/api/ai/chat` | Body `{conversation?, message, applied?, skipped?}`. Returns `{conversation, reply, actions: [{id, kind, summary, calendar, resource, etag, body}]}`. The actions are proposals that the client applies with the matching write call. |
| POST | `/api/ai/suggest-times` | Body `{title, location?, duration_minutes, from?, days?}`. Returns `{suggestions: [{start, end, reason}]}`, all inside free time |
| POST | `/api/ai/breakdown` | Body `{title, description?, due?}`. Returns `{steps: [{title, due, priority}]}` |
| POST | `/api/ai/describe` | Body `{title, location?, start, end, description?}`. Returns `{description}` |
| GET | `/healthz` | Health check |

- **Times** are wall-clock values in the configured zone: `YYYY-MM-DD` for all-day values, `YYYY-MM-DDTHH:MM:SS` otherwise.
- **CSRF protection:** requests that change data must send an `X-Requested-With` header.
- **Not logged in:** `/api/*` returns `401`.
- **Edits and deletes** must send the item's `etag` (from the listing) as `If-Match`.
  - Without it the API returns `428`.
  - If the item changed elsewhere since you loaded it, the API returns `409`.
- **Repeating events:** for now, only their text and calendar can be changed. Retiming a series or a single occurrence comes in Phase 5.
- **What edits preserve:** an edit rewrites only the fields it changes. Alarms, attendees and other clients' properties are kept.
- **Time zones on write:** saved times carry the configured zone's `TZID`, with a VTIMEZONE block generated from the tz database.

## Tests

```sh
cargo test                                     # unit + integration tests (Radicale and the identity provider mocked)
UPDATE_SNAPSHOTS=1 cargo test                  # rewrite tests/snapshots/ after an intended output change (review the diff)
cargo test --test radicale_live -- --ignored   # against a real Radicale loaded by dev/seed.sh and dev/sample-data.sh
cd web && npm run check                        # Svelte/TypeScript type-check
cd web && npm run test:e2e                     # UI tests in Chrome against an in-memory mock API (e2e/mock-api.mjs)
```
