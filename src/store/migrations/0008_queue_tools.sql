-- Sendcast schema, version 8 (alerts, upload links for several files).

-- Problems an alert was already sent for. A row is deleted once its problem is gone, so the same
-- problem coming back is sent again.
CREATE TABLE alerts_sent (
  key     TEXT PRIMARY KEY,
  sent_at INTEGER NOT NULL
);

-- How many more files an upload link takes. Links made before this version take one.
ALTER TABLE upload_links ADD COLUMN uses_left INTEGER NOT NULL DEFAULT 1;
