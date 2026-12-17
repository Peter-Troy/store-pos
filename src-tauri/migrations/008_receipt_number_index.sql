-- Faster checkout on a long history (app version 0.7.0).
--
-- One new index. Nothing here changes a single row or a single figure: an
-- index is only a lookup aid. It is also purely local: indexes are not data,
-- they are not synced, and supabase/schema.sql needs no change for this.
--
-- WHY. Every checkout works out the next receipt number. It takes the PC's
-- stored counter, but never lets it fall below "one past the highest receipt
-- this PC has already printed" -- after restoring an older backup the counter
-- can lag behind, and a receipt number must never repeat. Finding "the
-- highest receipt this PC has printed" used to mean reading EVERY past sale
-- of this PC, on every checkout. On a scratch database holding two years of
-- selling (156,427 sales) that alone took about 40 ms per checkout, and it
-- would only have kept growing.
--
-- This index keeps each sale's receipt number split into its two halves, in
-- order, per PC:
--
--   * the front: the receipt number with the digits on the end trimmed off
--     ("PC1-000458" -> "PC1-"), compared without caring about upper/lower
--     case, the same way the old check did;
--   * the back: those trailing digits as a whole number (458).
--
-- So "the highest PC1 receipt this PC has printed" becomes one jump to the
-- end of the "PC1-" stretch of the index, instead of a read of every sale.
-- Numbering by value, not by text, means PC1-1000000 (past 999,999, when the
-- number grows a seventh digit) is still correctly higher than PC1-999999.
--
-- The rule for receipt numbers is unchanged and lives in one place,
-- next_receipt_seq() in src/commands/sales.rs. Odd receipt numbers (a typo
-- typed into the database by hand, an old prefix that starts the same way as
-- the new one) are still found and weighed exactly as before; they just take
-- the slower road, and a normal shop has none.
--
-- WHAT IT COSTS AT THE TILL. One small index entry per sale (about 50 bytes),
-- written in the same instant as the sale itself.

CREATE INDEX IF NOT EXISTS idx_sales_device_receipt
  ON sales(
    device_id,
    rtrim(receipt_number, '0123456789') COLLATE NOCASE,
    CAST(substr(receipt_number, length(rtrim(receipt_number, '0123456789')) + 1) AS INTEGER)
  );
