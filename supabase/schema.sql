-- Store POS — cloud schema for Supabase.
--
-- Run this ONCE in each project (test first, then live):
--   Supabase dashboard → SQL Editor → New query → paste this whole file → Run.
-- Running it a second time is safe; it skips what already exists.
--
-- Rules enforced here, in the cloud, not just in the app:
--   * Every row belongs to a store; a PC can only see and write its own store's rows.
--   * Nothing is ever deleted. Events (stock movements, sale lines, the activity log)
--     can never be edited either. A sale can only change by being voided.
--   * The order of changes comes from the server (server_seq), never from PC clocks.
--   * An older copy of an item or staff account can never overwrite a newer one.

-- ---- Server ordering --------------------------------------------------------
create sequence if not exists sync_seq;

create or replace function stamp_server_seq() returns trigger
language plpgsql as $$
begin
  new.server_seq := nextval('sync_seq');
  return new;
end $$;

-- ---- Store membership: which cloud account may touch which store -----------
create table if not exists store_members (
  user_id   uuid not null references auth.users(id) on delete cascade,
  store_id  text not null,
  joined_at timestamptz not null default now(),
  primary key (user_id, store_id)
);
alter table store_members enable row level security;
drop policy if exists "see own memberships" on store_members;
create policy "see own memberships" on store_members
  for select to authenticated using (user_id = auth.uid());

-- The stores the signed-in PC account belongs to. SECURITY DEFINER so policies
-- can call it without tripping over store_members' own policy.
create or replace function my_stores() returns setof text
language sql stable security definer set search_path = public as $$
  select store_id from store_members where user_id = auth.uid()
$$;

-- Called by the app right after a PC signs in. Only accounts the owner created
-- in the dashboard can sign in (public sign-ups are switched off), so any
-- signed-in account is trusted to join the store it names.
create or replace function claim_store(p_store_id text) returns void
language sql security definer set search_path = public as $$
  insert into store_members (user_id, store_id)
  values (auth.uid(), p_store_id)
  on conflict do nothing
$$;
revoke all on function claim_store(text) from public, anon;
grant execute on function claim_store(text) to authenticated;

