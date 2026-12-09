-- Sendcast schema, version 3 (mcp-upload-links).

-- One-time upload links (design decision 2). Only the SHA-256 of the link's token is stored. A row
-- is deleted when its link is used, and expired rows are deleted when the next link is made.
CREATE TABLE upload_links (
  token_hash TEXT PRIMARY KEY,
  alt        TEXT,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE INDEX upload_links_expiry ON upload_links (expires_at);
