-- Sendcast schema, version 5 (two-step sign-in).

-- A session made by the password alone has second_factor = 0 and opens nothing but the two-step
-- screens while two-step sign-in is on. Sessions from before this version start at 0 too, so the
-- owner must set up an authenticator before using the instance again.
ALTER TABLE sessions ADD COLUMN second_factor INTEGER NOT NULL DEFAULT 0;
