-- Which user a public share link belongs to. The link itself carries only the
-- calendar, event and token, so this is how the server knows whose calendar to open.
CREATE TABLE shares (
    token      TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    calendar   TEXT NOT NULL,
    resource   TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX shares_item ON shares (user_id, calendar, resource);
