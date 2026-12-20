-- Sendcast schema, version 5 (add-post-comments). Existing tables are untouched.

-- A comment a target's account posts under its own published post, at most one per target.
CREATE TABLE comments (
  target_id     TEXT PRIMARY KEY REFERENCES targets(id) ON DELETE CASCADE,
  -- As written, with `{link:<account or connector>}` links to other targets of the post.
  text          TEXT NOT NULL,
  -- waiting | scheduled | posting | posted | failed | needs_attention | cancelled
  state         TEXT NOT NULL,
  due_at        INTEGER,
  attempts      INTEGER NOT NULL DEFAULT 0,
  claimed_by    TEXT,
  claimed_at    INTEGER,
  -- Connector-owned progress; `sending` is set just before the request that makes it public.
  progress      TEXT NOT NULL DEFAULT '{}',
  processing_deadline INTEGER,
  result_id     TEXT,
  result_url    TEXT,
  posted_at     INTEGER,
  reason        TEXT,
  updated_at    INTEGER NOT NULL
);
CREATE INDEX comments_due ON comments (state, due_at);
