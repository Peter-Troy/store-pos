# Step 5: Installer and controlled updates (build notes)

Started 2026-11-14. The ticket-by-ticket plan, with checkboxes, is
[backlog/step-5-installer-and-updates.md](backlog/step-5-installer-and-updates.md). This file records what was
actually built and anything that differs from the plan.

Status: **in progress. Epic A (the installer) built and installed by the owner. Version 0.5.1 adds the new look and item pictures; 0.5.2 adds dark mode. Epics B to E not started.**

> **2026-12-12: automatic updates removed (owner's decision).** The owner did not want to keep and back
> up an update signing key, and chose to install each new version by hand on each PC (USB stick or
> AnyDesk). Removed from the code: the updater (Epic B), the pilot lane with promote and pull (Epic C), the
> one-click roll-back (Epic F), the tablet's in-app updates (T7-14) and the rehearsal builds. Kept: the
> installer (Epic A), the "newer database" guard (S5-20, Epic D) and the automatic backup before a database
> change. The sections below describe what was built at the time; the current steps are in
> [release-checklist.md](release-checklist.md). A copy of the code from before the change is on the
> owner's Desktop: `StorePOS-code-backup-2026-12-12-before-manual-updates.zip`.

## Owner decisions (2026-11-14)

| Decision | Choice |
|---|---|
| Code signing (S5-D1) | Unsigned for now. Staff click *More info → Run anyway* once per PC. |
| Where update files live (S5-D2) | Supabase Storage in the live project. |
| Pilot PC (S5-D3) | Counter 1 (PC1). |

## Epic A: the installer

| Ticket | Built as |
|---|---|
| S5-01 Installer | One `.exe` setup file (NSIS), installs for the current Windows user only, so no administrator password is needed. Start menu and desktop shortcuts. Version **0.5.0**. |
| S5-02 Works on a bare PC | The installer carries Microsoft's small WebView2 setup inside it and runs it only if the PC lacks WebView2. Windows 11 always has it. A Windows 10 PC without it needs internet once, during install. |
| S5-03 Cloud settings built in | The test and live addresses and **publishable** keys are built into the app from `C:\StorePOS\supabase-config.json` on the build PC. The build stops if a secret key is ever found there. A settings file on a PC still overrides the built-in ones, for testing. |
| S5-04 Data never touched | Data stays in `C:\StorePOS\data`, backups in `C:\StorePOS\backups`, the program in the user's own program folder. The uninstaller tells the person the data was kept. |
| S5-05 Only one copy | Opening Store POS while it is already open brings the open window to the front. The database is now opened only after this check, so a second launch can never touch it. |
| S5-06 Version shown | On the login screen and in Settings. Each PC records its version, and **Settings → PCs in this store** shows every PC's version. |
| S5-07 Start with Windows | A switch in Settings, off by default, admin only. Saved by Windows for that Windows user. |

### Changes behind the scenes

- **Version number has one home:** `src-tauri/Cargo.toml`. The installer, the update check and the screens all read it.
- **Local database upgrade `004_app_version`**: adds the version column to each PC's record. A backup is made automatically before it is applied, as with every upgrade.
- **Cloud: `supabase/schema.sql` gained one line** that adds the same column. Re-running the whole file in a project is safe and only adds what is missing.
- **Sync now tolerates a cloud that is one update behind.** If the app sends a column the cloud does not have yet, that column is left out and the rest of the row is still uploaded, instead of the row being refused. This is what lets a newly updated PC keep syncing before the cloud's schema update is run, and is a step towards S5-18.

### The installer file

- Built 2026-11-14: `src-tauri\target\release\bundle\nsis\Store POS_0.5.0_x64-setup.exe`, 5.5 MB.
- Needs Windows 10 or 11, 64-bit.
- Not signed (owner's choice), so Windows shows "Windows protected your PC" the first time. Click **More info**, then **Run anyway**.
- Built from this PC with `npm run tauri build`. A proper one-command release routine comes in Epic E.

## Owner to-do for Epic A

1. Re-run `supabase/schema.sql` in the **test** project (SQL Editor → paste all → Run). This adds the app-version column. Until then sync still works; the version just does not reach the cloud.
2. Install from the setup file and try it (details in the hand-over message).

## Version 0.5.1: new look and item pictures (2026-11-15)

A detour inside Step 5, at the owner's request. Plan: [design/ui-theme-plan.md](design/ui-theme-plan.md).
Design rules for future screens: [design/theme.md](design/theme.md).

**New look ("Counter" theme).** Warm light background, pine green for the one main action per screen, Cash in
green and GCash in blue, amber for warnings, red for void and errors. The total sits in a dark "till display".
The app carries its own typeface (Atkinson Hyperlegible), so it looks the same on every PC with no internet.

**Easier at the counter.**
- Keyboard: F2 search, F8 hold, F9 resume, F12 checkout, Enter completes the sale, Esc closes any dialog.
- Payment: one Cash / GCash switch, larger quick-cash buttons, and "Short by ₱X" when the cash is not enough.
- After a sale, the change is the headline.
- A second Enter or a double-click on *Complete sale* can no longer ring the same cart up twice.
- An amber TEST strip across the top while the PC is on the test cloud project.
- Error messages stay 7 seconds (was 4) and close when clicked.

**Item pictures.** One picture per item, added in Inventory → Edit. Shown on the cashier screen and in the
Inventory list. Details in [design/theme.md](design/theme.md).

| Part | Built as |
|---|---|
| Local database | Upgrade `005_item_images`: a new table, one row per item. A backup is made before it is applied. |
| Size | The app shrinks any photo to a 320-pixel square, about 20 KB. A thousand items is about 25 MB. |
| Sync | The pictures table joins the normal sync queue. Pictures upload 10 at a time and download 25 at a time. Newest version wins, the same rule as items. |
| Removing a picture | The row is kept and emptied, so the removal reaches the other PCs. Nothing is deleted. |
| Cloud | `supabase/schema.sql` gained the `item_images` table with the same protections as the others. |
| Permissions | Adding or removing a picture is admin only, checked in the engine, and written to the activity log. |

**How it was checked.** Both halves compile. The picture rules were run against a scratch copy of the real
database (set, replace, remove, refuse a picture for a missing item, ignore an older copy from another PC).
Every main screen was photographed at 1366 × 768 using the real screens with made-up data
(`docs/qa/visual/harness.html`), which found and fixed three layout faults before release.
Not yet checked: choosing a real photo file in the installed app, and a picture travelling to the cloud.

### Owner to-do for 0.5.1

1. Re-run `supabase/schema.sql` in the **test** project (adds the pictures table). Until then, everything else
   syncs, but pictures wait in the queue and the status bar shows them as refused.
2. Install `Store POS_0.5.1_x64-setup.exe` over the current version.

## Version 0.5.2: dark mode (2026-11-15)

Plan and tickets: [backlog/ui-dark-mode.md](backlog/ui-dark-mode.md). Design rules: [design/theme.md](design/theme.md).

Each PC can now be set to **Light**, **Dark** or **Match Windows** in **Settings → Appearance**. Light stays
the default, so nothing changes on a PC until someone chooses otherwise.

| Part | Built as |
|---|---|
| Where the choice lives | That PC's own database (`app_settings`, key `theme`). It is **not** synced, so each PC is set on its own. No database upgrade was needed. |
| Who can change it | An admin, checked in the engine like every other setting. The change is written to the activity log. |
| No white flash | A small script in `index.html` applies the remembered choice before the first screen is drawn. |
| Match Windows | Follows the PC's own Windows setting and changes with it, with no restart. |
| The till display | In dark mode it becomes the **brightest** panel instead of the darkest, so the total is still the loudest thing on the screen. |
| Item pictures | Stay on white tiles (photos are saved on white), dimmed slightly so a wall of them does not glare. |
| The receipt preview | Stays paper-coloured in both modes: it shows what the printer will produce. |

**Also changed, in both looks:** a low-stock item card now has an amber border, not only amber text, so it is
not told by colour of text alone.

**Groundwork.** Every colour in the app is now a named value in one of two lists at the top of
`src/styles.css`, and no colour code appears anywhere else. About 24 were still typed into the rules before
this release; those would have stayed light. This is what makes the two looks possible, and a third one cheap.

**How it was checked.** Both halves compile. Every screen was photographed at 1366 × 768 in dark and in light
using the real screens with made-up data (`docs/qa/visual/harness.html?theme=dark`), which found and fixed
one fault (white picture tiles glaring). The light screenshots were taken again afterwards to prove the light
theme was not disturbed. Photographs are in [design/screenshots/](design/screenshots/), dark in
[design/screenshots/dark/](design/screenshots/dark/).

Not yet checked, because it needs the installed app on a real PC: that "Match Windows" follows a real Windows
setting change, and that a dark PC shows no white flash on a cold start.

### Owner to-do for 0.5.2

1. Install `Store POS_0.5.2_x64-setup.exe`. It includes 0.5.1 (the new look and item pictures), so there is no
   need to install that one first.
2. Still outstanding from 0.5.1: re-run `supabase/schema.sql` in the **test** project, which adds the table
   for item pictures. Everything else syncs without it.

---

## 0.5.3 — the account menu (2026-11-15)

Asked for by the owner: clicking your name in the top bar only offered "Change my PIN", which felt thin.

**What it is now.** The name badge opens a small menu with five things, the same five for an admin and a
cashier, because nothing in it reaches another person's data:

| Item | What it does |
|---|---|
| Account details | Your name, username, role, the store, which PC you are on, the app version. Read-only. |
| My sales today | **Your own** total, number of sales, cash and GCash split, discounts you gave, and anything voided. |
| Change my PIN | Unchanged, just moved into the menu. |
| Lock screen | Back to the login screen, your cart kept, PIN needed to carry on. |
| Log out | Moved in from the top bar, which is now tidier. |

**Engine.** One new command, `my_sales_today`. It is the first money figure a non-admin may ask for, so it
guards with `require_active_user` and filters every query by the same id the guard just checked — it cannot
be widened into a view of the shop. The admin-only `cashier_report` next to it, which lists everyone, is
untouched. `logout` gained a fourth reason word, `manual_lock`, so the activity log reads "Locked the
screen" and not "Locked after being left idle". No schema change, no migration.

**Two faults found in review and fixed.**

1. *The barcode scanner stopped working after using the menu.* A scanner is a keyboard: it types into
   whatever has focus. Opening the menu took focus off the scan box, so the next scan went nowhere, and a
   scan's trailing Enter pressed the badge instead. The menu now never takes focus from the scan box, and
   hands it back when a box closes.
2. *A cart could be sold under the wrong name.* The cart was saved once per PC
   (`storepos.cashier.cart`), so whoever signed in next inherited the cart the last person left — and
   checking it out recorded the sale against the **new** person. Now saved per person
   (`storepos.cashier.cart.<user id>`). This was true of a plain log out too, but "Lock screen" made it
   easy to hit. Side effect: a half-built cart on screen at upgrade time does not come back. Nothing was
   rung up, so no sale is lost; the items are re-scanned.

**How it was checked.** Both halves compile. The menu and both boxes were photographed in light and dark at
1366 × 768 through the harness (`harness.html?view=menu|account|mysales`). Reviewed by `code-reviewer` and
`payments-security`: no High or Critical findings, the SQL agrees with `today_overview`, and cash + GCash
always equals the total because the schema allows no third payment method.

**First automated tests in the project.** 9 `cargo test` cases cover `my_sales_today`: isolation between two
cashiers, voids kept out of the totals, the cash/GCash split adding up exactly, discounts from completed
sales only, yesterday ignored, deactivated and unknown users refused, and a cashier with no sales getting
zeroes. They were proved to be real by deleting the `cashier_id` filter, which failed five of them. The
shared harness is `src-tauri/src/testing.rs`; it builds an in-memory database from the real migrations and
never touches `C:\StorePOS`.

### Owner to-do for 0.5.3

1. Install `Store POS_0.5.3_x64-setup.exe`. It contains 0.5.1 and 0.5.2 as well, so those can be skipped.
2. Still outstanding from 0.5.1: re-run `supabase/schema.sql` in the **test** project (adds the item
   pictures table). Everything else syncs without it.

---

## 0.6.0 — Analytics, part one (2026-11-15)

Asked for by the owner: "I want visualisations of the data." Built to the plan in
[backlog/analytics.md](backlog/analytics.md), which the owner had already approved in outline. Three
decisions were settled first: **show profit** (AN-D2), **save as a spreadsheet** later (AN-D3, built in part
two), and **see part one before the rest**.

### What it is

A new **Analytics** tab, admin only.

| Part | What it shows |
|---|---|
| Period buttons | Today, Yesterday, Last 7 days, Last 30 days, This month, Last month, or two dates you pick |
| Summary tiles | Total sales, number of sales, average per sale, items sold, profit with margin, discounts, voids — each against the period before |
| Sales over time | A column per day; per hour when the period is one day; a line past 31 days |
| Busiest times | Weekday down the side, hour across the top, stronger green meaning more sold |
| Cash and GCash | One bar split in two, amounts printed on it |

Every chart has a **Show as table** button, so no figure is only reachable by hovering.

### How the figures are worked out

One engine module, `src-tauri/src/commands/analytics.rs`, with two admin-only commands
(`analytics_summary`, `analytics_time`). Same rules as the existing screens: completed sales only, voids
reported apart, the store's own day (`local_date`), whole centavos. Profit is takings (already after the
discount) minus the cost snapshot saved on each sale line, so changing an item's cost today cannot rewrite
what last month earned. No schema change and no migration — it only reads.

**Two honest limits, both stated on the screen:** figures cover every PC whose sales have reached this one,
and a void counts against the day the sale was originally made, not the day it was voided.

### Chart colours

The brand green (`--primary`) is too grey to read as a chart fill, so charts use `--chart-cash` (#0b7a54
light, #2fa87f dark) with `--chart-gcash` beside it. The pair was checked with a colour-blind separation
validator rather than picked by eye, and the busy-grid ramp is one hue with a measured step between each
level. Those hex values should not be nudged by hand. Amber and red stay reserved for warnings and are never
a series.

### What review found, and what was fixed

Four reviewers went over it. The figures were confirmed correct and in agreement with the existing
"Today's sales" screen. Three real faults were found and fixed:

1. **A hand-typed date could have stopped the till selling.** The date arithmetic ran while the database lock
   was held, and chrono panics at the ends of the calendar. A panic there poisons the lock, so every later
   sale on that PC would fail until the app restarted. Dates are now settled *before* the database is
   touched, every step is checked rather than assumed, and a period longer than about three years is refused
   with a plain message.
2. **Clicking periods quickly could show the wrong period's figures** under the right heading. A late answer
   to an abandoned click is now ignored.
3. **A backwards custom range** showed one period and measured another. The heading is now written from what
   the engine actually measured.

Also: the busy-times grid is now added up by the database instead of pulling every sale row into memory
while holding the lock; the daily chart looks days up by key instead of re-scanning; and an emptied date box
no longer produces an error.

### Tests

18 `cargo test` cases for analytics (42 in the suite). The one that matters most takes a week with two
cashiers, cash, GCash, a discount and a void, and proves the headline total, the daily chart, the busy-times
grid, and the weekday and hour totals all come to exactly the same money. Others cover the cost snapshot
surviving a later price change, sales either side of midnight, a month-boundary comparison, a void of an
older sale, and the over-long period being refused.

### How it was checked by eye

Both themes at 1366 × 768 through the harness
(`harness.html?view=analytics | analytics-day | analytics-30 | analytics-table`, `&theme=dark`). The
harness's fake engine now follows the range it is asked for, so a 30-day period really draws 30 columns and
label crowding shows up.

### Still to do (part two)

AN-03, AN-04, AN-08, AN-09, AN-10, AN-11 — best sellers, categories, slow movers, stock value and run-out,
per cashier and per PC, and folding Inventory's "Today's sales" into Analytics. Then AN-12 (save as a
spreadsheet), AN-14 (speed on a big history) and AN-15 (release). The per-PC "last synced" detail on the
freshness line is also still outstanding from AN-05.

### Owner to-do for 0.6.0

1. Install `Store POS_0.6.0_x64-setup.exe`. It contains 0.5.1, 0.5.2 and 0.5.3 as well.
2. Open **Analytics** and compare one day you remember against the screen (that is AN-15's test).
3. If profit looks too high, check the amber notice: it names the items sold with no cost entered.
4. Still outstanding from 0.5.1: re-run `supabase/schema.sql` in the **test** project.

---

## 0.6.1 — the snapshot history is kept on disk too (2026-11-15)

**The hole.** The cloud takes a daily snapshot of the master data at 11:55 pm and **deletes anything over
30 days old**. The Supabase Free plan has no backups of its own, so after 30 days that history was gone
everywhere. The nightly local backup covers this PC's own database, but not the cloud's agreed view.

**The fix, which adds no new infrastructure.** Straight after the daily local backup, the app now downloads
any daily snapshot it has not saved yet and writes it as a plain JSON file into a **`snapshots`** folder
inside the admin's backup folder. That folder is often a USB drive or a synced folder, so the history ends
up in two or three places. It reuses the cloud connection and the same `daily_snapshots` table the
"Restore items from a cloud snapshot" screen already reads.

| | |
|---|---|
| When | After the automatic daily backup, and also on "Export backup now", so it can be checked at once |
| Where | `<backup folder>\snapshots\store-pos-snapshot-YYYY-MM-DD.json` |
| What | The whole snapshot row: items (with costs), staff (**never** PIN hashes), PCs, the store record |
| Catch-up | A PC switched off for days fetches every missing day, oldest first |
| Kept | 730 days on disk, against the cloud's 30 — that is the point |

**What it does not cover.** Snapshots hold master data only. **Sales are not in them**; those are in the
full `.db` backup beside them. This protects the catalogue and the setup, not the takings.

### Decisions and details worth remembering

- Only days that are **over** are saved. The cloud writes a date's row at 11:55 pm, so saving "today" would
  freeze a half-made snapshot that is never revisited.
- The whole row is saved, not just the items, because `snapshot_item_changes` only reads the items but the
  row also holds staff, PCs and the store. It costs nothing extra.
- `auto_backup_if_due` now returns whether the daily moment came round. The cloud work cannot happen inside
  it: that function holds the database lock the till sells through, and the download must not.

### What review found, and what was fixed

Two reviewers went through it. No credential, token or PIN hash reaches the disk, and the admin guard on the
manual path is intact. Four real weaknesses were fixed:

1. **A power cut could have lost a day for ever.** The file was written without flushing to the disk itself,
   so a crash could leave the name with no contents — and an empty file counted as "already saved", so that
   day would never be fetched again. It is now flushed before being renamed into place, and an empty file is
   treated as missing.
2. **One bad day stopped all the others** and skipped the pruning. Each day is now kept or skipped on its
   own, and pruning always runs.
3. **Two writers at once** (the daily run and a manual backup) shared one part-file name. Each write now
   uses a one-off name.
4. **Dates from the cloud went straight into a file name.** They are now re-read as real dates first, so a
   value off the network can never steer where a file is written.

### Tell the owner

The files are plain text and not encrypted. They contain **item costs** and every staff member's username,
full name and role. If the backup folder syncs to Google Drive, that leaves the shop. Note that the `.db`
backups already in that folder are far more sensitive — they hold PIN hashes and every sale — so the
snapshots add little beyond what is already there. A Google account with two-step sign-in, or an encrypted
USB drive, is the sensible precaution.

**Tests:** 49 in the suite. The snapshot ones cover which days still need fetching, a PC catching up after
days switched off, an empty file being re-fetched, a clean write leaving no leftovers, and pruning never
touching a `.db` backup.

### Possible next step

These files are insurance you would currently read by hand. A "restore from a saved snapshot file" button,
alongside the existing "restore from a cloud snapshot", would make them usable without the cloud at all.

## Analytics, part two — what sells (2026-11-16, not packaged yet)

Tickets AN-03 and AN-08. The version was **not** raised and no installer was built: the owner asked for
packaging to wait until they say so. Everything below runs in `npm run tauri dev` and in the visual harness.

### What it adds

Three things under the existing charts on the Analytics screen, all for the period already chosen:

| Section | Shows |
|---|---|
| Best sellers | Every item that sold: quantity, sales, profit and its share. Sorted by Sales, Quantity or Profit. 25 to a page. |
| Sales by category | Horizontal bars, biggest first, the top 8 drawn and the rest behind "Show as table". |
| Not moving | Items with stock that sold nothing in the period, most money tied up first, with when each last sold. |

Clicking an item's name opens it in Inventory with the search box already filled in (and archived items
shown, if that item is archived, or the list would arrive empty).

### Two figures that will not match, on purpose

The headline **Total sales** tile is after a discount. The per-item **Sales** column is the sum of the line
totals, so it is *before* the discount. A discount is given on a whole basket, not on one line, so there is
no honest way to split it across items. Both are labelled on screen. The engine tests pin this: a ₱145
basket with ₱20 off reports ₱145 in the item table and ₱125 in the tile, and the gap is exactly the discount.

Likewise two different costs appear in one screen, and both are right: **profit** uses what each item cost
on the day it sold (the snapshot on the sale line), while **value tied up** in the Not moving list uses the
item's cost today, because that is what the goods on the shelf are worth now. The screen says so.

### Decisions that differ from the plan

- **No item picture in the best-sellers table.** The rows are dense; the picture added height without
  saying anything the name does not.
- **No "share of sales" column either.** It was built, the owner looked at it and dropped it on
  2026-11-16: the Sales column already tells you that. Share stayed on the per-category table.
- **Three sort buttons instead of click-to-sort column headings.** Easier to hit, and it says plainly what
  is being sorted.
- **"Last sold" is searched back one year only**, and never past the end of the period being looked at.
  The first bound stops one quiet item making the screen read the whole sales history; the second stops
  a look back at last October reporting a sale from this week.
- **Per cashier and per PC figures were built now** (the engine half of AN-03) although their screen is
  AN-10. It is the same pass over the same rows, so AN-10 is now a screen-only job.

### Tests

64 in the suite, up from 50. The 14 new ones cover the discount gap, the cost snapshot not moving when the
item's cost changes today, a renamed item staying one row, "No category", voided sales staying out, archived
items, every slow-mover rule, and a reconciliation test proving the per-cashier and per-PC totals add up to
the headline figure for the same period. The test-writer also deliberately broke each rule in turn — 16
breaks, all 16 caught by a failing test.

### Stock outlook (AN-04 and AN-09, same day)

A fourth card at the foot of Analytics: what the stock is worth at cost, which items are below zero, and
what runs out next. It **ignores the period buttons on purpose** — stock is what is on the shelf now, so
"when does it run out?" is a question about now. The selling rate always comes from the last 30 days, and
the card says so.

Two rules that keep it honest:

- The rate is pieces over the **whole** 30 days, not over the days the item happened to sell on. Something
  that sells 30 pieces on three busy days is 1 a day, not 10, or the screen would nag for a reorder weekly.
- An item that has sold on **fewer than three separate days** is left out with "not enough history" rather
  than given a made-up number. Rounding is always down, so a warning comes early rather than late.

Negative stock is kept in its own list and worded as a counting problem, not a reorder. Items at zero that
still sell well show "out now", which is the most urgent row there is.

A three-day **reorder** mark was built and then removed at the owner's request on 2026-11-16. A threshold
like that is only useful if it matches how long their supplier takes, and a mark that appears too late is
worse than no mark, because it still looks like a warning. The list is sorted soonest-first, which carries
the same information without claiming a line. Do not re-add a threshold unless the owner gives a number.

The 30-day divisor is derived from the window the function is given, not from the constant, so the rate can
never disagree with the dates printed beside it.

**Tests:** 77 in the suite, up from 64. The 13 new ones pin the rate rule, the three-day floor, rounding
down, both sort orders, negative stock contributing nothing to the value, archived items being excluded,
and voided sales counting towards neither the rate nor the selling-day count. 12 deliberate breaks, all 12
caught.

### People and PCs, and one place for sales figures (AN-10 and AN-11, 2026-11-17)

Two more cards: per cashier (sales, number of sales, average, discounts, and how many of their sales were
later voided) and per PC. Nothing on them can be sorted or ranked, on purpose.

The per-cashier card is the only screen in the app that puts named people's figures side by side, so it is
worded with care. A voided sale is counted against whoever rang it up, not whoever approved the void,
because the question is "how often does this person's work get undone?" — but a void can equally be a
customer changing their mind, a price typed wrong, or somebody still learning, and the card says so. There
is deliberately no "worst cashier" view and no way to sort by voids or discounts.

**Inventory's "Today's sales" tab is gone.** It is now a link that opens Analytics already set to Today.
The old `today_overview` engine command is deleted along with its structs, registration, wrapper and types:
two screens adding up the same money their own way is two answers waiting to disagree. Everything the old
tab showed is on the Analytics screen, and still admin-only.

### Still to do in part two

Nothing — part two is complete. Next: AN-12 the spreadsheet export, AN-14 the speed test on a large history
(the first index candidate is the "first stocked" query, see the backlog), and AN-15 the release.

## Epics C and D: pilot PC, promote, pull, and the "newer data" guard (2026-11-18, not packaged yet)

Built at the owner's request ("let's do Step 5 first"); owner chose **hand uploads** (no cloud key on the PC).
Not in any installer yet: it ships with the next version after 0.8.0, when the owner asks for one.

- **Two lanes.** `latest-pilot.json` (pilot PC only) and `latest.json` (every PC; same name as before, so 0.8.0
  PCs keep working). The pilot reads both and takes the newer (`update::fetch_best`); a missing pilot file is
  not an error. Switch: Settings → Updates → "This PC tries new versions first", admin-only in the engine
  (`set_update_pilot`), saved together with its activity-log line, stored in `app_settings` (never synced, but
  it is inside backups, so a restored copy of the pilot's data makes another PC a pilot: the checklist says so).
- **Scripts.** `npm run release` writes the pilot file only and refuses a version not above every released one.
  `npm run promote -- <v>` writes `latest.json` (refuses if a newer version is already promoted).
  `npm run pull -- <v>` only touches a lane that is offering `<v>`, sends the everyone lane back only to a
  version that was itself promoted, and marks `<v>` with `PULLED.txt`. The release folder IS the record of
  what each lane holds. Rehearsals: `--rehearsal` does the "upload" into `release/rehearsal/updates`, served by
  `npm run rehearsal:serve` on loopback :8765.
- **Newer-data guard (S5-20).** `db::check_not_newer` runs before any migration: a database that records a
  migration this build does not know is not opened. At start-up that is a Windows message box, then exit
  (before this, any start-up database error just meant no window). A restore of a newer backup is refused
  before the live data is touched. 0.8.0 and older do NOT have this guard; the roll-back steps warn about it.
- **Roll-back** is written in the checklist. The manual copy of a `before-update` backup has none of the
  in-app restore's receipt-number protection, so the steps require a full sync first (stop and ask if the PC
  cannot sync) and no selling until the first sync afterwards finishes.
- **Old/new versions syncing (S5-18):** the local half is proved by tests in `sync.rs`; the real two-PC check
  moved to Step 6, on the virtual PCs.
- Reviews: code-reviewer and payments-security found nothing blocking; all their real findings were fixed
  (promote moving backwards, restore message, a pilot-switch race, "Update now" clickable mid-check,
  setting + log not atomic, roll-back wording).

## Epic F: one-click roll-back (2026-11-18, not packaged yet)

Owner approved the plan with RB-D1 (refuse until synced), RB-D2 (refuse with held sales) and RB-D3 (missing
installer → manual steps). Settings → Updates → "Go back to version X" + admin PIN (`rollback.rs`,
`commands::update::{rollback_status, roll_back}`).

- **Which version:** the newest `before-update-<old>-to-<current>` backup, unless a roll-back FROM the current
  version happened after it (then it is stale and the button sends you to the manual steps). One step per press.
- **Installer:** must be in `C:\StorePOS\installers` with its `.sig` (so only versions that arrived as updates).
  Checked like the updater does (our key + signed version), then only a private copy of the checked bytes in
  %TEMP% is run, with `/P /UPDATE /R`. `allowDowngrades: true` is now explicit.
- **No database change:** backup, skip-version + log, installer. Data untouched.
- **Database changed:** needs 0 queued changes and 0 held sales (test shop excepted: drops them). Old file is
  checked (quick_check, same store + device), staged beside the live file, gets today's settings + cloud
  sign-in, its stale queue dropped, receipt counter moved past every receipt issued (+1000), skip + log; then
  one rename swaps it in. Sales since the update come back on the first sync (pull bookmarks are the old ones).
- **Safety:** everything re-checked under the till's lock just before changes; failure before the rename
  changes nothing; after it, the before-rollback backup is put back; double failure → message box and close.
- **Rehearsal:** `--practice-db-change` adds `900_rehearsal_practice` (feature `rehearsal-db-change`); a build
  with it but no rehearsal address fails to compile.
- `MIGRATIONS` is now built by the `migrations!` macro in db.rs — add new migrations at the end of that list.