-- ---- Tables (mirror the PC's local database, plus server_seq) --------------
create table if not exists stores (
  id         text primary key,
  name       text not null,
  server_seq bigint not null default 0
);

create table if not exists devices (
  id                text primary key,
  store_id          text not null references stores(id),
  name              text not null,
  receipt_prefix    text not null,
  next_receipt_seq  integer not null default 1,
  registered_at_utc text not null,
  last_sync_at_utc  text,
  server_seq        bigint not null default 0
);
-- Added in Step 5 (app version 0.5.0): which version each PC runs.
-- "if not exists" so re-running this file on an older project just adds it.
alter table devices add column if not exists app_version text;

create table if not exists users (
  id                 text primary key,
  store_id           text not null references stores(id),
  username           text not null,
  display_name       text not null,
  role               text not null check (role in ('admin', 'cashier')),
  pin_hash           text,
  active             integer not null default 1,
  version            integer not null default 1,
  created_at_utc     text,
  deactivated_at_utc text,
  last_login_at_utc  text,
  failed_attempts    integer not null default 0,
  locked_until_utc   text,
  server_seq         bigint not null default 0
);

create table if not exists items (
  id                  text primary key,
  store_id            text not null references stores(id),
  name                text not null,
  barcode             text,
  sku                 text,
  category            text not null default '',
  price_centavos      integer not null,
  cost_centavos       integer not null default 0,
  low_stock_threshold integer not null default 0,
  archived            integer not null default 0,
  version             integer not null default 1,
  server_seq          bigint not null default 0
);

-- Added in app version 0.5.1: one small picture per item (about 20 KB each).
-- "id" is the item's own id. An empty data_base64 means the picture was removed.
create table if not exists item_images (
  id             text primary key references items(id),
  store_id       text not null references stores(id),
  mime           text not null,
  data_base64    text not null,
  version        integer not null default 1,
  updated_at_utc text not null,
  server_seq     bigint not null default 0
);

create table if not exists sales (
  id                       text primary key,
  store_id                 text not null references stores(id),
  device_id                text not null references devices(id),
  cashier_id               text not null references users(id),
  receipt_number           text not null,
  created_at_utc           text not null,
  created_at_local         text not null,
  local_date               text not null,
  subtotal_centavos        integer not null,
  discount_centavos        integer not null default 0,
  total_centavos           integer not null,
  payment_method           text not null check (payment_method in ('cash', 'gcash')),
  gcash_reference          text,
  amount_received_centavos integer not null,
  change_centavos          integer not null,
  status                   text not null default 'completed'
                           check (status in ('completed', 'voided')),
  voided_by                text references users(id),
  voided_at_utc            text,
  void_reason              text,
  server_seq               bigint not null default 0
);

-- Two PCs must never hand out the same receipt number. Each PC has its own
-- prefix, so this can only happen if two PCs share one identity -- in practice,
-- one PC's backup file restored onto a second PC that is still in use. The app
-- asks a question to prevent that; this index is the safety net behind it.
--
-- The second sale is refused, the PC shows it as a sync problem, and every
-- other sale keeps syncing normally (the upload retries rows one at a time).
create unique index if not exists sales_receipt_number_unique
  on sales (store_id, receipt_number);

create table if not exists sale_lines (
  id                  text primary key,
  sale_id             text not null references sales(id),
  item_id             text not null references items(id),
  item_name           text not null,
  price_centavos      integer not null,
  cost_centavos       integer not null,
  quantity            integer not null,
  line_total_centavos integer not null,
  server_seq          bigint not null default 0
);

create table if not exists stock_movements (
  id              text primary key,
  store_id        text not null references stores(id),
  item_id         text not null references items(id),
  device_id       text not null references devices(id),
  quantity_change integer not null,
  movement_type   text not null check (movement_type in
                  ('initial', 'sale', 'void_reversal', 'restock', 'damage', 'correction')),
  reason          text,
  sale_id         text references sales(id),
  created_by      text references users(id),
  created_at_utc  text not null,
  server_seq      bigint not null default 0
);

create table if not exists audit_log (
  id             text primary key,
  store_id       text not null references stores(id),
  device_id      text not null references devices(id),
  actor_id       text references users(id),
  action         text not null,
  details        text not null default '',
  created_at_utc text not null,
  server_seq     bigint not null default 0
);

create table if not exists device_sessions (
  id             text primary key,
  store_id       text not null references stores(id),
  device_id      text not null references devices(id),
  user_id        text not null references users(id),
  started_at_utc text not null,
  ended_at_utc   text,
  end_reason     text check (end_reason in ('logout', 'idle_lock', 'manual_lock', 'app_closed')),
  server_seq     bigint not null default 0
);
-- Added in app version 0.5.3: 'manual_lock', the cashier deliberately locking
-- the screen (kept apart from 'idle_lock', which the app does on its own).
-- "create table if not exists" above leaves an existing table alone, so on a
-- project created before 0.5.3 the rule has to be replaced here. Any existing
-- check on end_reason is dropped first, whatever it was named, so this runs
-- the same on a brand-new project and on one that is already live.
do $$
declare c text;
begin
  for c in select conname from pg_constraint
           where conrelid = 'device_sessions'::regclass
             and contype = 'c'
             and pg_get_constraintdef(oid) ilike '%end_reason%' loop
    execute format('alter table device_sessions drop constraint %I', c);
  end loop;
end $$;
alter table device_sessions add constraint device_sessions_end_reason_check
  check (end_reason in ('logout', 'idle_lock', 'manual_lock', 'app_closed'));

-- ---- Safe number limits (finding F7-15) ---------------------------------------
-- The cloud refuses numbers no real sale or item can have. The app already
-- stops them on each PC, but the cloud must not rely on that: a PC running an
-- old version, or someone using a stolen PC's sign-in, could otherwise upload
-- a price, quantity or stock change that breaks every other PC's totals.
--
-- KEEP THESE NUMBERS EQUAL TO src-tauri/src/limits.rs:
--   100000000 = MAX_MONEY_CENTAVOS (P1,000,000)
--       99999 = MAX_STOCK_PIECES   (one stock number or adjustment)
--        9999 = MAX_LINE_QUANTITY  (pieces of one item on one sale line)
-- One number is the cloud's own (the app has no limit for it):
--     1000000 = most edits of one item, picture or staff account (see the
--               "version" rules at the end of this block)
--
-- Where the app's own limit is on something else, the cloud copies the app
-- rather than inventing a stricter rule, so none of these rules refuses a sale
-- the till accepted:
--   * The P1,000,000 cap is on a sale's TOTAL (after discount). The subtotal,
--     the discount and a line's total can be bigger when a big discount brings
--     the total under the cap, so those only have to be zero or more, and the
--     discount can never be more than the subtotal (the till refuses that too).
--   * A stock movement of zero is never written by the app, but is allowed.
--
-- One older limit is NOT one of these rules and is still there: the cloud keeps
-- the subtotal and each line's total in a normal whole-number column, which
-- holds at most 2,147,483,647 centavos (about P21.4 million). The till allows
-- more when a huge discount brings the total under P1,000,000. Such a sale
-- would be refused by the cloud ("integer out of range") and stay on its PC as
-- a sync problem. No real sale in this shop comes near it; widening those
-- columns is a separate change.
--
-- The numbers must also add up within one row: total = subtotal - discount,
-- change = amount received - total, line total = price x quantity. The till
-- always works them out exactly this way. (The subtotal is not checked against
-- the sum of its lines: the lines are separate rows, and a rule like these can
-- only see one row at a time.) These sums are worked out in "bigint" (a wider
-- number), so even a nonsense row is refused by the rule, not by an overflow.
--
-- "not valid" means rows already in the cloud are not checked, so nothing old
-- is refused today. Every new upload and every change to a row is checked.
-- Run supabase/checks/f7-15-range-precheck.sql first: if it lists any old rows,
-- those rows can no longer be changed (for example an old sale voided, or an
-- item edited) until someone looks at them.
--
-- The names end in "_range" on purpose: the app (sync.rs) looks for that to
-- show a plain message when the cloud refuses a number.
-- Each rule is dropped and added again, so running this file twice is safe.
-- Note: running it again always puts every rule back to "not valid". If
-- someone has since run VALIDATE CONSTRAINT by hand (to check the old rows
-- too), that is undone; new uploads are still checked either way. Run
-- VALIDATE again afterwards if you want it.

-- Items: price, cost and low-stock warning level.
alter table items drop constraint if exists items_price_centavos_range;
alter table items add constraint items_price_centavos_range
  check (price_centavos between 0 and 100000000) not valid;
alter table items drop constraint if exists items_cost_centavos_range;
alter table items add constraint items_cost_centavos_range
  check (cost_centavos between 0 and 100000000) not valid;
alter table items drop constraint if exists items_low_stock_threshold_range;
alter table items add constraint items_low_stock_threshold_range
  check (low_stock_threshold between 0 and 99999) not valid;

-- Sales: the money on the receipt.
alter table sales drop constraint if exists sales_subtotal_centavos_range;
alter table sales add constraint sales_subtotal_centavos_range
  check (subtotal_centavos >= 0) not valid;
alter table sales drop constraint if exists sales_discount_centavos_range;
alter table sales add constraint sales_discount_centavos_range
  check (discount_centavos between 0 and subtotal_centavos) not valid;
alter table sales drop constraint if exists sales_total_centavos_range;
alter table sales add constraint sales_total_centavos_range
  check (total_centavos between 0 and 100000000) not valid;
alter table sales drop constraint if exists sales_amount_received_centavos_range;
alter table sales add constraint sales_amount_received_centavos_range
  check (amount_received_centavos between 0 and 100000000) not valid;
alter table sales drop constraint if exists sales_change_centavos_range;
alter table sales add constraint sales_change_centavos_range
  check (change_centavos between 0 and 100000000) not valid;
-- ...and they add up the way the till works them out.
alter table sales drop constraint if exists sales_total_matches_range;
alter table sales add constraint sales_total_matches_range
  check (total_centavos::bigint = subtotal_centavos::bigint - discount_centavos::bigint) not valid;
alter table sales drop constraint if exists sales_change_matches_range;
alter table sales add constraint sales_change_matches_range
  check (change_centavos::bigint = amount_received_centavos::bigint - total_centavos::bigint) not valid;

-- Sale lines: the price and cost copied from the item, the quantity, the line total.
alter table sale_lines drop constraint if exists sale_lines_quantity_range;
alter table sale_lines add constraint sale_lines_quantity_range
  check (quantity between 1 and 9999) not valid;
alter table sale_lines drop constraint if exists sale_lines_price_centavos_range;
alter table sale_lines add constraint sale_lines_price_centavos_range
  check (price_centavos between 0 and 100000000) not valid;
alter table sale_lines drop constraint if exists sale_lines_cost_centavos_range;
alter table sale_lines add constraint sale_lines_cost_centavos_range
  check (cost_centavos between 0 and 100000000) not valid;
alter table sale_lines drop constraint if exists sale_lines_line_total_centavos_range;
alter table sale_lines add constraint sale_lines_line_total_centavos_range
  check (line_total_centavos >= 0) not valid;
alter table sale_lines drop constraint if exists sale_lines_line_total_matches_range;
alter table sale_lines add constraint sale_lines_line_total_matches_range
  check (line_total_centavos::bigint = price_centavos::bigint * quantity::bigint) not valid;

-- Stock movements: one change, either way. Sales and voids move at most 9,999
-- (one sale line); opening stock and adjustments at most 99,999.
alter table stock_movements drop constraint if exists stock_movements_quantity_change_range;
alter table stock_movements add constraint stock_movements_quantity_change_range
  check (quantity_change between -99999 and 99999) not valid;

-- Edit counters ("version") on items, pictures and staff accounts. Each starts
-- at 1 and goes up by 1 per edit; the newest version wins (keep_newest_version
-- below). These rules only keep the number sensible (1 to 1,000,000; a million
-- edits of one row is far past anything real) and away from the integer limit.
-- They do NOT fully stop one deliberately bad upload (say version 900,000)
-- from making later real edits look "older" and be ignored; that would need
-- keep_newest_version to refuse big jumps, which is not done here.
alter table items drop constraint if exists items_version_range;
alter table items add constraint items_version_range
  check (version between 1 and 1000000) not valid;
alter table users drop constraint if exists users_version_range;
alter table users add constraint users_version_range
  check (version between 1 and 1000000) not valid;
alter table item_images drop constraint if exists item_images_version_range;
alter table item_images add constraint item_images_version_range
  check (version between 1 and 1000000) not valid;

-- ---- Server ordering + pull indexes on every table --------------------------
do $$
declare t text;
begin
  foreach t in array array['stores','devices','users','items','item_images','sales',
                           'sale_lines','stock_movements','audit_log','device_sessions'] loop
    execute format('drop trigger if exists %I_seq on %I', t, t);
    execute format('create trigger %I_seq before insert or update on %I
                    for each row execute function stamp_server_seq()', t, t);
    execute format('create index if not exists %I_server_seq on %I(server_seq)', t, t);
  end loop;
end $$;

-- A PC's "last synced" time is stamped by the server clock, not the PC's.
create or replace function stamp_device_sync() returns trigger
language plpgsql as $$
begin
  new.last_sync_at_utc := to_char(now() at time zone 'utc', 'YYYY-MM-DD"T"HH24:MI:SS"Z"');
  return new;
end $$;
drop trigger if exists devices_sync_time on devices;
create trigger devices_sync_time before insert or update on devices
  for each row execute function stamp_device_sync();

-- ---- Guard rails -------------------------------------------------------------
-- Nothing is ever deleted.
create or replace function refuse_delete() returns trigger
language plpgsql as $$
begin
  raise exception 'Rows in % are never deleted (archive or void instead).', tg_table_name;
end $$;

-- Events are written once and never edited.
create or replace function refuse_update() returns trigger
language plpgsql as $$
begin
  raise exception 'Rows in % are permanent records and cannot be edited.', tg_table_name;
end $$;

-- A sale may only change by being voided; the amounts and lines stay as rung up.
create or replace function sales_void_only() returns trigger
language plpgsql as $$
begin
  if (to_jsonb(new) - array['status','voided_by','voided_at_utc','void_reason','server_seq'])
     <> (to_jsonb(old) - array['status','voided_by','voided_at_utc','void_reason','server_seq']) then
    raise exception 'A sale can only be changed by voiding it.';
  end if;
  if old.status = 'voided' and new.status <> 'voided' then
    raise exception 'A voided sale cannot be un-voided.';
  end if;
  return new;
end $$;

-- An older copy of an item or account never overwrites a newer one
-- (a PC that was offline for a week cannot undo today's price change).
create or replace function keep_newest_version() returns trigger
language plpgsql as $$
begin
  if new.version < old.version then
    return old;
  end if;
  return new;
end $$;

do $$
declare t text;
begin
  foreach t in array array['stores','devices','users','items','item_images','sales',
                           'sale_lines','stock_movements','audit_log','device_sessions'] loop
    execute format('drop trigger if exists %I_no_delete on %I', t, t);
    execute format('create trigger %I_no_delete before delete on %I
                    for each row execute function refuse_delete()', t, t);
  end loop;
  foreach t in array array['sale_lines','stock_movements','audit_log'] loop
    execute format('drop trigger if exists %I_no_update on %I', t, t);
    execute format('create trigger %I_no_update before update on %I
                    for each row execute function refuse_update()', t, t);
  end loop;
  foreach t in array array['items','users','item_images'] loop
    execute format('drop trigger if exists %I_newest on %I', t, t);
    -- Named "a_..." so it runs before the server_seq trigger (alphabetical order).
    execute format('drop trigger if exists a_%I_newest on %I', t, t);
    execute format('create trigger a_%I_newest before update on %I
                    for each row execute function keep_newest_version()', t, t);
  end loop;
end $$;
drop trigger if exists sales_void_only on sales;
create trigger sales_void_only before update on sales
  for each row execute function sales_void_only();

-- ---- Row-level security: every row is tied to its store ---------------------
-- Only signed-in PC accounts that joined the store can read or write its rows.
-- The publishable key on its own can read and write nothing.
alter table stores          enable row level security;
alter table devices         enable row level security;
alter table users           enable row level security;
alter table items           enable row level security;
alter table item_images     enable row level security;
alter table sales           enable row level security;
alter table sale_lines      enable row level security;
alter table stock_movements enable row level security;
alter table audit_log       enable row level security;
alter table device_sessions enable row level security;

drop policy if exists "store members" on stores;
create policy "store members" on stores for all to authenticated
  using (id in (select my_stores())) with check (id in (select my_stores()));

do $$
declare t text;
begin
  foreach t in array array['devices','users','items','item_images','sales',
                           'stock_movements','audit_log','device_sessions'] loop
    execute format('drop policy if exists "store members" on %I', t);
    execute format('create policy "store members" on %I for all to authenticated
                    using (store_id in (select my_stores()))
                    with check (store_id in (select my_stores()))', t);
  end loop;
end $$;

-- Sale lines carry no store_id of their own; they belong to their sale's store.
drop policy if exists "store members" on sale_lines;
create policy "store members" on sale_lines for all to authenticated
  using (exists (select 1 from sales s where s.id = sale_id and s.store_id in (select my_stores())))
  with check (exists (select 1 from sales s where s.id = sale_id and s.store_id in (select my_stores())));

-- The stores this account has joined, with names: used by a new PC to pick
-- the store it is joining. (Created after the tables, because the database
-- checks that the table exists at the moment the function is created.)
create or replace function list_my_stores() returns table (id text, name text)
language sql stable security definer set search_path = public as $$
  select s.id, s.name from stores s where s.id in (select my_stores())
$$;

-- ---- Cheap "anything new?" check ---------------------------------------------
-- One tiny call tells a PC the newest server_seq per table, so it only
-- downloads when something actually changed. Keeps the Free plan's
-- 5 GB monthly download allowance comfortable.
create or replace function sync_heads() returns table (table_name text, head bigint)
language sql stable security invoker as $$
  select 'stores',          coalesce(max(server_seq), 0) from stores
  union all select 'devices',         coalesce(max(server_seq), 0) from devices
  union all select 'users',           coalesce(max(server_seq), 0) from users
  union all select 'items',           coalesce(max(server_seq), 0) from items
  union all select 'item_images',     coalesce(max(server_seq), 0) from item_images
  union all select 'sales',           coalesce(max(server_seq), 0) from sales
  union all select 'sale_lines',      coalesce(max(server_seq), 0) from sale_lines
  union all select 'stock_movements', coalesce(max(server_seq), 0) from stock_movements
  union all select 'audit_log',       coalesce(max(server_seq), 0) from audit_log
  union all select 'device_sessions', coalesce(max(server_seq), 0) from device_sessions
$$;

-- ---- Daily snapshot of master data, last 30 days -----------------------------
-- Supabase Free has no backups of its own. Sales, voids and stock movements
-- are never edited or deleted, so they are their own history; what can be
-- changed (items, prices, staff, PC names) is copied here every night so a
-- given day's version can be brought back.
create table if not exists daily_snapshots (
  store_id      text not null references stores(id),
  snapshot_date date not null,
  taken_at      timestamptz not null default now(),
  items         jsonb not null,
  users         jsonb not null,
  devices       jsonb not null,
  stores        jsonb not null,
  primary key (store_id, snapshot_date)
);
alter table daily_snapshots enable row level security;
drop policy if exists "store members read" on daily_snapshots;
create policy "store members read" on daily_snapshots for select to authenticated
  using (store_id in (select my_stores()));

create or replace function take_daily_snapshot() returns void
language plpgsql security definer set search_path = public as $$
begin
  insert into daily_snapshots (store_id, snapshot_date, items, users, devices, stores)
  select s.id, (now() at time zone 'Asia/Manila')::date,
    coalesce((select jsonb_agg(to_jsonb(i) - 'server_seq') from items i where i.store_id = s.id), '[]'),
    -- PIN hashes are left out of the snapshot on purpose.
    coalesce((select jsonb_agg(to_jsonb(u) - 'server_seq' - 'pin_hash') from users u where u.store_id = s.id), '[]'),
    coalesce((select jsonb_agg(to_jsonb(d) - 'server_seq') from devices d where d.store_id = s.id), '[]'),
    to_jsonb(s) - 'server_seq'
  from stores s
  on conflict (store_id, snapshot_date) do update
    set taken_at = now(), items = excluded.items, users = excluded.users,
        devices = excluded.devices, stores = excluded.stores;

  delete from daily_snapshots where snapshot_date < (now() at time zone 'Asia/Manila')::date - 30;
end $$;
revoke all on function take_daily_snapshot() from public, anon, authenticated;

-- Schedule it for 11:55 pm Philippine time (15:55 UTC) every day.
create extension if not exists pg_cron;
select cron.unschedule(jobid) from cron.job where jobname = 'storepos-daily-snapshot';
select cron.schedule('storepos-daily-snapshot', '55 15 * * *', $$select take_daily_snapshot()$$);
