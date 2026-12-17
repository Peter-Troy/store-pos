# Store POS: where things stand (handover, 2026-11-18)

> **Out of date on updates (2026-12-12).** Automatic updates, the pilot PC, promote/pull, the one-click
> roll-back and rehearsal builds were **removed** at the owner's request. New versions are installed by hand
> on each PC. Ignore every mention of them below, including the S5-24 rehearsal. Current steps:
> [release-checklist.md](release-checklist.md). Current status: [PROJECT-DOCUMENTATION.md](PROJECT-DOCUMENTATION.md).

Read this first when the project is picked up again. It lists what is finished, what the owner
still has to do, and what is left to build. The detail lives in `CLAUDE.md`, `docs/backlog/` and
`docs/qa/findings.md`.

## Where the project is

| Step | Status |
|---|---|
| 1. Proposal | Approved 2026-11-13 |
| 2. Offline POS | Done |
| 3. Logins and roles | Signed off 2026-11-14 |
| 4. Cloud sync | Approved 2026-11-14. Working on the TEST Supabase project. |
| 5. Installer and updates | **Built, waiting for the owner's rehearsal (S5-24).** Installer (A), self-updating (B, in 0.8.0), pilot PC + promote/pull + roll-back steps (C) and the "newer database" guard (D) are built. C and D ship in the next version after 0.8.0. |
| 6. Multi-PC testing and go-live | Not started |

Extra work done along the way:
- the Analytics screen;
- test mode;
- dark mode;
- pagination;
- the Settings redesign;
- the speed work (reports never slow the cashier screen, fast scanning and checkout).

**Installed version:** 0.7.0, built and installed 2026-11-18. The installer is at
`src-tauri\target\release\bundle\nsis\Store POS_0.7.0_x64-setup.exe`.

## Owner: do these before archiving

1. **Back up the project folder.** `c:\pos-system-project` is the only copy of the app's source code,
   and it is not in git. Copy the whole folder to a USB drive or a cloud drive. If you skip the
   `node_modules` and `src-tauri\target` folders, the copy is much smaller, and both can be rebuilt.
   Also keep a copy of `C:\StorePOS\supabase-config.json`. A new installer can't be built
   with cloud settings without it. Keep that file private.
2. **Check the real shop on 0.7.0.** Open Store POS. In Settings, the version should read
   0.7.0, and your items and past sales should still be there.
3. **Try test mode.** Double-click **Store POS (TEST)** on the desktop. Close the real app first,
   because only one copy runs at a time. Then:
   - Click **Fill with sample shop**, and sign in as Owner (sample) with PIN **111111**.
   - Check the orange banner, Inventory, Analytics, and a receipt with "*** TEST MODE ***" on it.
   - Use **Settings → Test shop → Reset** to wipe it.
4. **Re-run `supabase/schema.sql` in the TEST Supabase project** (SQL editor → paste → Run).
   The 0.7.0 app expects it (findings F-001 and F-014). Until then, some uploads are refused and
   retried, which shows as a sync warning. Nothing is lost.

## Owner: decisions and checks still open

- **F-009:** cashiers can currently see what each item cost the store. Decide whether that's OK.
- **The printer model and paper width (58 or 80 mm), and a USB barcode scanner** for a real test.
- **AN-15:** compare one real day's Analytics figures against that day's receipts or cash count.
- **One hands-on check:** open Analytics, restore a backup, and confirm the figures change to match.
- **Code signing:** the installer is unsigned for now (your choice), so Windows shows a warning.
  Revisit before installing on every PC.

## Left to build (a future session)

In order:

1. **Finish Step 5** (`docs/backlog/step-5-installer-and-updates.md`): the owner's full rehearsal (S5-24) with
   the rehearsal build, including a promote, a pull and one roll-back (S5-17). The real two-version sync
   check (S5-18) and the backup-before-database-upgrade check (S5-21) are left for Step 6 / the first release
   with a database change. The pilot lane and "newer database" guard need a version bump to ship (owner's call).
2. **Go-live setup of the LIVE Supabase project** (finding F-003):
   - run `schema.sql`;
   - turn off public sign-ups;
   - create the store's cloud account.
3. **Step 6:** test on 3 or more PCs with offline conflict cases, using the written test matrix
   (`docs/backlog/step-6-multi-pc-testing.md`). Move all PCs to the same version in one round.
4. **Smaller open items:**
   - **F-013:** a sale the cloud permanently refuses is retried forever on one PC.
   - `negative_stock_items` (in `src-tauri/src/commands/stock.rs`) doesn't check who is asking.
     It returns names and stock only, so this is minor.
   - One badly typed receipt number in the database (a 20-digit tail) would make checkout fail.
     The old code had the same weakness, and normal use can't cause it.
   - `stock.rs` reads one item's stock through the whole-shop view, which may be slow on years of
     history. This isn't measured yet. The scan and search fix in `commands/items.rs` shows the pattern.

## How to pick it up again

- Open `c:\pos-system-project` in Claude Code and say: *"Read docs/HANDOVER.md and CLAUDE.md, then
  tell me where we are."*
- `CLAUDE.md` holds the brief, the rules, and how to run and test everything.
- **Tests:** run `cargo test` from `src-tauri` (120 tests pass as of 2026-11-18). There are two
  speed tests, switched off by default, that need a scratch database built by
  `docs/qa/scripts/make_big_db.py`. See the comments at the top of `src-tauri/src/till_speed.rs` and
  the AN-14 notes in `docs/backlog/analytics.md`.
- **Standing rule:** no new version or installer unless the owner asks.
