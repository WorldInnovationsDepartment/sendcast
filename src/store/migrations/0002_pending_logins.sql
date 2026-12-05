-- Sendcast schema, version 2 (add-connector-catalogue).

-- Accounts found by a login whose connector lets the person choose which to save (design
-- decision 4). `accounts` is sealed JSON with each found account and its credentials. Rows live
-- as long as a login state (15 minutes) and are deleted when the choice is made or expires.
CREATE TABLE pending_logins (
  token      TEXT PRIMARY KEY,
  connector  TEXT NOT NULL,
  accounts   BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX pending_logins_expiry ON pending_logins (expires_at);

-- Media kinds are `image`, `video` and now `document` (PDF). The `kind` column has no constraint,
-- so no row changes.
