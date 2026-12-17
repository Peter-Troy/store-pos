-- Migration 006: allow 'manual_lock' as a reason a session ended.
--
-- The bug this fixes: the "Lock screen" menu item (app version 0.5.3) ends the
-- session with the reason 'manual_lock', but migration 002 only allowed
-- 'logout', 'idle_lock' and 'app_closed'. Every deliberate lock was therefore
-- refused by the CHECK constraint, the UPDATE failed, and the session was left
-- open for good. That is the real cause of QA finding F-014 (sessions with no
-- ended_at_utc and no end_reason).
--
-- SQLite cannot change a CHECK constraint in place, so this is the table
-- rebuild SQLite documents: build the table with the wider rule, copy every
-- row across, drop the old table, rename the new one into its place, and put
-- back the two indexes migration 002 created.
--
-- Two things worth knowing about the copy:
--   * Row ids are carried over unchanged. They are the UUIDs the cloud already
--     knows, so as far as sync is concerned nothing happened here.
--   * Nothing else points at device_sessions with a foreign key, so dropping
--     it breaks no other table. Foreign keys are switched off for the rebuild
--     all the same: a session row whose staff or PC row has since gone missing
--     must still be carried over rather than stopping the upgrade.

PRAGMA foreign_keys = OFF;

-- All or nothing: a power cut mid-rebuild leaves the old table untouched.
BEGIN;

-- The live table's shape exactly, with the fourth reason allowed.
CREATE TABLE IF NOT EXISTS device_sessions_new (
  id             TEXT PRIMARY KEY,
  store_id       TEXT NOT NULL REFERENCES stores(id),
  device_id      TEXT NOT NULL REFERENCES devices(id),
  user_id        TEXT NOT NULL REFERENCES users(id),
  started_at_utc TEXT NOT NULL,
  ended_at_utc   TEXT,
  end_reason     TEXT CHECK (end_reason IN ('logout', 'idle_lock', 'manual_lock', 'app_closed'))
);

-- Columns are named rather than SELECT *, so the copy stays correct even if
-- the two tables ever list them in a different order.
INSERT OR IGNORE INTO device_sessions_new
  (id, store_id, device_id, user_id, started_at_utc, ended_at_utc, end_reason)
SELECT id, store_id, device_id, user_id, started_at_utc, ended_at_utc, end_reason
  FROM device_sessions;

DROP TABLE device_sessions;
ALTER TABLE device_sessions_new RENAME TO device_sessions;

-- The indexes were dropped with the old table. These are 002's two, unchanged:
-- "whose sessions are these" and "which sessions are still open".
CREATE INDEX IF NOT EXISTS idx_device_sessions_user ON device_sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_device_sessions_open ON device_sessions(ended_at_utc);

COMMIT;

-- Back on for the rest of the app's life, as db.rs set it at startup.
PRAGMA foreign_keys = ON;
