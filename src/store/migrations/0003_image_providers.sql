-- Sendcast schema, version 3 (generate-images).

-- Image providers set up on the instance. `secret` is an API key sealed by the vault (key
-- providers), `key_hint` its last four characters for display, `command` a path given for a CLI
-- provider, `model` an optional model name. The default provider is the `settings` row
-- `image_provider`.
CREATE TABLE image_providers (
  provider   TEXT PRIMARY KEY,
  secret     BLOB,
  key_hint   TEXT,
  command    TEXT,
  model      TEXT,
  updated_at INTEGER NOT NULL
);
