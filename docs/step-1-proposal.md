# Store POS — Step 1 Proposal

> **This file is a point-in-time copy.** The living version is the shared doc at
> <https://claude.ai/artifact/Qwqwgf42WSndsZ61P9ZvLT>, where the owner can edit and comment.
> This copy exists so the agreed design travels with the code and survives a lost link.
>
> Snapshot taken: 2026-11-13 · Approved by the owner: 2026-11-13

## Summary

This is the Step 1 proposal for the store's Point of Sale system: an installed Windows app that keeps selling
with no internet, on 3 or more PCs, with the cloud used only for backup and keeping the PCs in step. Approving
this document is the only task for this step — no code is written until the owner says go.

It covers five things: the tools the app is built with, how data is stored on each PC, how data is stored in the
cloud, how the PCs stay in sync, and how logins and security work. It ends with the current Supabase Free plan
limits (checked at the time of writing) and the questions to answer before Step 2.

Everything here follows the decisions recorded in the project brief (`CLAUDE.md`): desktop app with Tauri,
SQLite on each PC, Supabase in the cloud, cash and manual GCash only, admin/cashier roles with PIN login, and no
BIR-official receipts.

## Tech stack

The app is one installed Windows program with two halves: a screen half (what cashiers see) and an engine half
(which owns the database, printing, and sync). The engine enforces the rules, so a bug in a screen can never
corrupt sales data.

| Part | Tool | Why this one, in plain terms |
|---|---|---|
| App shell | Tauri 2 (Rust) | Makes a small, fast installed Windows app. Has a built-in updater that can ask before installing, which matches the "no forced updates" requirement. |
| Screens | React + TypeScript + Vite | The proposed choice from the brief, confirmed. Mature, fast to build with, and TypeScript catches many mistakes before they reach the store. |
| Local database | SQLite, accessed only by the Rust engine (rusqlite) | One ordinary file per PC in a visible folder (`C:\StorePOS\data\store-pos.db`). Survives browser cleanups because no browser is involved. All reads/writes go through the engine so money and stock rules live in one place. |
| Receipt printing | ESC/POS commands sent straight to the thermal printer | ESC/POS is the near-universal language of 58mm/80mm thermal printers. Direct printing is faster and more reliable than going through a Windows print dialog; the dialog stays available as a fallback. |
| Barcode scanning | Plain keyboard input | USB/Bluetooth scanners type like a keyboard, so no driver work is needed. The cashier screen keeps an input focused and treats a fast burst of characters ending in Enter as a scan. |
| Cloud | Supabase (Postgres + Auth), Free plan | As decided. The app talks to it over Supabase's standard REST interface. Moving to Pro later is a billing change only — nothing in this design depends on the Free plan. |
| Scheduled cloud jobs | Supabase Edge Function on a daily schedule | Runs the daily snapshot backup and doubles as the keep-alive ping so the Free project is not paused for inactivity. |
| Installer and updates | Tauri bundler (MSI/EXE installer) + Tauri updater | Standard Windows installer. Updates are offered, never forced, and never applied mid-sale. Details come in Step 5. |

What this means for the owner: nothing to install besides the app itself. Each PC needs Windows 10 or 11 and,
for sync, any ordinary internet connection — selling itself never needs one.

## Local database on each PC

Each PC holds the full store data in one SQLite file, so any PC can sell, look up stock, and print receipts
entirely on its own. The rules from the brief are built into the design: every record has a UUID (a globally
unique ID that can never collide between PCs), money is stored as whole centavos (so ₱125.50 is stored as 12550
— no rounding errors ever), items are archived rather than deleted, and stock is never stored as a total that
gets overwritten — it is always calculated from an append-only list of movements.

### Tables that sync to the cloud

| Table | What it holds | Key columns |
|---|---|---|
| stores | The store (one row for now) | id, name |
| devices | Each registered PC | id, store_id, name, receipt_prefix (e.g. PC1), registered_at |
| users | Staff accounts | id, store_id, username, display_name, role (admin/cashier), pin_hash, active, version |
| items | Products | id, store_id, name, barcode, sku, category, price_centavos, cost_centavos, low_stock_threshold, archived, version |
| sales | One row per checkout | id, store_id, device_id, cashier_id, receipt_number, created_at, subtotal_centavos, discount_centavos, total_centavos, payment_method (cash/gcash), gcash_reference, amount_received_centavos, change_centavos, status (completed/voided), voided_by, voided_at, void_reason |
| sale_lines | The items inside each sale | id, sale_id, item_id, item_name (snapshot), price_centavos (snapshot), cost_centavos (snapshot), quantity, line_total_centavos |
| stock_movements | Every change to stock, append-only | id, store_id, item_id, device_id, quantity_change (+/−), movement_type (sale, void_reversal, restock, damage, correction, initial), reason, sale_id (when caused by a sale), created_by, created_at |
| audit_log | Sensitive actions (voids, PIN changes, quick-adds) | id, store_id, device_id, actor_id, action, details, created_at |

