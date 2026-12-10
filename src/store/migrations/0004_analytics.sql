-- Sendcast schema, version 3 (add-post-analytics). Existing tables are untouched.

-- Every post on an account with analytics, whether or not Sendcast published it.
CREATE TABLE tracked_posts (
  id            TEXT PRIMARY KEY,
  -- Not a foreign key: kept after the account is disconnected, like targets.
  account_id    TEXT NOT NULL,
  connector     TEXT NOT NULL,
  -- The platform's identifier, normalised per connector (LinkedIn `share:N` / `ugcPost:N`).
  external_id   TEXT NOT NULL,
  url           TEXT,
  kind          TEXT,
  -- The first 140 characters of the post's text.
  excerpt       TEXT,
  published_at  INTEGER NOT NULL,
  -- The Sendcast target that published it, when one did.
  target_id     TEXT REFERENCES targets(id) ON DELETE SET NULL,
  discovered_at INTEGER NOT NULL,
  -- When its numbers are next collected; NULL after the last check point.
  next_check_at INTEGER,
  UNIQUE (account_id, external_id)
);
CREATE INDEX tracked_posts_check ON tracked_posts (next_check_at);
CREATE INDEX tracked_posts_published ON tracked_posts (published_at);

CREATE TABLE analytics_imports (
  id          TEXT PRIMARY KEY,
  account_id  TEXT NOT NULL,
  sha256      TEXT NOT NULL,
  filename    TEXT NOT NULL,
  period_from TEXT,
  period_to   TEXT,
  imported_at INTEGER NOT NULL,
  matched     INTEGER NOT NULL DEFAULT 0,
  added       INTEGER NOT NULL DEFAULT 0,
  skipped     INTEGER NOT NULL DEFAULT 0,
  UNIQUE (account_id, sha256)
);

-- A post's numbers at one time. The six common numbers are columns so lists can sort and sum
-- them; numbers only one platform has are kept in `extra` (JSON).
CREATE TABLE post_snapshots (
  tracked_post_id TEXT NOT NULL REFERENCES tracked_posts(id) ON DELETE CASCADE,
  taken_at        INTEGER NOT NULL,
  -- collected | imported
  source          TEXT NOT NULL,
  import_id       TEXT REFERENCES analytics_imports(id) ON DELETE SET NULL,
  -- 1 when the platform may still be counting (Instagram within 48 hours).
  partial         INTEGER NOT NULL DEFAULT 0,
  views           INTEGER,
  reach           INTEGER,
  reactions       INTEGER,
  comments        INTEGER,
  shares          INTEGER,
  saves           INTEGER,
  extra           TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY (tracked_post_id, taken_at, source)
);

-- Account-level numbers per UTC day.
CREATE TABLE account_days (
  account_id       TEXT NOT NULL,
  day              TEXT NOT NULL,
  followers        INTEGER,
  followers_gained INTEGER,
  followers_lost   INTEGER,
  views            INTEGER,
  reach            INTEGER,
  engagements      INTEGER,
  -- collected | imported
  source           TEXT NOT NULL,
  updated_at       INTEGER NOT NULL,
  PRIMARY KEY (account_id, day)
);

-- Per-account analytics state, created the first time an account's analytics are read or set.
CREATE TABLE account_analytics (
  account_id        TEXT PRIMARY KEY,
  enabled           INTEGER NOT NULL,
  started_at        INTEGER,
  next_discovery_at INTEGER,
  last_collected_at INTEGER,
  failures          INTEGER NOT NULL DEFAULT 0,
  last_error        TEXT,
  last_error_at     INTEGER,
  -- 1 when the platform refused analytics for a missing permission; cleared by reconnecting.
  permission_denied INTEGER NOT NULL DEFAULT 0,
  claimed_by        TEXT,
  claimed_at        INTEGER
);
