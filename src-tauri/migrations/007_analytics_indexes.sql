-- Faster Analytics on a long history (app version 0.6.x).
--
-- One index is swapped for a wider version of itself. Nothing here changes a
-- single row or a single figure: an index is only a lookup aid. It is also
-- purely local — indexes are not data, they are not synced, and the cloud
-- schema in supabase/schema.sql needs no change for this.
--
-- WHY. Measured on a scratch database holding two years of selling (156,427
-- sales, 391,340 sale lines, 395,541 stock movements, 400 items, 282 MB), two
-- questions took well over two seconds each:
--
--   * "what is on the shelf?" — the item_stock view, which is the sum of every
--     stock movement ever recorded for an item;
--   * "when was this item first stocked?" — the earliest created_at_utc per
--     item, on the stock outlook card. It cannot be limited by date, because
--     the whole point is to find the oldest row.
--
-- Both read stock_movements grouped by item. The old index held item_id only,
-- so SQLite used it to find the rows and then had to fetch all 395,541 rows
-- from the table itself to read the two values it actually wanted:
-- quantity_change, to add up, and created_at_utc, to take the earliest of.
-- Carrying those two columns in the index means the answer is already in the
-- index and the table is never opened — a "covering" index, in SQLite's words.
-- EXPLAIN QUERY PLAN says so too: "SEARCH m USING INDEX" becomes "SEARCH m
-- USING COVERING INDEX". Both questions dropped to about 80 ms.
--
-- WHAT IT COSTS AT THE TILL. Nothing extra, near enough. This REPLACES the old
-- index instead of adding a second one, because (item_id) is simply the front
-- of (item_id, created_at_utc, quantity_change) — every lookup that used the
-- old index uses the new one. A sale therefore still writes exactly one
-- stock_movements index entry per line, as it always did; the entry is about
-- 25 bytes bigger. The column order matters and is deliberate: item_id first
-- so a single item's stock is still a direct lookup, created_at_utc second so
-- the earliest row of each item is found by reading the index in order.
--
-- The new index is built before the old one is dropped, so there is never a
-- moment when stock lookups have no index to use.

CREATE INDEX IF NOT EXISTS idx_stock_movements_item_date
  ON stock_movements(item_id, created_at_utc, quantity_change);

DROP INDEX IF EXISTS idx_stock_movements_item;
