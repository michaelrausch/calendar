# Calendar web UI: plan

A web interface for viewing and managing events and tasks (VEVENT and VTODO) in a Radicale calendar server.
It has a Rust backend (axum) and a Svelte frontend, and it logs in through PocketID (OIDC).

## Scope

- **One user only.** Only the PocketID account named in the config can log in.
- **One time zone**, set in the config (for example `Pacific/Auckland`). Everything is shown in that zone.
- **Events and tasks** (VEVENT and VTODO).
- **Not included for now:** calendars shared by other users, multiple users, and a time zone picker.

## Architecture

```
Browser (Svelte SPA) ──JSON──▶ Rust backend (axum) ──CalDAV (service creds)──▶ Radicale
        │                         │ serves embedded SPA
        └──── OIDC redirect ────▶ PocketID
```

- **Radicale is the only place data is stored.** The app has no database, so phone and desktop clients keep syncing as before.
- **Logging in to the app and reaching Radicale are separate.**
  - You log in to the app through PocketID.
  - The backend talks to Radicale with one fixed service account from the config. Radicale should only be reachable by the backend (localhost or a private network), or by your other clients through its own login.
- **One binary to deploy.** The built Svelte app is embedded in the Rust binary with `rust-embed`.

## Configuration

Settings are read from a TOML file. Any of them can be overridden with an environment variable.

```toml
listen = "127.0.0.1:8080"
public_url = "https://cal.example.com"   # used for OIDC redirect URI
timezone = "Pacific/Auckland"

[radicale]
url = "http://127.0.0.1:5232"
username = "michael"
password_file = "/run/secrets/radicale"   # or RADICALE_PASSWORD env

[oidc]
issuer = "https://id.example.com"         # PocketID
client_id = "..."
client_secret_file = "/run/secrets/oidc"
allowed_subject = "..."                   # or allowed_email (must be verified)
```

## Backend (Rust)

**Crates:** `axum`, `tokio`, `reqwest`, `quick-xml`, `icalendar`, `rrule`, `chrono`, `chrono-tz`, `openidconnect`, `tower-sessions`, `serde`, `toml`, `tracing`, `rust-embed`.

### Modules

#### `config`
Loads the settings above and checks them when the server starts.

#### `auth`: logging in through PocketID (OIDC)

1. **Discovery.** At startup, the backend reads the issuer's discovery document (`/.well-known/openid-configuration`).
2. **Starting a login.** `GET /auth/login` creates a login request with PKCE, a `state` value and a `nonce`. It stores these in the session and redirects to PocketID.
3. **Callback.** `GET /auth/callback` exchanges the code for tokens and verifies the ID token. It checks that the `sub` (or a verified email) matches the allowed user. Then it gives the session a new ID and marks it as logged in.
4. **Logout.** `POST /auth/logout` clears the session. Logging out of PocketID itself as well is deferred to Phase 7.
5. **Sessions.**
   - Sessions use `tower-sessions` with an HttpOnly, Secure, `SameSite=Lax` cookie.
   - Sessions are kept in memory, so you have to log in again after a restart. That's fine for one user, and a file or SQLite store can be swapped in later.
6. **Protecting changes.** Every request that changes data must send the `X-Requested-With` header. Together with `SameSite=Lax`, this blocks cross-site request forgery (CSRF).
7. **Rejecting logged-out requests.** Middleware on `/api/*` returns `401` when there is no logged-in session.

#### `caldav`: the client that talks to Radicale

- **Finding your calendars:**
  - Look up the principal and its calendar home with `PROPFIND`.
  - List the calendars there with `PROPFIND` at depth 1.
  - Read each calendar's name, colour, `getctag` and `supported-calendar-component-set`. The last one says whether it holds events, tasks or both.
- **Reading:** `REPORT calendar-query` filtered by component type (VEVENT or VTODO), with an optional date range.
- **Creating:** `PUT <uid>.ics` with `If-None-Match: *`.
- **Updating:** `PUT` with `If-Match: <etag>`.
- **Deleting:** `DELETE` with `If-Match: <etag>`.
- **Managing calendars:**
  - Create one with `MKCALENDAR`, choosing whether it holds events or tasks.
  - Rename or recolour one with `PROPPATCH`.
  - Remove one with `DELETE`.
- **Conflicts:** when Radicale answers `412 Precondition Failed`, the API returns `409 Conflict`.

#### `ical`: converting iCalendar data to and from the API's format

- **Edit the original, don't rebuild it.** Changes are made to the parsed original component, so unknown fields survive: alarms, attendees, `X-` properties and data from Apple or Thunderbird.
- **Reading times:** times arrive as UTC, as `TZID=` times or as floating times. All of them are converted to the configured zone.
- **Writing times:**
  - Times are saved as `DTSTART;TZID=<zone>`, and a VTIMEZONE block for the zone is added to the file.
  - The VTIMEZONE text is bundled for the configured zone (taken from tzurl.org at build time), so other clients read the times correctly.
  - All-day items are saved as `VALUE=DATE`.

