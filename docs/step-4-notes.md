# Step 4 — Cloud sync (what was built)

Planned and built 2026-11-14. The living plan doc is at https://claude.ai/artifact/3iwq2yTpB4rTnN55aJqqBr;
this file records what actually shipped, including where the build differs from the plan.

Status: **built, compiles, migration applied to this PC. Not yet tested against Supabase** — that needs the
owner's dashboard steps below. Awaiting the owner's hands-on test and Step 4 sign-off.

## What the user sees

- **Status bar** (top right, every screen): Online / Offline, changes waiting to upload, when this PC last
  synced, a *Sync now* button, a "TEST" tag while on the test project, and a warning after 24 hours without a
  sync. Shows "Local only" when sync is off and "Cloud: not signed in" until an admin signs the PC in.
- **Settings → Cloud sync**: choose Off / Test / Live (switching to Live asks for confirmation), sign this PC
  in with a cloud account, check-every interval (1–5 minutes).
- **Settings → PCs in this store**: every PC's receipt prefix and last sync time, flagged after a day.
- **Settings → Backups**: backup folder, *Export backup now*, list of backup files with *Restore*, and
  *Restore items from a cloud snapshot* (pick a day, see which items differ, tick the ones to put back).
- **First-run screen** (new PC) gains two options: *Join a store that already uses Store POS* (downloads staff,
  items and history from the cloud; staff then log in with their usual PINs) and *Restore from a backup file*.
- **Staff → Signed in right now** now shows every PC, not just this one.

## How it works

| Part | Built as | Why |
|---|---|---|
| Writing | Every change is saved locally first, and its id is queued in `outbox` **in the same transaction**. | A sale and its queue entry are saved together or not at all — the queue can never miss a sale, even through a power cut. |
| Upload | Within ~5 seconds while online; batches of 200 per table, parents before children. A refused row is retried on its own so one bad row cannot hold up the rest. | Brief: push within seconds; never lose a transaction. |
| Duplicates | Uploads are "insert or update by UUID"; events (sale lines, stock movements, activity log) are "insert, skip if already there". | Retries can never create duplicates. |
| Edits during upload | Each queue entry has a change counter; an upload only clears the entry if the counter is unchanged. | An edit made mid-upload is never lost. |
| Download | Every 1–5 minutes (Settings). One tiny "what's newest?" call first; rows are only downloaded when something changed. | Keeps the Free plan's 5 GB/month download allowance comfortable. |
| Ordering | The cloud stamps each row with `server_seq` from its own counter. PC clocks are never used. | Brief. |
| Conflicts | Items and staff: newest version wins, enforced in the cloud too (an old copy can never overwrite a newer one). A row this PC changed but has not uploaded is never overwritten by a download. Events are never overwritten. | Brief: last-write-wins without trusting PC clocks. |
| Receipt numbers | This PC's device row is never overwritten by a download; its counter can only go up. Checkout also never issues a number below the highest this PC has already used. | Receipt numbers must never repeat, even after restoring an older backup. |
| Offline | Changes queue up; retried every 1–5 minutes; uploaded automatically when the connection returns. | Brief. |
| Negative stock | Allowed and flagged (unchanged from Step 2). | Brief. |

### Cloud security (`supabase/schema.sql`)

- **Row-level security on every table, tied to the store.** A signed-in PC account can only read and write rows
  of stores it has joined (`store_members`). The publishable key alone can read and write nothing.
- **Enforced in the cloud, not just the app:** nothing can be deleted; sale lines, stock movements and the
  activity log can never be edited; a sale can only change by being voided (and never un-voided); an older
  version of an item or staff account cannot overwrite a newer one.
- **Daily snapshots** of items, staff (without PIN hashes), PC names and the store, taken at 11:55 pm Philippine
  time by `pg_cron`, last 30 days kept, inside the database. Sales and stock history need no snapshot: they are
  never edited or deleted, so they are their own history.

## Where the build differs from the plan

| Plan said | Built | Why |
|---|---|---|
| Each PC creates its own Supabase Auth device account automatically. | The owner creates cloud accounts in the Supabase dashboard; an admin types one in once per PC. Only a refresh token is kept, never the password. Public sign-ups must be switched **off**. | Automatic sign-up would mean anyone holding the publishable key (it ships inside the app) could create an account and join the store. With sign-ups off, only accounts the owner made can get in. |
| Nightly Edge Function writes JSON dumps to Supabase Storage. | `pg_cron` copies master data into a `daily_snapshots` table. | No extra deployment step for the owner, and selective restore (one item, one day) is simple. |
| A scheduled ping keeps the Free project from pausing. | Not built as a separate job. The PCs' own syncing keeps the project active whenever the store is open. | A job running inside the database may not count as activity to Supabase. If every PC is off for over a week, the project can pause; unpausing is one button in the dashboard and no data is lost. A free external pinger can be added if that becomes a nuisance. |
| Local tables `sync_outbox`, `sync_bookmarks`. | The existing `outbox` and `sync_cursors` tables from Step 1, extended. | They were already there for this purpose. |

## Fixed along the way

Several queries found "this PC" with `SELECT … FROM devices LIMIT 1`. That only worked while each database held
one device. Once other PCs' rows arrive through sync, a receipt could have picked up another PC's prefix and
repeated its numbers. This PC's id is now recorded once (`app_settings.this_device_id`) and used everywhere.
Startup also used to close *every* open session; it now only closes this PC's own.

## Owner to-do before testing

1. In **each** Supabase project (test first): SQL Editor → New query → paste all of `supabase/schema.sql` → Run.
2. In each project: Authentication → Sign In / Providers → turn **off** "Allow new users to sign up".
3. In each project: Authentication → Users → Add user → Create new user, with an email and password for the
   store's PCs (tick "Auto Confirm User"). Keep the password in a password manager.
4. In the app: Settings → Cloud sync → project **Test** → sign in with that account.

## Known limits

- Two PCs creating staff with the same username while both offline: the second one's account will be refused
  locally and shown as a sync problem until one is renamed.
- Backup folder is typed in (no folder-picker window yet).
- Restoring a backup on a PC brings it back to that point; anything already uploaded comes back down from the
  cloud, anything never uploaded is only in the "before-restore" safety copy.
