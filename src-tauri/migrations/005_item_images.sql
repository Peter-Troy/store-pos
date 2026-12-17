-- Item pictures (app version 0.5.1).
--
-- One small picture per item, shown on the cashier screen so items can be
-- found by sight. Kept in the database, not as loose files, on purpose:
--   * it works offline like everything else,
--   * every backup file includes the pictures,
--   * it syncs to the other PCs through the same queue as items and sales.
--
-- The picture is shrunk by the app before saving (about 320 pixels square,
-- roughly 20 KB), so even a thousand items add only about 25 MB.
--
-- Rows are never deleted, matching the rest of the system: removing a picture
-- stores an empty one and raises the version, so the removal syncs too.

CREATE TABLE item_images (
  id             TEXT PRIMARY KEY REFERENCES items(id),  -- the item's own id: one picture per item
  store_id       TEXT NOT NULL REFERENCES stores(id),
  mime           TEXT NOT NULL,                           -- 'image/jpeg', 'image/webp' or 'image/png'
  data_base64    TEXT NOT NULL,                           -- '' = picture removed
  version        INTEGER NOT NULL DEFAULT 1,              -- raised on every change; newest wins in sync
  updated_at_utc TEXT NOT NULL
);
