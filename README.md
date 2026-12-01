# calendar

A web UI for a Radicale CalDAV server (events and tasks). It has a Rust backend (axum) and a Svelte frontend, and you log in with PocketID (OIDC).
See [PLAN.md](PLAN.md) for the design and phases.

## Running

1. **Create a client in PocketID.**
   - Make an OIDC client with the callback URL `<public_url>/auth/callback`.
   - Copy its client ID and secret.
2. **Write the config.** Run `cp config.example.toml config.toml` and fill it in.
   - If you don't know your PocketID user ID yet, set `allowed_email`.
   - Alternatively, try a login: the denied attempt logs the `sub` it saw.
3. **Start a Radicale for development (optional):**
   ```sh
   docker compose -f dev/docker-compose.yml up -d
   ./dev/seed.sh            # creates "Personal" (events) and "Tasks" (todos) for user dev/dev
   ./dev/sample-data.sh     # optional: sample events and tasks
   ```
4. **Build the frontend and run the server.** The Rust server serves the built app:
   ```sh
   (cd web && npm install && npm run build)
   cargo run
   ```
   Then open `public_url` (default `http://localhost:8080`).

### Developing the frontend

Run `cargo run` and, in another terminal, `cd web && npm run dev`.
Vite (on port 5173) proxies `/api` and `/auth` to the backend.

Set `public_url = "http://localhost:5173"` while developing, and register `http://localhost:5173/auth/callback` in PocketID. This way the login round-trip comes back through Vite.

Keyboard shortcuts in the UI:

| Key | Action |
|---|---|
| `←` / `→` | Previous / next period |
| `H` | Today overview (the default view: schedule, weather, tasks due) |
| `T` | Jump to today in the calendar views |
| `D` / `W` / `M` / `A` | Day, week, month or agenda view |
| `R` | Refresh |
| `N` or `C` | New event |
| `E` | Edit the open event |
| `⌘↵` / `Ctrl+↵` | Save in the editor |

To create an event, click or drag across empty time. Drag events to move them, and drag their bottom edge to resize.

## API

| Method | Path | |
|---|---|---|
| GET | `/auth/login` | Redirects to PocketID |
| GET | `/auth/callback` | Where PocketID sends you back after login |
| POST | `/auth/logout` | Needs the `X-Requested-With` header |
| GET | `/api/me` | `{name, email, timezone}` |
| GET | `/api/calendars` | `[{id, name, color, description, components: ["event"\|"todo"], ctag}]` |
| GET | `/api/events?start=&end=[&calendars=a,b]` | Occurrences with repeating events expanded, in the configured zone. Range up to 400 days. |
| GET | `/api/todos?[calendars=a,b][&status=open\|all]` | Tasks, sorted by due date, then priority, then title |
| POST | `/api/events/{calendar}` | Create. Body: `{title, location?, description?, start, end}`. Returns `201 {calendar, resource, uid, etag}`. |
| PATCH | `/api/events/{calendar}/{resource}` | Change only the fields given; `""` clears a text field. Body may include `start` and `end` (both or neither) and `calendar` (move to another calendar). Needs `If-Match`. |
| DELETE | `/api/events/{calendar}/{resource}` | Delete. Needs `If-Match`. |
| POST | `/api/events/{calendar}/{resource}/share` | Turn on the event's public link (keeps an existing one). Needs `If-Match`. Returns the saved item plus `url`. |
| DELETE | `/api/events/{calendar}/{resource}/share` | Turn the public link off; links already sent stop working. Needs `If-Match`. |
| POST | `/api/todos/{calendar}` | Create a task. Body: `{title, description?, due?, priority?}`. Returns `201 {calendar, resource, uid, etag}`. |
| PATCH | `/api/todos/{calendar}/{resource}` | Change only the fields given; `due: ""` clears the due date, `priority: 0` clears the priority. `calendar` moves it to another list. Needs `If-Match`. |
| POST | `/api/todos/{calendar}/{resource}/complete` | Body `{done}`. Returns the saved item plus `result` (`completed`, `reopened` or `advanced`, for a repeating task moved to its next date) and `next_due`. Needs `If-Match`. |
| DELETE | `/api/todos/{calendar}/{resource}` | Delete. Needs `If-Match`. |
| GET | `/api/weather` | Open-Meteo forecast for `[location]` (current, hourly, 3 days), cached 10 minutes |
| GET | `/e/{calendar}/{event}/{token}` | **Public**: the share page for one event, with add-to-calendar buttons |
| GET | `/e/{calendar}/{event}/{token}/event.ics` | **Public**: that event as an `.ics` file (no alarms, attendees or private properties) |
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
cargo test                                     # unit + integration tests (Radicale and PocketID mocked)
UPDATE_SNAPSHOTS=1 cargo test                  # rewrite tests/snapshots/ after an intended output change (review the diff)
cargo test --test radicale_live -- --ignored   # against a real Radicale loaded by dev/seed.sh and dev/sample-data.sh
cd web && npm run check                        # Svelte/TypeScript type-check
cd web && npm run test:e2e                     # UI tests in Chrome against an in-memory mock API (e2e/mock-api.mjs)
```