Current stock for an item = the sum of its stock_movements. A void never edits the original sale: it flips the
sale's status, and adds reversing stock_movements that put the stock back — so the history always shows both
what happened and who undid it.

Receipt numbers combine the PC's prefix and a per-PC counter (`PC1-000458`), so two PCs can never issue the same
number even when both are offline.

### Tables that stay local only

| Table | What it holds |
|---|---|
| held_sales | Carts on hold, waiting to be resumed |
| outbox | The queue of changes not yet confirmed by the cloud |
| sync_cursors | Per-table bookmark of how far this PC has pulled from the cloud |
| app_settings | This PC's settings: device identity, backup folder, sync interval, printer choice |

The database runs in write-ahead mode (safe against power cuts mid-write), and every schema change ships as a
numbered migration that first exports a backup automatically.

## Cloud database on Supabase

The cloud holds the same eight synced tables — stores, devices, users, items, sales, sale_lines,
stock_movements, audit_log — with the same columns and the same UUIDs, so a record is the same record
everywhere. The local-only tables (held carts, queues, settings) never leave the PC.

Each cloud table gets two extra columns that only the server fills in:

| Column | What it does |
|---|---|
| server_seq | A number the server stamps on every insert or update, always counting upward. PCs use it as a bookmark: "give me everything after bookmark 48,210". This is what makes incremental sync possible. |
| server_updated_at | The time on the server's clock when the row last changed. Used for conflict decisions and for the daily snapshot, so a PC with a wrong clock can never corrupt anything. |

A small database trigger stamps these automatically; the PCs cannot set them. This is how the brief's rule "do
not trust PC clocks" is enforced — ordering always comes from the server.

The cloud is the single meeting point: PCs never talk to each other, only to Supabase. If the cloud is
unreachable, every PC simply keeps selling from its local file and catches up later.

## How the PCs stay in sync

The golden rule: a sale is saved to the PC's own database first, always. Sync is a separate background job that
can fail, retry, or wait for days without ever touching a sale.

```
Checkout → Saved locally (SQLite on this PC) → Online?
                                                ├─ yes → Push to cloud → Pull changes made on the other PCs
                                                └─ no  → Wait in queue (retries every 1–5 min)
```

**Push.** Every local write also drops a note in the outbox queue. When online, the PC sends queued records to
Supabase within a few seconds of the sale. An entry leaves the outbox only after the cloud confirms it, so a
crash or dropped connection can never lose a transaction — worst case the PC sends the same record twice, and
because every record has a UUID, the cloud recognises the repeat and ignores it (sends are idempotent: safe to
retry forever).

**Pull.** The PC then asks for everything newer than its bookmark (the server_seq described above), applies it
locally, and moves the bookmark. Pulls happen after each push, on a background timer every 1–5 minutes
(configurable), and when the cashier presses "Sync now".

**Conflicts.** The two cases are handled differently, as the brief requires:

- Sales, voids and stock movements are append-only events, so they can never conflict — merging two PCs'
  offline sales just means adding both to the pile. If the merged events push an item's stock below zero, the
  sale still goes through and the item is flagged for admin review. A sale is never blocked.
- Master data (item names, prices, user details) uses last-write-wins, decided by which edit reached the server
  last — server order, never PC clocks. Each record also carries a version number so the app can show when an
  edit was overtaken.

**Status indicator.** Always visible on every screen: Online/Offline, number of changes still queued, and last
successful sync time, with a "Sync now" button. If a PC has not synced for a long time (default: 24 hours,
configurable) it shows a prominent warning. The inventory dashboard shows the same per-PC, so the admin can see
at a glance whether any till is falling behind.

PCs on different app versions still sync, because the cloud only ever sees records in the shared table shapes
above; new columns are only ever added, not repurposed.

## Logins and security

Staff log in with a username and PIN on any PC, online or offline. This works offline because user accounts
(with PINs stored only as scrambled hashes, never readable) sync to every PC like any other record. The
scrambling uses Argon2, the current standard for protecting PINs and passwords — someone who copies the database
file still cannot read the PINs. As agreed in the brief, PIN-level security is accepted for now.

**Roles.** Cashiers can sell, hold/resume carts, and see their own screen. Admins can additionally manage items
and stock, see the dashboard and reports, approve voids, quick-add unknown barcodes, and manage users. A void
requires an admin typing their PIN on that same PC, works offline, and lands in the audit log with who, when,
which PC, and the reason.

