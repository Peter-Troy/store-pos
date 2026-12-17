-- Migration 001: full local schema, as approved in the Step 1 proposal.
--
-- Rules baked in (from the project brief):
--   * Every record has a UUID primary key (TEXT).
--   * Money is INTEGER centavos. Never floating point.
--   * Items are archived, never deleted.
--   * Sales / voids / stock changes are append-only events; current stock is
--     always calculated from stock_movements, never stored as a total.
--   * Sale lines snapshot the item name/price/cost at the time of sale.
--   * Timestamps: *_utc is RFC3339 UTC (for sync ordering later, the server
--     will stamp its own); local_date is the till's calendar day, used only
--     for daily reports and the receipt.

------------------------------------------------------------------
-- Tables that will sync to the cloud in Step 4
------------------------------------------------------------------

CREATE TABLE stores (
  id            TEXT PRIMARY KEY,
  name          TEXT NOT NULL
);

CREATE TABLE devices (
  id               TEXT PRIMARY KEY,
  store_id         TEXT NOT NULL REFERENCES stores(id),
  name             TEXT NOT NULL,            -- human label, e.g. "Counter 1"
  receipt_prefix   TEXT NOT NULL,            -- e.g. "PC1"; receipt no = PC1-000458
  next_receipt_seq INTEGER NOT NULL DEFAULT 1,
  registered_at_utc TEXT NOT NULL
);

CREATE TABLE users (
  id            TEXT PRIMARY KEY,
  store_id      TEXT NOT NULL REFERENCES stores(id),
  username      TEXT NOT NULL UNIQUE,
  display_name  TEXT NOT NULL,
  role          TEXT NOT NULL CHECK (role IN ('admin', 'cashier')),
  pin_hash      TEXT,                        -- Argon2; enforced from Step 3
  active        INTEGER NOT NULL DEFAULT 1,
  version       INTEGER NOT NULL DEFAULT 1   -- bumped on every edit (sync LWW)
);

CREATE TABLE items (
  id                  TEXT PRIMARY KEY,
  store_id            TEXT NOT NULL REFERENCES stores(id),
  name                TEXT NOT NULL,
  barcode             TEXT,                  -- may be NULL (no barcode)
  sku                 TEXT,
  category            TEXT NOT NULL DEFAULT '',
  price_centavos      INTEGER NOT NULL,
  cost_centavos       INTEGER NOT NULL DEFAULT 0,
  low_stock_threshold INTEGER NOT NULL DEFAULT 0,
  archived            INTEGER NOT NULL DEFAULT 0,
  version             INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX idx_items_barcode ON items(barcode);
CREATE INDEX idx_items_name    ON items(name);

CREATE TABLE sales (
  id                       TEXT PRIMARY KEY,
  store_id                 TEXT NOT NULL REFERENCES stores(id),
  device_id                TEXT NOT NULL REFERENCES devices(id),
  cashier_id               TEXT NOT NULL REFERENCES users(id),
  receipt_number           TEXT NOT NULL,
  created_at_utc           TEXT NOT NULL,
  created_at_local         TEXT NOT NULL,    -- "YYYY-MM-DD HH:MM:SS", for the receipt
  local_date               TEXT NOT NULL,    -- "YYYY-MM-DD", for daily reports
  subtotal_centavos        INTEGER NOT NULL,
  discount_centavos        INTEGER NOT NULL DEFAULT 0,
  total_centavos           INTEGER NOT NULL,
  payment_method           TEXT NOT NULL CHECK (payment_method IN ('cash', 'gcash')),
  gcash_reference          TEXT,
  amount_received_centavos INTEGER NOT NULL,
  change_centavos          INTEGER NOT NULL,
  status                   TEXT NOT NULL DEFAULT 'completed'
                           CHECK (status IN ('completed', 'voided')),
  voided_by                TEXT REFERENCES users(id),
  voided_at_utc            TEXT,
  void_reason              TEXT
);
CREATE INDEX idx_sales_local_date ON sales(local_date);

CREATE TABLE sale_lines (
  id                  TEXT PRIMARY KEY,
  sale_id             TEXT NOT NULL REFERENCES sales(id),
  item_id             TEXT NOT NULL REFERENCES items(id),
  item_name           TEXT NOT NULL,         -- snapshot at time of sale
  price_centavos      INTEGER NOT NULL,      -- snapshot
  cost_centavos       INTEGER NOT NULL,      -- snapshot
  quantity            INTEGER NOT NULL,
  line_total_centavos INTEGER NOT NULL
);
CREATE INDEX idx_sale_lines_sale ON sale_lines(sale_id);

CREATE TABLE stock_movements (
  id              TEXT PRIMARY KEY,
  store_id        TEXT NOT NULL REFERENCES stores(id),
  item_id         TEXT NOT NULL REFERENCES items(id),
  device_id       TEXT NOT NULL REFERENCES devices(id),
  quantity_change INTEGER NOT NULL,          -- negative for a sale, positive to add
  movement_type   TEXT NOT NULL CHECK (movement_type IN
                    ('initial', 'sale', 'void_reversal', 'restock', 'damage', 'correction')),
  reason          TEXT,
  sale_id         TEXT REFERENCES sales(id), -- set when caused by a sale/void
  created_by      TEXT REFERENCES users(id),
  created_at_utc  TEXT NOT NULL
);
CREATE INDEX idx_stock_movements_item ON stock_movements(item_id);

CREATE TABLE audit_log (
  id             TEXT PRIMARY KEY,
  store_id       TEXT NOT NULL REFERENCES stores(id),
  device_id      TEXT NOT NULL REFERENCES devices(id),
  actor_id       TEXT REFERENCES users(id),
  action         TEXT NOT NULL,              -- e.g. 'void_sale', 'quick_add_item'
  details        TEXT NOT NULL DEFAULT '',   -- JSON blob with specifics
  created_at_utc TEXT NOT NULL
);

------------------------------------------------------------------
-- Local-only tables (never leave this PC)
------------------------------------------------------------------

CREATE TABLE held_sales (
  id             TEXT PRIMARY KEY,
  label          TEXT NOT NULL,              -- e.g. "Ma'am in blue" so the cashier knows
  cart_json      TEXT NOT NULL,              -- the cart exactly as the UI had it
  created_at_utc TEXT NOT NULL
);

-- Queue of changes not yet confirmed by the cloud. Unused until Step 4, but
-- created now so every write path can already enqueue correctly.
CREATE TABLE outbox (
  seq        INTEGER PRIMARY KEY AUTOINCREMENT,
  table_name TEXT NOT NULL,
  record_id  TEXT NOT NULL,
  queued_at_utc TEXT NOT NULL
);

-- Per-table bookmark of how far this PC has pulled from the cloud (Step 4).
CREATE TABLE sync_cursors (
  table_name TEXT PRIMARY KEY,
  server_seq INTEGER NOT NULL DEFAULT 0
);

-- This PC's settings as simple key/value pairs.
CREATE TABLE app_settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

------------------------------------------------------------------
-- Convenience view: current stock per item, computed from movements.
------------------------------------------------------------------
CREATE VIEW item_stock AS
SELECT i.id AS item_id,
       COALESCE(SUM(m.quantity_change), 0) AS stock
FROM items i
LEFT JOIN stock_movements m ON m.item_id = i.id
GROUP BY i.id;
