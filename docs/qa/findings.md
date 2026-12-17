# QA findings

Every problem QA finds, newest round first. Severity levels are explained in [README.md](README.md).

| No. | Severity | Finding | Status |
|---|---|---|---|
| [F-001](#f-001) | High | Restoring another PC's backup file makes two PCs share one identity and one receipt number series. | **Fixed 2026-11-15.** Needs `schema.sql` re-run in the cloud. |
| [F-002](#f-002) | Medium | A file holding the Supabase passwords is still inside the project folder. | **Resolved by 2026-11-18** (the `secrets` folder is gone). |
| [F-003](#f-003) | Medium | The live cloud project accepts public sign-ups and has no tables yet. | Open. Owner action, planned for go-live. |
| [F-004](#f-004) | Medium | The engine has no automatic tests of its own. | **Fixed.** 120 engine tests as of 2026-11-18 (`cargo test`). |
| [F-005](#f-005) | Low | A few engine commands do not check who is asking. | **Fixed 2026-11-15.** |
| [F-006](#f-006) | Low | Any signed-in cloud account can join any store. | Accepted for one store. Must change before a second store. |
| [F-007](#f-007) | Low | 8 style warnings from the code checker. | **Fixed 2026-11-15.** |
| [F-008](#f-008) | Medium | First-run setup could be run again on a PC that was already set up. | **Fixed 2026-11-15.** |
| [F-009](#f-009) | Medium | Cashiers can see what every item cost the store. | Open. Needs a decision from the owner. |
| [F-010](#f-010) | Low | A wrong PIN on "change my PIN" was not written to the activity log. | **Fixed 2026-11-15.** |
| [F-011](#f-011) | Low | Saving settings created the backup folder before checking for an admin. | **Fixed 2026-11-15.** |
| [F-012](#f-012) | Low | A staff id is not a secret, so the engine's checks rest on PIN-level security. | Open. Accepted for now. |
| [F-013](#f-013) | Medium | A sale the cloud permanently refuses stays on one PC and is retried forever. | **Fixed 2026-11-18.** Not yet in an installer. |
| [F-017](#f-017--any-cloud-account-can-claim-any-store-by-its-id-medium-only-with-several-owners-in-one-project) | Medium (only with several owners in one project) | Any signed-in cloud account that knows a store's id can link itself to that store. | Open. Found while planning the two-store test. |
| [F-016](#f-016--a-new-pc-can-be-locked-out-of-joining-by-the-background-sync-medium) | Medium | A new PC can fail to join a store if it takes more than about 2 minutes between "Find my store" and "Join". | **Fixed 2026-11-21.** Not yet in an installer. |

No Critical findings. Nothing found changes or loses a sale on the single PC in use today.

**Round 2, 2026-11-15.** F-001, F-005 and F-007 were fixed. Reviewing those fixes turned up
F-008 to F-013; the three small ones were fixed in the same round. None of it has been tested on
two PCs yet. See [the fix round](#fix-round-2026-11-15) at the bottom for what the owner must do.

---

## F-001

**Restoring another PC's backup file makes two PCs share one identity.** High. Found by reading the code on 2026-11-14. Not yet reproduced, because it needs two PCs.

A backup file is a full copy of one PC's database, including which PC it is: its name, its receipt prefix and its next receipt number. If PC 1's backup is restored onto PC 2, both PCs believe they are "Counter 1 / PC1".

- Both would issue the same receipt numbers. The cloud would keep both sales, since each has its own UUID, but two different sales would carry the same receipt number.
- Both would report as one PC in *PCs in this store*.

The first-run screen made this likely. Its *Restore from a backup file* option said "To use a copy from a USB drive or another PC, copy the file into that folder first."

This does not affect restoring a PC's own backup, or replacing a dead PC with a new one using the dead PC's backup. In both cases only one PC holds that identity.

**Fixed 2026-11-15**, in four parts:

1. The first-run restore now asks "Is this PC replacing the PC that backup came from?" before it restores anything.
   - *Yes, that PC is gone*: restore, as before.
   - *No, that PC still works*: it explains what would go wrong and sends them to *Join a store*, which gives this PC its own name and its own prefix.
2. The hint on that screen no longer suggests copying a file from another working PC, and warns against it.
3. The cloud now refuses a second sale carrying a receipt number it already holds, and the PC shows it as a sync problem naming that receipt number. The rule is `sales_receipt_number_unique` in `supabase/schema.sql`; the message is in `src-tauri/src/sync.rs`.
4. **A restore now steps this PC's receipt counter past anything it might reuse.** Without this, part 3 would have made things worse rather than better: a backup does not contain the sales made after it was taken, so a restored PC would re-issue receipt numbers the cloud already holds, and the cloud would refuse those perfectly ordinary sales. The sale would still go through at the till, but it would never reach the cloud.

   The new number is *whichever is higher — the counter in the backup, or the counter the PC had just before the restore — plus 1000*. When the PC is working and the owner is restoring an older copy, the second figure is exact. The 1000 is the margin for the case where the PC died and there is nothing left to read, so nobody knows how many sales happened after the backup. Receipt numbers only have to be unique, not consecutive, so a gap costs nothing.

   Residual risk, worth knowing: if the PC's data is lost **and** the shop made more than 1000 sales after the backup was taken **and** it reopens before the internet comes back, numbers could still clash. Once the PC syncs, its own sales come back down and numbering corrects itself from there.

Still to test on two PCs, as part of S6-19 to S6-21: restore PC1's backup onto PC2, sell on both, confirm the cloud keeps one sale and the other PC shows the message, and confirm nothing is ever blocked at the till.

## F-002

**A file holding the Supabase passwords is still inside the project folder.** Medium.

`c:\pos-system-project\secrets\supabase-acc.md` contains the Supabase account and database passwords in plain text. The app does not use it. If the project folder is ever copied, zipped, or put on GitHub (one of the Step 5 options), the passwords go with it.

**Fix:** the owner deletes the `secrets` folder after saving the passwords in a password manager. Claude is not permitted to delete it.

## F-003

**The live cloud project accepts public sign-ups and has no tables yet.** Medium.

`check_cloud_security.py live` fails its first two checks. This is expected today, because live has not been set up. It is listed so the order of setup is not left to chance:

1. Turn **off** "Allow new users to sign up" first.
2. Then run `supabase/schema.sql`.
3. Then create the cloud account.

If the tables were created while sign-ups are still on, anyone holding a copy of the app could make an account and join the store.

**Fix:** done as ticket S6-30 at go-live, in that order. Re-run the script afterwards. It should show 5 passed (the write tests are skipped on live).

## F-004

**The engine has no automatic tests of its own.** Medium.

The data checks in this folder inspect what the app has already saved. They prove the records made so far are right. They do not exercise the engine's rules directly, so a future change could break one and nothing would say so until a hands-on test caught it.

The rules most worth protecting this way:

- money arithmetic (discounts, change, rounding of percent discounts),
- receipt numbering after a restore,
- a void restoring stock exactly once,
- admin-only commands refusing a cashier,
- the sync rules: a queued edit is not lost during an upload, an incoming older version does not overwrite a newer one, this PC's own record is never overwritten.

**Proposed fix:** add automatic tests that run with one command (`cargo test`) and are part of the release checklist in Step 5. About one day of work. Suggested as a new ticket at the start of Step 5.

The 2026-11-15 fix round makes this more urgent, not less: receipt numbering after a restore, and the admin checks listed in F-005, are now exactly the kind of rule that only a test will keep honest.

## F-005

**A few engine commands do not check who is asking.** Low.

Step 3 moved permission checks into the engine. All commands that change items, stock, staff, settings, backups or cloud sign-in check for an admin, and checkout checks for an active staff account. These did not check anything:

| Command | What it does | Risk |
|---|---|---|
| Hold, list and delete held sales | Parked carts on this PC | A held cart could be removed. No sale or stock is affected. |
| Today's overview, recent sales list | Read-only sales figures | A cashier could see the day's totals if they reached the command. The screens do not offer it to cashiers. |
| Print receipt, test print | Printing | Paper only. |
| PC list, backup file list, sync status | Read-only | Names and times only. |

Reaching these needs someone already at the PC with the app open, which is why this is Low.

**Fixed 2026-11-15.** Held sales and the printing commands now require a signed-in, active staff account. The sales figures (today's overview, recent sales) require an admin. Each command takes the person's id and the engine re-checks it in the database, the same as every other guarded command.

The PC list, backup list and sync status were deliberately left open: they show names and times only, and the status bar needs them before anyone has logged in.

## F-006

**Any signed-in cloud account can join any store.** Low. Accepted for now.

The cloud lets a signed-in account attach itself to a store by that store's id. This is safe today because sign-ups are off and the owner creates every account, so every account belongs to the one store.

It stops being safe the day a second store shares the same cloud project. Before then, joining must need an invitation or the owner's approval. Recorded here so it is not forgotten. Multiple stores are out of scope in the project brief.

## F-007

**8 style warnings from the code checker.** Low.

The stricter code checker (`cargo clippy`) reported 8 suggestions for simpler ways to write the same thing, in `backup.rs`, `sync.rs`, `commands/sync.rs`, `receipt.rs` and `util.rs`. None changed what the app does.

**Fixed 2026-11-15.** All eight applied, and `cargo clippy` is now completely clean. Worth adding to the release checklist so it stays that way.

## F-008

**First-run setup could be run again on a PC that was already set up.** Medium. Found 2026-11-15 while reviewing the F-005 fix.

The one-time setup command never checked whether setup had already happened. It needs no PIN and no admin, because it has to work on a brand-new PC where nobody can log in yet. On a PC already in use it would have created a second admin account under a new username, and renamed the store and the PC.

The screens never offer this, so using it needed someone able to send commands to the engine directly. That is the same reach as F-012.

**Fixed 2026-11-15.** The command now refuses once an active admin with a PIN exists, using the same test the first-run screen uses to decide whether to appear at all.

## F-009

**Cashiers can see what every item cost the store.** Medium. Found 2026-11-15.

The item list the cashier screen uses returns each item's cost price alongside its selling price. The screens never show it, but it is in the data the screen receives, so anyone who can open the app's developer tools on a cashier's PC can read the shop's margins.

**Needs a decision from the owner**, because it is a question about the shop rather than about code:

- Leave it. Simplest, and staff at the till can see the shelf price anyway.
- Send the cost only to admins, and leave it out of what the cashier screen receives. A small change in the engine and one query.

Either way, check that developer tools are switched off in the installed build, which would narrow this and F-012 considerably.

One limit to be clear about: the cost price is also sitting in the database file in `C:\StorePOS\data`, in every backup file, and in the cloud. Keeping it out of what the cashier screen receives closes the easy route, not every route. Anyone with Windows access to that folder can read it regardless.

## F-010

**A wrong PIN on "change my PIN" was not written to the activity log.** Low. Found 2026-11-15.

The owner's rule from 2026-11-14 is that PINs can be retried without limit and every failure is logged. Failed logins and failed admin approvals were logged. A wrong current PIN on the "change my PIN" screen was not, so repeated guessing there left no trace.

**Fixed 2026-11-15.** A wrong current PIN is now recorded as `failed_pin_change`, the same as a failed login.

## F-011

**Saving settings created the backup folder before checking for an admin.** Low. Found 2026-11-15.

The save-settings command created the chosen backup folder on disk, and only then checked that the person asking was an admin. Someone able to call the engine directly could have created folders anywhere the PC's Windows account can write. Nothing is read, changed or deleted, so this is Low.

**Fixed 2026-11-15.** The admin check now runs first.

## F-012

**A staff id is not a secret, so the engine's checks rest on PIN-level security.** Low. Accepted for now.

The login screen has to list everyone who can log in, so staff ids, including admins', are available to anything running inside the app's window. The engine's checks ask "is this id an active admin", not "is this person logged in right now". Someone who could send commands to the engine directly could therefore pass an admin's id and pass the check without knowing any PIN.

That id is enough for everything an admin can do, not just for looking: resetting any staff member's PIN (and then logging in as them), changing prices, adjusting stock, changing settings, and restoring a backup, which replaces all of this PC's data.

Voids are the exception: they need an admin's PIN typed at the moment of the void.

Two things make the surface bigger than it first looks:

- `tauri.conf.json` sets no content security policy, so anything that managed to run a script inside the app's window would have this reach. Confirm developer tools are switched off in the installed build.
- PINs are stored hashed, but a 6-digit PIN has only a million possibilities. Anyone who can copy the database file from `C:\StorePOS\data`, or any backup file, can work out the PINs offline in minutes. That is the realistic way in, and it is easier than the route above.

The project brief accepts PIN-level security for now, and the app is on shop PCs the owner controls. The proper fix is for the app to carry a session token that the engine checks, which is a larger change. Recorded so it is not forgotten.

## F-013

**A sale the cloud permanently refuses stays on one PC and is retried forever.** Medium. Found 2026-11-15.

If the cloud refuses a row for good (the receipt-number clash in F-001 is the realistic case), that row stays in the queue and is retried on every sync, one request at a time. Other changes still go up, so nothing at the till is blocked. But:

- That sale exists only on the PC that made it. It is missing from the cloud totals, from the daily cloud snapshot, and from what every other PC shows. If that PC later dies, the sale is gone, which is exactly what the brief says must never happen.
- Its item lines and stock movements may be stuck with it, or go up without it, so the cloud's stock can disagree with the till's.
- The pending count never returns to zero on its own, which trains staff to ignore the status indicator — and then they miss the next real problem.

**What to do today:** glance at the pending count at the close of each day. It should reach zero shortly after a sync. If it sits at the same non-zero number, something is stuck and the status bar says what.

**Proposed fix:** back off on rows that have failed many times, and show them separately as "needs attention" rather than counting them as pending. Small piece of work, best done alongside the sync testing in Step 6.

**Fixed 2026-11-18** (owner-approved plan, defaults chosen). What changed:

- A refused change now waits 1, 5, 15 minutes, then retries once an hour, for ever. It is never deleted. New and edited changes never wait. Review also found the old code ran a full sync round **every 5 seconds** while anything was refused; that is gone.
- A struggling cloud (HTTP 5xx, 429, 408) is no longer counted as a refusal: the round stops, nothing is charged, and it is retried at the Settings interval.
- The status bar's "waiting" excludes changes refused 3+ times; those show as **"N need attention"** (a link for admins, plain text for cashiers, also shown when the PC is not signed in).
- **Settings → Cloud sync → Needs attention** lists each problem in shop words (a sale's item lines are folded under it), the reason, tries and last try, with **Try again now** / **Try all again now** (admin only, logged as `sync_retry`). There is no discard button, on purpose. "Sync now" also retries refused changes at once.
- "Last synced" moves forward once a round gets through, even if a refused change remains, so "No sync for a day" means the PC really is not syncing.
- Also fixed while there: a database read error during upload no longer deletes the queue entry (only a row that is truly gone does), and a queued row for a table this version does not know can no longer restart the 5-second loop.
- No migration and no cloud schema change. 19 new engine tests (139 total), checked against deliberate breaks.

**Still open:** repairing a receipt-number clash (renumbering a refused sale) is a separate decision, left out by the owner's choice. While an item or staff edit is stuck, this PC also will not take newer cloud versions of that same record until it uploads (pre-existing behaviour).

---

## Fix round 2026-11-15

What the owner needs to do for this round to take effect:

1. **Before re-running `supabase/schema.sql`**, run this in the Supabase SQL Editor of the **test** project. It asks whether any two sales already share a receipt number:

   ```sql
   select store_id, receipt_number, count(*) as copies
   from sales
   group by store_id, receipt_number
   having count(*) > 1;
   ```

   - **No rows:** good. Run `schema.sql` top to bottom as usual.
   - **Some rows:** stop and say so. The new rule cannot be added while duplicates exist, and the whole file would fail at that line. Leftovers from an earlier reset are the likely cause, and they need clearing first.

2. **Re-run `supabase/schema.sql`** in the test project. Nothing else in the file has changed.

3. **Install the new build** when one is cut, then check by hand: the first-run restore question appears and both answers behave; a cashier can still hold, resume and print a receipt; an admin still sees today's totals and the recent sales list.

Not done, and worth knowing: no automatic tests cover any of this yet (F-004), and the two-PC case in F-001 can only be tested properly at Step 6.

---

## Round 3 (2026-11-17) — found by the new analytics data checks

Running `python -I docs/qa/scripts/check_local_data.py` against the owner's own PC turned up one
failure, unrelated to Analytics.

### F-014 · Two sessions left open on one PC (Low) — CAUSE FOUND, FIXED 2026-11-17

**Read the update at the end of this entry first.** The first write-up below guessed at the cause and
guessed wrong.

**What the check said:** L23, "Each PC has at most one person signed in" — Counter 1 has two
`device_sessions` rows with no `ended_at_utc` and no `end_reason`, both for `peter`, started
2026-11-15 at 16:13 and 16:34 UTC.

**Why it happens:** a session is closed when someone logs out, locks the screen, goes idle, or closes
the app. If the app stops without any of those — killed from Task Manager, a crash, or a power cut, all
of which happen during development — the row simply stays open. Nothing closes it afterwards.

**What it costs today:** very little. The figures, the receipts and the stock are untouched; this is the
"who is signed in" list in Settings. The visible effect is that the list can show people who are not
there, and "active sessions" over-counts.

**The fix, when it is worth doing:** on startup, close any session belonging to this PC that is still
open, with a reason of `app_closed` — the app already knows which PC it is, and it already has that
reason in the allowlist. One pass at startup, before the first login.

**Update, same day — the real cause, and the fix.**

It was not a crash leftover, and the startup cleanup described above already existed and already ran.
The actual cause: `device_sessions.end_reason` only allowed `'logout'`, `'idle_lock'` and
`'app_closed'`, but the Lock screen feature (0.5.3) writes a fourth value, `'manual_lock'`. The database
refused it, so **every deliberate screen-lock since 0.5.3 failed to close its session**. Proved directly
against the real migration files:

```
logout      -> accepted
idle_lock   -> accepted
app_closed  -> accepted
manual_lock -> REFUSED: CHECK constraint failed
```

Nobody saw it because `signOut` in `src/App.tsx` had a bare `catch {}`. The person was locked out, which
is what they asked for, so the screen looked right while the record was wrong.

**Fixed by:**

1. `src-tauri/migrations/006_session_manual_lock.sql` — rebuilds the table with all four values allowed
   (SQLite cannot alter a CHECK in place). Verified on a **copy** of the owner's database: 17 rows in,
   17 rows out, every id and column identical, indexes intact, and `manual_lock` then accepted.
2. `supabase/schema.sql` — the same four values, plus an idempotent fix-up block, because
   `create table if not exists` would never have updated a project that already has the table.
3. Two guard tests in `src-tauri/src/db.rs`: every reason the engine can write must be one the schema
   accepts, and an unknown reason must still be refused.
4. The bare `catch {}` now shows the engine's error as a message instead of hiding it.

**Still true:** the impact was only the "who is signed in" list. No money, stock, receipt or sales figure
was ever affected. The two stale rows close themselves on the next startup (as `app_closed`, which is
slightly wrong history and not worth a data-editing migration to correct; the activity log recorded the
real lock at the time).

**Owner action:** install the new build, then re-run `supabase/schema.sql` in the TEST project and then
LIVE. Do the cloud before a PC on the new build pushes a locked session — if it is the other way round
the push is refused and retried, not lost, but the status bar will show a sync problem until it is done.

### F-015 · `negative_stock_items` had no permission check (Low) — FIXED 2026-11-17

Found by the security review of the Stock outlook work, as something pre-existing and outside it.

`negative_stock_items` in `src-tauri/src/commands/stock.rs` read the list of items whose stock has gone
below zero without calling `require_admin` or `require_active_user` — the only stock command that did
not. Anything able to call the engine could read it.

**What it exposed:** item names and stock levels. No costs, no prices, no money, no names of people. So
the risk was small, and it is the same information an admin sees on the Inventory screen.

**Fixed:** the command now takes an `actor_id` and calls `require_admin` before reading anything, like
every other admin command. The only caller is the Inventory screen's Stock alerts tab, which is already
behind the admin check in the UI, so nothing changes for the owner.

This closes the last of the unguarded commands noted in QA finding F-005.

### F-016 · A new PC can be locked out of joining by the background sync (Medium)

Found in Step 6, part F3 (replacement PC) on 2026-11-21.

**What happened.** On an empty PC, "Join a store that already uses Store POS" is two steps: sign in to the cloud
("Find my store"), then press "Join". Signing in saves the cloud login straight away. The background sync starts a
round when the app opens and then every 2 minutes (1 to 5 is allowed). If a round fires between the two steps, it
downloads the whole store (items, staff, sales) into the still-empty PC. Pressing "Join" then fails with **"This PC
already has its own data, so it cannot join another store"**, because the join only works on an empty PC. The PC is
left half-set-up: it holds the store's data, but its own device row is still the empty placeholder ("My Store",
Counter 1, PC1), and the only way out is to clear the data folder by hand.

**Impact.** No sale or data is lost, and the shop is not affected. It blocks adding or replacing a PC if the person
setting it up is slow, and an owner would have no obvious way to recover. The first two joins in Step 6 worked
because the steps were done quickly.

**Workaround used in the test.** Set the sync interval to 5 minutes before setup (so the owner has up to 5 minutes), or
do both steps within a minute.

**Suggested fix (needs a plan; touches sync.rs and the setup commands).** The background sync should do nothing
until this PC has joined or created a store (for example, skip a round while the PC is still "fresh" and not yet
joined). One small change, plus a test.

**Related (same test).** A replacement PC cannot reuse the old PC's receipt prefix, because the cloud still lists the
old PC; it must take a new one (PC4), and the old "Counter 3" stays in the PC list for good. There is no way to
retire an old PC. Optional, small.

**Fixed 2026-11-21.** The background sync now skips a round while the PC is brand-new (no sales, items or staff
PINs) and has not joined a store (`sync::waiting_to_join`). Joining writes a `store_joined` mark inside the join
transaction, which lifts the hold, so a failed first download is still retried by itself. `Sync now`, sign-in and
the join's own download are untouched; every PC that already has staff, items or sales is untouched. Three new
tests (207 pass); code review: no problems. **Re-test:** on a clean PC with the normal 2-minute interval, the app
sat signed in to the cloud for about 8 minutes before "Join"; nothing was downloaded in that time (first sync at
the moment of joining), and Join succeeded, bringing all 4 items, 32 sales and the staff. Reaches real PCs in the
next version.

### F-017 · Any cloud account can claim any store by its id (Medium, only with several owners in one project)

Found 2026-11-21 reading `claim_store` in `supabase/schema.sql` for the two-store test.

`claim_store(p_store_id)` adds the signed-in account to `store_members` for the store id it is given, with no
check that the account has any right to that store. Row-level security then lets that account read and write the
whole store. Store ids are long random ids, so they cannot be guessed, and public sign-ups are off (the owner
creates every cloud account), so with ONE owner this is not a practical risk. It matters if several different
owners share one cloud project: an owner who learns another store's id could join it. Not exploited in the
two-store test (it would have left an extra membership in the test cloud).

**Possible fix (needs a plan; touches the cloud schema and joining):** only allow claiming a store that has no
member yet (first PC creating it), and make joining an existing store need a short code that an existing member
creates. **Or** keep one cloud project per owner, which avoids the problem completely. Isolation itself (what an
account can see) passed the two-store test.
