-- Portable on purpose (TEXT uuids, integer unix times, no SQLite-only functions)
-- so a Postgres port only has to change the placeholders and this file's types.

CREATE TABLE users (
    id         TEXT PRIMARY KEY,
    -- The identity provider's subject for this person.
    sub        TEXT NOT NULL UNIQUE,
    email      TEXT,
    name       TEXT,
    -- The instance owner: the one account that may use the Signal bot and is
    -- never billed. Set when a login matches the configured owner.
    is_owner   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE caldav_accounts (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    url        TEXT NOT NULL,
    username   TEXT NOT NULL,
    -- Plain text for now; encrypted at rest when users can add their own accounts.
    password   TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX caldav_accounts_user ON caldav_accounts (user_id);

CREATE TABLE user_settings (
    user_id   TEXT PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    timezone  TEXT NOT NULL,
    latitude  REAL,
    longitude REAL,
    -- JSON array of {name, url, color}.
    shortcuts TEXT NOT NULL DEFAULT '[]'
);
