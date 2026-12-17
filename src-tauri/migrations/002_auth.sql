-- Migration 002: real logins, roles enforced by the engine, session records.
--
-- Additive only: every existing row survives untouched. Users seeded in
-- Step 2 keep pin_hash = NULL, and the rule "no PIN means no login" makes
-- that safe without deleting rows that sales already point at.

ALTER TABLE users ADD COLUMN created_at_utc     TEXT;
ALTER TABLE users ADD COLUMN deactivated_at_utc TEXT;
ALTER TABLE users ADD COLUMN last_login_at_utc  TEXT;
-- Failed PIN attempts and lockout are per-PC for now: they live in this
-- local database and do not travel between tills until cloud sync (Step 4).
ALTER TABLE users ADD COLUMN failed_attempts    INTEGER NOT NULL DEFAULT 0;
ALTER TABLE users ADD COLUMN locked_until_utc   TEXT;

-- Who is signed in, on which PC, and when they signed out. Carries store_id
-- so it syncs in Step 4 and the admin can then see every till at once.
CREATE TABLE device_sessions (
  id             TEXT PRIMARY KEY,
  store_id       TEXT NOT NULL REFERENCES stores(id),
  device_id      TEXT NOT NULL REFERENCES devices(id),
  user_id        TEXT NOT NULL REFERENCES users(id),
  started_at_utc TEXT NOT NULL,
  ended_at_utc   TEXT,
  end_reason     TEXT CHECK (end_reason IN ('logout', 'idle_lock', 'app_closed'))
);
CREATE INDEX idx_device_sessions_user ON device_sessions(user_id);
CREATE INDEX idx_device_sessions_open ON device_sessions(ended_at_utc);

-- How long the till may sit untouched before it locks itself. 0 = never.
INSERT OR IGNORE INTO app_settings (key, value) VALUES ('idle_lock_minutes', '15');
