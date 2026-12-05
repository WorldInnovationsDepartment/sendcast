-- Sendcast schema, version 1. Times are Unix seconds (UTC).

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- Developer app keys of OAuth platforms, entered in Sendcast. `secret` is sealed by the vault.
CREATE TABLE platform_apps (
  connector  TEXT PRIMARY KEY,
  client_id  TEXT NOT NULL,
  secret     BLOB NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE accounts (
  id           TEXT PRIMARY KEY,
  connector    TEXT NOT NULL,
  external_id  TEXT NOT NULL,
  name         TEXT NOT NULL,
  handle       TEXT,
  picture      TEXT,
  -- Sealed JSON: tokens or entered credentials.
  secret       BLOB NOT NULL,
  -- Connector-owned, non-secret settings (site layout, long-posts flag).
  settings     TEXT NOT NULL DEFAULT '{}',
  expires_at   INTEGER,
  has_refresh  INTEGER NOT NULL DEFAULT 0,
  -- ok | reconnect_soon | reconnect_required
  state        TEXT NOT NULL DEFAULT 'ok',
  state_note   TEXT,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL,
  UNIQUE (connector, external_id)
);

CREATE TABLE groups (
  id         TEXT PRIMARY KEY,
  name       TEXT NOT NULL UNIQUE COLLATE NOCASE,
  created_at INTEGER NOT NULL
);

CREATE TABLE group_accounts (
  group_id   TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  PRIMARY KEY (group_id, account_id)
);

CREATE TABLE posts (
  id           TEXT PRIMARY KEY,
  -- Shared content: {"text": "...", "media": [{"id": "...", "alt": "..."}]}
  content      TEXT NOT NULL,
  scheduled_at INTEGER,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
);
CREATE INDEX posts_scheduled ON posts (scheduled_at);

CREATE TABLE targets (
  id            TEXT PRIMARY KEY,
  post_id       TEXT NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
  -- Kept after the account is disconnected, so published history stays.
  account_id    TEXT NOT NULL,
  connector     TEXT NOT NULL,
  -- draft | scheduled | publishing | processing | published | partial | failed | needs_attention | cancelled
  state         TEXT NOT NULL,
  -- Own content, or NULL for the shared content: {"parts": [{"text": "...", "media": [...]}]}
  content       TEXT,
  options       TEXT NOT NULL DEFAULT '{}',
  -- When the scheduler should next look at this target.
  due_at        INTEGER,
  attempts      INTEGER NOT NULL DEFAULT 0,
  claimed_by    TEXT,
  claimed_at    INTEGER,
  -- Connector-owned progress, saved after every step that changes the platform.
  progress      TEXT NOT NULL DEFAULT '{}',
  processing_deadline INTEGER,
  result_id     TEXT,
  result_url    TEXT,
  published_at  INTEGER,
  reason        TEXT,
  updated_at    INTEGER NOT NULL,
  UNIQUE (post_id, account_id)
);
CREATE INDEX targets_due ON targets (state, due_at);
CREATE INDEX targets_account ON targets (account_id);

CREATE TABLE target_attempts (
  target_id   TEXT NOT NULL REFERENCES targets(id) ON DELETE CASCADE,
  n           INTEGER NOT NULL,
  started_at  INTEGER NOT NULL,
  finished_at INTEGER,
  outcome     TEXT,
  error       TEXT,
  PRIMARY KEY (target_id, n)
);

CREATE TABLE media (
  id          TEXT PRIMARY KEY,
  sha256      TEXT NOT NULL UNIQUE,
  name        TEXT NOT NULL,
  kind        TEXT NOT NULL,
  mime        TEXT NOT NULL,
  size        INTEGER NOT NULL,
  width       INTEGER,
  height      INTEGER,
  duration_ms INTEGER,
  alt         TEXT,
  created_at  INTEGER NOT NULL,
  -- Last time a target using it was published or cancelled.
  released_at INTEGER,
  -- The file is gone, the record stays.
  deleted_at  INTEGER
);

-- Every media file a post uses, shared or in a target's own content.
CREATE TABLE post_media (
  post_id  TEXT NOT NULL REFERENCES posts(id) ON DELETE CASCADE,
  media_id TEXT NOT NULL REFERENCES media(id),
  PRIMARY KEY (post_id, media_id)
);
CREATE INDEX post_media_media ON post_media (media_id);

CREATE TABLE api_tokens (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL,
  hash         TEXT NOT NULL UNIQUE,
  created_at   INTEGER NOT NULL,
  last_used_at INTEGER,
  revoked_at   INTEGER
);

CREATE TABLE sessions (
  hash       TEXT PRIMARY KEY,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);

CREATE TABLE oauth_states (
  state      TEXT PRIMARY KEY,
  connector  TEXT NOT NULL,
  verifier   TEXT NOT NULL,
  data       TEXT NOT NULL DEFAULT '{}',
  expires_at INTEGER NOT NULL
);
