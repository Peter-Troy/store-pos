-- Migration 003: sync infrastructure.
--
-- Adds the machinery for push/pull with Supabase. The outbox gains retry
-- tracking; a sync_log lets the status bar show when the last sync ran.
--
-- Each write command queues its own rows explicitly (no triggers), so rows
-- copied IN from the cloud are never queued to be sent straight back.
-- This migration sets up the supporting tables and pre-fills the outbox with
-- every row that already exists, so the first online sync sends the whole
-- local history to the cloud.

-- ---- Enhance the outbox with retry tracking --------------------------------
ALTER TABLE outbox ADD COLUMN attempts          INTEGER NOT NULL DEFAULT 0;
ALTER TABLE outbox ADD COLUMN last_tried_at_utc TEXT;
ALTER TABLE outbox ADD COLUMN last_error        TEXT;
-- Bumped whenever the row changes again while already queued. An upload only
-- clears its queue entry if the counter is unchanged, so an edit made during
-- the upload is never lost.
ALTER TABLE outbox ADD COLUMN gen               INTEGER NOT NULL DEFAULT 0;

-- Prevent two pending entries for the same (table, row).
-- INSERT OR IGNORE in the enqueue helper relies on this.
CREATE UNIQUE INDEX IF NOT EXISTS idx_outbox_unique
  ON outbox(table_name, record_id);

-- ---- Sync log (last-N attempts, shown in the status bar) -------------------
CREATE TABLE sync_log (
  id             TEXT PRIMARY KEY,
  synced_at_utc  TEXT NOT NULL,
  pushed_count   INTEGER NOT NULL DEFAULT 0,
  pulled_count   INTEGER NOT NULL DEFAULT 0,
  error_message  TEXT
);

-- ---- Which device row is THIS PC -------------------------------------------
-- Until now each database held exactly one device, so "SELECT ... FROM devices
-- LIMIT 1" meant "this PC". Once other PCs' rows arrive through sync that is
-- no longer true, so this PC's id is recorded once, here, and used everywhere.
INSERT OR IGNORE INTO app_settings (key, value)
  SELECT 'this_device_id', id FROM devices ORDER BY registered_at_utc LIMIT 1;

-- When each PC last synced, stamped by the server's clock (shown to the admin).
ALTER TABLE devices ADD COLUMN last_sync_at_utc TEXT;

-- ---- Default sync environment ----------------------------------------------
-- Start on 'test' so the owner does not accidentally push to live while
-- getting familiar with the app. Switch to 'live' in Settings when ready.
INSERT OR IGNORE INTO app_settings (key, value) VALUES ('sync_env', 'test');

-- ---- Backfill: pre-populate the outbox with everything already stored ------
-- Without this, rows written in Steps 2 and 3 would never reach Supabase
-- because those write commands did not know about the outbox yet.
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'stores',          id, datetime('now') FROM stores;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'devices',         id, datetime('now') FROM devices;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'users',           id, datetime('now') FROM users;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'items',           id, datetime('now') FROM items;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'sales',           id, datetime('now') FROM sales;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'sale_lines',      id, datetime('now') FROM sale_lines;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'stock_movements', id, datetime('now') FROM stock_movements;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'audit_log',       id, datetime('now') FROM audit_log;
INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
  SELECT 'device_sessions', id, datetime('now') FROM device_sessions;
