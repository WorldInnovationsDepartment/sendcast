-- Sendcast schema, version 9.

-- The authenticator secret a password-only session is setting up, sealed. It used to be one
-- setting shared by every session; a set-up in progress starts again with a new QR code.
ALTER TABLE sessions ADD COLUMN totp_pending BLOB;
DELETE FROM settings WHERE key = 'owner_totp_pending';

-- The API token an upload link was made with; revoking the token ends the link. NULL when a
-- signed-in browser or a local command made it.
ALTER TABLE upload_links ADD COLUMN token_id TEXT;
