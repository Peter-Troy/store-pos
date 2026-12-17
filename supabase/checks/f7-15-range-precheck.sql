-- Store POS — pre-check for the safe number limits (finding F7-15).
--
-- WHAT IT DOES
--   Looks for rows ALREADY in the cloud that break the new number limits added
--   to supabase/schema.sql (the "..._range" rules). It only reads. It changes
--   nothing, so it is safe to run on TEST and on LIVE, as often as you like.
--
-- HOW TO RUN
--   Supabase dashboard -> SQL Editor -> New query -> paste this whole file -> Run.
--   Run it BEFORE running the new schema.sql (TEST project first, then LIVE).
--   Only for a project that already has the Store POS tables; on a brand-new,
--   empty project there is nothing to check, so skip it and run schema.sql.
--
-- WHAT THE RESULT MEANS
--   "Success. No rows returned"  -> every old row is inside the limits. Go ahead
--                                   and run schema.sql.
--   One or more rows             -> each row is one broken rule: the table, the
--                                   rule, how many rows break it, and the ids of
--                                   the first five. schema.sql will still run and
--                                   will not delete or refuse these old rows, but
--                                   they can no longer be changed (for example,
--                                   that old sale cannot be voided, or that item
--                                   cannot be edited without fixing its price)
--                                   until someone looks at them. Send the result
--                                   to whoever looks after the app before going on.
--
-- KEEP THESE RULES EQUAL TO the "Safe number limits (finding F7-15)" block in
-- supabase/schema.sql, which in turn matches src-tauri/src/limits.rs:
--   100000000 = P1,000,000 (most money)   99999 = most stock pieces
--        9999 = most pieces on one sale line
--     1000000 = most edits (version) of one item, picture or staff account
-- It also checks that each sale's amounts add up (total = subtotal - discount,
-- change = received - total) and each line's total = price x quantity.

select table_name, rule, bad_rows, first_ids
from (
  -- Items
  select 'items' as table_name, 'price_centavos between 0 and 100000000' as rule,
         count(*) as bad_rows, (array_agg(id order by id))[1:5] as first_ids
    from items where not (price_centavos between 0 and 100000000)
  union all
  select 'items', 'cost_centavos between 0 and 100000000',
         count(*), (array_agg(id order by id))[1:5]
    from items where not (cost_centavos between 0 and 100000000)
  union all
  select 'items', 'low_stock_threshold between 0 and 99999',
         count(*), (array_agg(id order by id))[1:5]
    from items where not (low_stock_threshold between 0 and 99999)
  union all
  select 'items', 'version between 1 and 1000000',
         count(*), (array_agg(id order by id))[1:5]
    from items where not (version between 1 and 1000000)

  -- Item pictures and staff accounts
  union all
  select 'item_images', 'version between 1 and 1000000',
         count(*), (array_agg(id order by id))[1:5]
    from item_images where not (version between 1 and 1000000)
  union all
  select 'users', 'version between 1 and 1000000',
         count(*), (array_agg(id order by id))[1:5]
    from users where not (version between 1 and 1000000)

  -- Sales
  union all
  select 'sales', 'subtotal_centavos >= 0',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (subtotal_centavos >= 0)
  union all
  select 'sales', 'discount_centavos between 0 and subtotal_centavos',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (discount_centavos between 0 and subtotal_centavos)
  union all
  select 'sales', 'total_centavos between 0 and 100000000',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (total_centavos between 0 and 100000000)
  union all
  select 'sales', 'amount_received_centavos between 0 and 100000000',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (amount_received_centavos between 0 and 100000000)
  union all
  select 'sales', 'change_centavos between 0 and 100000000',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (change_centavos between 0 and 100000000)
  union all
  select 'sales', 'total_centavos = subtotal_centavos - discount_centavos',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (total_centavos::bigint = subtotal_centavos::bigint - discount_centavos::bigint)
  union all
  select 'sales', 'change_centavos = amount_received_centavos - total_centavos',
         count(*), (array_agg(id order by id))[1:5]
    from sales where not (change_centavos::bigint = amount_received_centavos::bigint - total_centavos::bigint)

  -- Sale lines
  union all
  select 'sale_lines', 'quantity between 1 and 9999',
         count(*), (array_agg(id order by id))[1:5]
    from sale_lines where not (quantity between 1 and 9999)
  union all
  select 'sale_lines', 'price_centavos between 0 and 100000000',
         count(*), (array_agg(id order by id))[1:5]
    from sale_lines where not (price_centavos between 0 and 100000000)
  union all
  select 'sale_lines', 'cost_centavos between 0 and 100000000',
         count(*), (array_agg(id order by id))[1:5]
    from sale_lines where not (cost_centavos between 0 and 100000000)
  union all
  select 'sale_lines', 'line_total_centavos >= 0',
         count(*), (array_agg(id order by id))[1:5]
    from sale_lines where not (line_total_centavos >= 0)
  union all
  select 'sale_lines', 'line_total_centavos = price_centavos * quantity',
         count(*), (array_agg(id order by id))[1:5]
    from sale_lines where not (line_total_centavos::bigint = price_centavos::bigint * quantity::bigint)

  -- Stock movements
  union all
  select 'stock_movements', 'quantity_change between -99999 and 99999',
         count(*), (array_agg(id order by id))[1:5]
    from stock_movements where not (quantity_change between -99999 and 99999)
) as checks
where bad_rows > 0
order by table_name, rule;