#### `recurrence`
Turns repeating events into the actual occurrences in the requested date range. It handles repeat rules (RRULE), extra dates (RDATE), excluded dates (EXDATE) and individually changed occurrences (RECURRENCE-ID overrides).

#### `api`
The JSON handlers.

### API

> This is the target design. What exists today is listed in the README's API table
> (for example, edits use `PATCH`, and calendar management isn't built yet).

Times in the API are local times in the configured zone, written like `2026-12-01T09:00`. All-day items use plain dates like `2026-12-01`.

```
GET    /auth/login | /auth/callback      POST /auth/logout
GET    /api/me                           → {name, email, timezone}

GET    /api/calendars                    → [{id, name, color, components:[event|todo], ctag}]
POST   /api/calendars                    {name, color, components}
PATCH  /api/calendars/:cal               {name?, color?}
DELETE /api/calendars/:cal

GET    /api/events?start=&end=&cal=      → expanded occurrences
GET    /api/events/:cal/:uid             → full event + etag
POST   /api/events/:cal
PUT    /api/events/:cal/:uid             If-Match, {scope: all|this|following, recurrence_id?}
DELETE /api/events/:cal/:uid             If-Match, ?scope=&recurrence_id=

GET    /api/todos?cal=&status=open|all   → [{uid, cal, summary, due, start, priority,
                                             status, percent, completed_at, description, etag}]
POST   /api/todos/:cal
PUT    /api/todos/:cal/:uid              If-Match
POST   /api/todos/:cal/:uid/complete     If-Match  (toggles; sets STATUS/COMPLETED/PERCENT)
DELETE /api/todos/:cal/:uid              If-Match
```

## Frontend (Svelte)

- **Built as:** SvelteKit with `adapter-static`, in `web/`.
  - During development, Vite proxies `/api` and `/auth` to the axum server.
- **Calendar views:** `@event-calendar/core`, a calendar library written in Svelte.
  - It gives month, week, day and list views with drag-and-drop.
- **Layout:** a sidebar with the list of calendars and task lists, a show/hide toggle and colour for each, and a mini month.
- **Event editor (modal):** title, all-day toggle, start and end, location, description, calendar, repeat rules, and reminders (VALARM).
  - There's no time zone field, because the app uses one zone.
- **Repeating events:** editing or deleting one asks "this one, this and following, or all".
- **Tasks view:**
  - Tasks are grouped into Overdue, Today, Upcoming, No date and Completed (collapsed).
  - Each task has a checkbox to complete it.
  - Quick-add parses text like "Buy milk tomorrow !high".
  - Clicking a task opens an editor with summary, due date, start, priority, status, progress percentage and description.
  - Tasks with a due date can also be shown on the calendar as all-day chips, with a toggle to turn this off.
- **If you're logged out:** any `401` sends you to `/auth/login`.

## Repo layout

```
calendar/
  Cargo.toml
  src/{main.rs, config.rs, auth.rs, caldav/, ical/, recurrence.rs,
       events/, todos/, edit.rs, share/, api/, weather.rs}
  web/                      SvelteKit app → web/build (embedded in release)
  dev/docker-compose.yml    Radicale (+ optional PocketID) for local dev
  config.example.toml
```

## Phases

1. **Foundation** (done)
   - Config, axum skeleton, `tracing`.
   - OIDC login with PocketID, sessions, `/api/me`.
   - Finding calendars through CalDAV, and `GET /api/calendars`.
   - A development Radicale container in docker-compose.
2. **Read-only viewing** (done)
   - Listing events and tasks.
   - Converting times to the configured zone, and expanding repeating events.
   - The Svelte app: login redirect, calendar views, sidebar, and a read-only task list.
3. **Creating, editing and deleting single events** (done)
   - The editor, ETag conflict handling, and drag to move or resize.
4. **Tasks**
   - Create, edit, complete and delete.
   - Quick-add, and showing due tasks on the calendar.
5. **Repeating events**
   - A repeat-rule editor, and edits to one occurrence, to this and following, or to all occurrences.
   - Repeating tasks come later, because completing one has to move the task to its next occurrence.
6. **Calendar management**
   - Create, rename, recolour and delete, including choosing between events and tasks when creating.
7. **Polish**
   - Search, keyboard shortcuts, dark mode and a mobile layout.
   - Faster refreshes using `getctag` and `sync-token`.
   - A Dockerfile.

## Testing

- **Unit tests:**
  - Round-trips of iCalendar files exported from Apple, Google and Thunderbird. Unknown fields must survive.
  - Repeat-rule expansion across daylight-saving changes.
  - Handling all-day and floating times.
  - Parsing CalDAV XML responses.
- **Integration tests** against a real Radicale container: create, then list, update, an ETag conflict, and delete, for both events and tasks.
- **OIDC:** test the callback check with a mocked issuer (for example `wiremock` serving discovery data and keys).
- **Frontend:** Playwright tests for the main flows.

## Open items and risks

- **Development tools:** Node is needed for the frontend, and Docker for the development Radicale container (neither is installed on this machine yet).
- **PocketID setup:** create an OIDC client with the redirect URI `<public_url>/auth/callback`.
- **The riskiest work:** repeating events (phase 5), and keeping fields from other clients intact when editing.