**How PCs identify themselves to the cloud.** Each PC is registered once (Step 3) and gets its own Supabase
sign-in — a device account — stored on that machine. Staff PINs never go to Supabase Auth; they are checked
locally. This means a lost or stolen PC can be cut off from the cloud by disabling just that device account,
without touching the other tills.

**Row-level security.** The cloud database enforces, on every single row, that a device can only read and write
rows belonging to its own store (the store_id carried on every table). Server-stamped columns and the
append-only sales tables are protected by the same mechanism: a device may insert sales but never update or
delete them. Even a fully compromised PC could not rewrite history in the cloud.

**What is deliberately out of scope**, per the brief: no password-grade security on tills, no BIR compliance, no
payment gateway credentials anywhere in the system (GCash is a typed reference number only).

## Backups and recovery

Three layers protect the data, so losing any one place never loses the store's records.

1. **Every other PC.** Because all PCs sync the full store data, each till is already a live copy of the others.
2. **Local backup file.** The app automatically exports a dated copy of the database to a folder the admin
   chooses (a USB drive or a synced folder works well), plus manual "Export backup" and "Restore from backup
   file" buttons. Old exports are tidied up automatically after a configurable number of days.
3. **Cloud daily snapshot.** Supabase Free has no built-in backups, so a small scheduled job of ours runs once a
   day: it exports every table to compressed files in Supabase's file storage and keeps the last 30 days. For a
   store this size a daily snapshot is well under 10 MB, so 30 days fits comfortably in the Free plan's storage.
   The same daily job doubles as the activity ping that stops Supabase from pausing the free project.

**Selective restore.** The snapshots are per-table files, so recovery can be surgical — for example, restore
yesterday's item list after a bad bulk edit — without rolling back sales or touching the other PCs. It is not a
time machine for the whole system, by design.

**A PC that starts empty** (new PC, reinstalled Windows, deleted file) offers two choices on first launch:
restore from the cloud (normal case — it simply pulls everything, since the cloud is the source of truth) or
restore from a backup file if the internet is down at that moment.

## Supabase Free plan: verified limits

Checked on 13 November 2026 at <https://supabase.com/pricing>. The Free plan fits this store with large margins;
the only limit that needs active handling is the inactivity pause, which the daily snapshot job already covers.

| Free plan limit | Current value | What it means for the store |
|---|---|---|
| Database size | 500 MB | A sale with its lines is roughly 1 KB. Even at 500 sales/day, that is about 15 MB/month — years of headroom. If it ever nears the limit, old sales can be archived to snapshot files. |
| File storage | 1 GB | Holds the 30 daily snapshots with room to spare (well under 300 MB total). |
| Egress (data out) | 5 GB/month | Pulls are incremental — each PC only downloads what changed — so normal use is a few MB/day. A full restore of an empty PC is small too. |
| API requests | Unlimited | Push/pull every few minutes across 3+ PCs is fine. |
| Monthly active users | 50,000 | We use a handful of device accounts. Irrelevant at our scale. |
| Edge Function runs | 500,000/month | The daily snapshot job uses about 30. |
| Projects | 2 active | One for the live store, one for testing before releases — exactly matching the brief's requirement for a separate test project. |
| Inactivity pause | Paused after 1 week of no activity | The daily snapshot job counts as activity, so the live project never pauses. Worth knowing during early development lulls. |
| Backups | None built in | Confirmed: we build our own daily snapshot, as planned. |

Moving to Pro (from $25/month at the time of writing) raises the database to 8 GB, adds real automatic backups,
and removes the pause — a billing change only. Nothing in this design would need to be rebuilt.

## What was asked of the owner

Needed for Step 2:

- [x] Store name as it should appear on the receipt — *settable in Settings*
- [ ] Thermal printer model and paper width (58mm or 80mm) — *owner does not have a printer yet*
- [ ] A USB barcode scanner available for testing

Not needed yet: the Supabase account (Step 4) and the code-signing decision (Step 5).

Questions confirmed on approval (2026-11-13):

1. Discounts: a single whole-cart discount, entered as either a peso amount or a percentage, with the peso value
   stored. Per-item discounts can come later. **Agreed.**
2. The warning threshold for "this PC has not synced in a while": 24 hours. **Agreed.**
3. Data folder: `C:\StorePOS\data` on each PC, with backups defaulting to `C:\StorePOS\backups` until the admin
   picks a folder. **Agreed.**
4. UI toolkit: React + TypeScript + Vite. **Agreed.**
