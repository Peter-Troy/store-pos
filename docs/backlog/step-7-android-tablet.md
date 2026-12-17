# Step 7: Store POS on an Android tablet (full till, touch screen)

Status: **plan APPROVED by the owner on 2026-11-22** (decisions T7-D1…D5 answered the same day). **Started
2026-11-22** at the owner's request, before Step 6's first-week check (the owner is not using the POS that week; that
check stays open in the Step 6 plan). No code until approved, and no building
until Step 6 is signed off (only its first-week check is left).

> **2026-12-12: the tablet's in-app updates (T7-14) were removed** with the PC's automatic updates, at the
> owner's request. The `.apk` is installed by hand on each tablet; `npm run promote/pull -- … --android` no
> longer exist. Current steps: [../release-checklist.md](../release-checklist.md) ("Tablet releases").

## What the owner asked for

*Owner, 2026-11-22:* "Think of it like the POS system on the PC, then we just made it into touch screen: the same
features from the PC, but made to work on an Android tablet."

This **replaces** the earlier choice of a read-only "owner's phone" first (that plan was withdrawn the same day). It is
the "full till" case in [docs/android-proposal.md](../android-proposal.md). Decisions that still stand: printers network
first, then Bluetooth; signed APK, no Play Store; a "lost device" switch; Android tools installed when Step 7 starts.

## The goal

An Android tablet that works as one more counter in the store, exactly like a PC:

- it sells, holds, voids, discounts and prints, and takes cash and GCash;
- it runs Inventory, Analytics, Staff, the activity log and Settings;
- it works offline and syncs through the cloud with the PCs;
- everything is usable by finger, with no keyboard or mouse.

**One engine for both.** The tablet runs the same engine as the PCs, so every money, stock and permission rule is the
same code and the same tests. What is new is the touch layout and the Android-specific parts: printing, file
locations, backups, installing and updating, and kiosk mode.

## What changes compared with the PC

| Part | On the tablet |
|---|---|
| Every rule (sales, voids, stock, logins, permissions, sync, reports) | Same engine code. Nothing re-written |
| Screens | Same screens, reworked for touch: bigger targets, on-screen number pad, no hover, no keyboard shortcuts needed |
| Receipt printing | Network printer first, then Bluetooth (the receipt itself is unchanged) |
| Barcode scanner | USB (OTG adapter) or Bluetooth scanner in keyboard mode works as on the PC; the on-screen keyboard must not pop up |
| Data and backups | Database in the app's own folder; automatic backup to a shared folder that survives an uninstall |
| Installing and updates | Signed APK; the app asks before updating, never mid-sale |
| Starting with Windows / single copy | Replaced by Android kiosk mode (screen pinning) |
| Cloud | Same tables and rules. The tablet gets **its own cloud account**, so it can be shut out alone if lost |

## Owner decisions needed before building

*All five answered by the owner on 2026-11-22: "all as suggested".*

- [x] **T7-D1 · Typing numbers.** **The app's own large number pad** for amounts, quantities and PINs (same look on
  every tablet, faster at the counter), not Android's keyboard.
- [x] **T7-D2 · Screen direction.** **Landscape only.** (AE-30 therefore checks that the screen stays landscape.)
- [x] **T7-D3 · Own cloud account for the tablet.** **Yes.** Today all PCs share one store cloud account; the tablet
  gets its own, so a lost tablet can be shut out without signing out the PCs.
- [x] **T7-D4 · Tablet size.** **10-inch, Android 10 or newer, 4 GB memory.** The exact model is chosen later; read it
  from Settings → About tablet.
- [x] **T7-D5 · Printer.** **Network first, then Bluetooth.** The printer model is still unknown, as on Windows; the
  emulator tests use a stand-in.

---

## Epic A · The engine runs on Android      [Claude]

#### T7-01 · Android tools on the development PC      [Claude + Owner · S]
- [x] Install Android Studio, SDK, NDK, emulator and x86_64 system images; set `JAVA_HOME`, `ANDROID_HOME`, `NDK_HOME`.
  *2026-11-22: Android Studio 2026.2.2 (bundled Java 25), platform android-36, build-tools 36.0.0, NDK 29.0.14206865,
  images android-29 and android-37.0 (google_apis, x86_64). Note: `sdkmanager` now forwards to the new Android CLI
  and needs `/` in package names (`ndk/29.0.14206865`); the old `;` names are skipped with no error.*
- [x] Add the four Android Rust targets.
- [x] Turn on Windows Hypervisor Platform (owner approves the admin prompt, then restarts). *Enabled 2026-11-22;
  restarted the same day.*
- [x] `emulator -accel-check` passes. The two Step 6 virtual PCs still start afterwards. *2026-11-22: "WHPX is
  installed and usable". Emulators created: E1_Tab10_Android10 (1280×800, Android 10), E2_Tab10_Android17
  (2560×1600, Android 17), E3_Tab8_Android17 (1280×800 at 8-inch density); all landscape, PC keyboard passed
  through, 4 GB. E1 and E2 booted (about 30 s) and reached the internet (Android 17 needs about 20 s after boot
  before its network answers). StorePOS-PC2 and PC3 started on their own after the restart and ran alongside
  the emulators.*

#### T7-02 · Android build of the project      [Claude · M]
- [x] `tauri android init`; Android project files added to the repo (signing files excluded). *2026-11-22, tauri-cli
  2.12.4, `src-tauri/gen/android`. Needed: Windows Developer Mode (Tauri links the engine file into the Android
  project), `#[tauri::mobile_entry_point]` on `run()`, and `icons/icon.png` (made from `icon.ico`, 32×32).*
- [x] App id `com.storepos.app`; test copy `com.storepos.app.test` with its own name and icon, TEST cloud only (the
  Android version of `--test`). *`npm run android:build` / `npm run android:build:test` (debug builds until the
  signing key, T7-13; from PowerShell call `npm.cmd`, because PowerShell drops the `--` before extra options such as
  `-t x86_64`). The engine opens the test shop when its own app id is `com.storepos.app.test`, and stops at start-up
  if the app's folder name disagrees (fails shut). Same launcher icon for now.*
- [x] The app opens on the emulator. *Android 17 (E2): real app → first-run setup; TEST app → orange TEST banner,
  "Fill with sample shop", no "Join a store". **Android 10 (E1): blank screen**, see "Findings" below.*

#### T7-03 · File locations from Android, not `C:\`      [Claude · M]
- [x] `mode.rs` root folder, `sync.rs` config path, backup and report folders come from the app's own folder on Android.
  Windows paths stay exactly as they are. *2026-11-22: `<app folder>/StorePOS` and `<app folder>/StorePOS-TEST`
  (e.g. `/data/user/0/com.storepos.app/StorePOS/data/store-pos.db`). Backups there for now (lost on uninstall;
  moving them is T7-11).*
- [x] Engine tests for both. All existing tests still pass. *209 passed (2 new: side-by-side Android folders, exact
  TEST app id). Code review done; its fixes applied (fail-shut TEST check, Android backup off, debug build scripts,
  Windows updater off on Android).*

#### Findings so far (T7-02 / T7-03)

| # | Finding | Status |
|---|---|---|
| F7-1 | **Android 10 emulator shows a blank screen.** Its built-in web engine (Android System WebView 74, from 2019) cannot read the app's modern JavaScript ("Unexpected token ?"). Android 17 has WebView 145 and works. Real tablets with Google Play update WebView themselves; the E1 emulator image has no Play Store. | **Owner chose A (2026-11-22):** the tablet must have Google Play so WebView stays current; the app shows a clear "update Android System WebView" message on an old one (T7-04); E1 moves to the Android 10 Play Store image. Store POS itself is still installed by APK, not from the Play Store. |
| F7-2 | Screens say "this PC" and show `C:\StorePOS-TEST` on the tablet. | Epic B (wording) |
| F7-3 | The page sits under Android's top status bar (clock, battery). | Epic B (layout) |
| F7-4 | The tablet still shows the default Tauri launcher icon; `icon.ico` is only 32×32. | Later (a proper large icon) |
| F7-5 | Gradle warns that Java 8 settings are obsolete. Harmless. | Tidy up in T7-14 |
| F7-6 | Start-up errors on Android only go to the log, not the screen. | **Fixed in T7-04:** "Store POS could not start" card |
| F7-8 | Name badges show "O(" / "A(" for the sample names "Owner (sample)" (initials taken from each word). Also on the PC. | **Fixed in T7-08:** words not starting with a letter or digit are skipped ("OW") |
| F7-9 | Keyboard-shortcut badges (F2, F8, F9, F12, Esc, Enter) still show on the tablet; harmless clutter. | T7-06 |
| F7-10 | Settings → Updates on the tablet reads "This tablet … pilot PC"; tablet updates are off until T7-14 anyway. | T7-14 |
| F7-11 | `SyncBar` shows the last sync error only as a mouse tooltip, which a tablet cannot see. | **Fixed in T7-06:** a tap on the sync chip shows the message |
| F7-12 | **Older, also on the PC (payments review):** a barcode scanned while the Payment dialog is open still adds the item behind it, and the total in the dialog changes. The engine has no top limit or overflow check on quantity and amount received. Switching the discount from ₱ to % keeps the number (500 pesos becomes 500 %, capped to the whole cart). | **Fixed 2026-11-22 (owner approved), PC and tablet:** scans refused while a window is open (except "Sale complete", which closes and starts the next sale), refused-scan digits taken back out of the Payment boxes; engine caps 9,999 per line, ₱1,000,000 per sale and per amount received, with overflow checks (18 limit tests, 227 total, mutation-checked); Payment window refuses an amount or a sale over ₱1,000,000 itself; every scan's digits are taken back out of whichever box had focus (discount, amount received, GCash reference, hold note, quick-add name and price) — this closed a way a scan into the PC's discount box could make a sale free; ₱/% switch clears the discount; % maths in whole numbers. Reviewed by code-reviewer and payments-security (twice). |
| F7-14 | **Payments review, outside checkout:** item price, cost, starting stock and stock adjustments have no upper limit (admin-only screens). A huge number could make the item list or profit figures fail. | **Fixed 2026-11-22 (owner approved), PC and tablet:** one shared `src-tauri/src/limits.rs`. Price and cost ₱0–₱1,000,000; low-stock level 0–99,999; opening stock 0–99,999; one stock adjustment up to 99,999 either way; checked in `save_item` (and quick-add), `adjust_stock` and "restore items from a snapshot". The item and stock forms show the same limits before sending. 26 new tests, 253 total, mutation-checked; payments-security and code review passed. |
| F7-15 | **Payments review:** the cloud database accepts any number, so a PC on an old version (or a stolen device's cloud sign-in) could still push an over-limit price or sale line to every PC; worst case the Analytics figures fail to add up. Selling is not affected. | **Built 2026-11-22 (owner approved):** 19 NOT VALID, re-runnable cloud rules in `supabase/schema.sql` (prices, costs, levels, sale amounts, quantities, stock changes, "amounts must add up", edit-number range), matching the till exactly (subtotal and line totals are not capped, because the till caps only the total after discount). Read-only pre-check `supabase/checks/f7-15-range-precheck.sql`. Plain sync message for a refused number (`sync.rs`). Reviewed (db-specialist, code-reviewer, payments-security ×2). **Run by the owner 2026-11-22: TEST (pre-check clean, 19 rules; live check re-sent 4 items, 5 sales, 8 lines, 5 movements unchanged = accepted, and an impossible price and stock change = refused, nothing left behind) and LIVE (pre-check clean, 19 rules). Real PC queue empty afterwards.** Known limits, documented: int4 cloud columns cap a subtotal at about ₱21.4M; the edit-number rule does not fully stop a deliberately bad upload freezing one item. |
| F7-16 | No automated test yet for "restore items from a snapshot" (it fetches from the cloud, so it needs splitting first, as checkout was). Its new limit check is reviewed by reading the code. | Small follow-up |
| F7-13 | **Emulator only, to confirm on real hardware (T7-19):** when Android's on-screen keyboard pops up, the emulator's injected key bursts arrive too slowly to count as a scan, so the digits land in the focused box. A real USB/Bluetooth scanner is far faster and Android normally hides its keyboard when one is connected. Money stays safe either way (Payment window and engine limits). | Check with a real scanner |
| F7-17 | Messages that come from the engine (sync, backups, errors) still say "this PC" on the tablet (about 47 places in `src-tauri`). | Small wording pass, any time |
| F7-18 | On the 8-inch tablet the item grid fits only about 4 tiles above the pager; it scrolls but is tight. | Polish (T7-06 follow-up) |
| F7-19 | On the 8-inch tablet the first-run setup card runs off the bottom ("Finish setup and start" cut off). | **Fixed in T7-08:** wider card, mode buttons on one row, button row pinned with the form no longer showing under it |
| F7-20 | With the keyboard sitting over the app, text boxes low on a full page (Settings, cloud sign-in) may be hidden under it; dialogs are handled. | **Fixed in T7-07:** the page gets room under it and the box is scrolled above the keyboard, also when moving box to box; on the 8-inch tablet a dialog's button row scrolls with the form while typing (it covered the box) |
| F7-21 | In the TEST shop, tapping "Local only" says to turn sync on in Settings, but the test shop never syncs. | Small wording fix |
| F7-22 | **Older, also on the PC; found in T7-07:** the price box read a comma as a thousands mark, so "12,50" was saved as ₱1,250.00 (`parsePesos` in `src/money.ts`); the same in amount received (change worked out from ₱5,025 for "50,25") and the discount. | **Fixed 2026-11-23 (owner approved), PC and tablet:** a comma is accepted only between thousands ("1,250", "12,500.75"); "12,50", "1,5", "100,25" are refused with "Use a full stop for centavos, e.g. 12.50" under the box. A discount that cannot be read (comma or not) blocks Checkout with "Fix the discount first"; the tablet discount pad opens empty for it; a saved cart is checked field by field on load. 22-input table: every valid amount reads exactly as before. Harness views `pay-comma`, `discount-comma`. Reviewed by payments-security and code-reviewer. |
| F7-23 | **From the F7-22 review, older, PC and tablet:** stock numbers (opening stock, low-stock level, stock adjustment) used `parseInt`, so "1,000" was read as 1 piece, "99,999" as 99, "1.5" as 1, "abc" as 0. | **Fixed 2026-11-23:** new `parsePieces()` in `src/money.ts` (same comma rule as money; minus sign only for a Correction). An unreadable number shows a plain message and blocks Save / Apply. 17-input table checked; code-reviewer clean. |
| F7-24 | **T7-11 security review, Medium:** a restore checks only that the file is a Store POS database with a store in it. A file planted in Downloads (by another app or a stranger) could carry extra database triggers or a made-up admin; it still needs an admin (or an empty, new install) to pick it and press Yes. Also applies to the PC, where the file must first be copied into the backup folder by hand. | **Fixed 2026-11-24 (owner approved).** Every restore, the tablet's picker and a new preview now refuse a file unless it has exactly the tables, indexes, views and triggers Store POS's migrations make (compared by type and name, spacing and line endings ignored), a plain migration record, no newer migration, and passes SQLite's damage check; trusted_schema off while reading. The restore copies the file privately (VACUUM INTO) and checks and restores only that copy (no swap after the check, no side files), and keeps this device's backup folder setting. Both restore questions show a preview (store, device and whether it is this one, sales and dates, staff, version) and the restore buttons stay off until it passes. 20 new tests (incl. triggers named schema_migrations / sqlite_*); checked against 14 real backups from 0.6.1 to 0.8.2, PC and tablet, none wrongly refused. Reviews: payments-security x2, code-reviewer x2, all fixes applied |
| F7-25 | **T7-11 security review, Medium (the old F-001 question):** restoring another device's backup makes this tablet take over that device's identity (name, receipt prefix). The only guard is the "Yes — that PC is gone" button. | **Owner decision 2026-11-24: keep as is** (same as the PC). The new preview marks a backup from another device in orange |
| F7-26 | If the daily copy to Documents fails (app closed mid-copy), that day's survivable copy waits until the next day; the copy in the app's own folder is still made. | Accepted (code review); "Save a backup to…" covers it by hand |
| F7-27 | **F7-24 security review, residual (accepted):** a backup is trusted for its data. The structure check stops hidden code, but a file prepared by someone else with the right structure could still carry made-up staff, a changed PIN (the preview cannot show PINs), edited stock, or queued changes that would upload on the next sync. Restore stays admin-only. | Accepted, same trust line as F7-25: only restore files Store POS made, from a place you control. Signing backups would close it; not planned |
| F7-28 | First-run "Restore from a backup file" text says Documents/StorePOS even in the TEST app (should say StorePOS-TEST, as Settings → Backups does). | Small wording fix, with F7-17 |
| F7-29 | Every APK so far is versionCode 1 / versionName 1.0: the app version is not passed to Android yet. Android refuses an update whose versionCode is not higher. | **Fixed in T7-14** (2026-11-24): versionCode from the version, 0.8.2 = 8002 |
| F7-30 | **Android 17 blocks the local network** for apps that target it, unless the person grants "Local network access" (ACCESS_LOCAL_NETWORK, a runtime permission). Found in the T7-14 practice run: the app could not reach this PC (10.0.2.2) while Chrome could; the internet (cloud) was reached in 25 ms. Declared in the manifest; granted on the emulator by adb for practice runs. | Not needed for the cloud or real updates. **Needed for a network receipt printer on an Android 17+ tablet**: ask for it in the app when printing (T7-09) comes back |
| F7-31 | **The app can stick on "Starting…"** with "state not managed for field `db`". Tauri creates the screen before the engine's start-up step, so the screen can ask for data before the database is open. Found 2026-11-25 running the real 0.8.3 release APK on the Android 17 emulator (arm64, translated): 5 of 5 launches. Not tried on a real tablet. | **Fixed in the code** (2026-11-25): the screen asks `startup_state` and calls nothing else until it says ready. Checked with a debug TEST build (arm64) on the same emulator: 15 of 15 restarts and 5 of 5 first-time starts opened; PC test shop opens. **Released as 0.8.4** (2026-11-25, `release/android/0.8.4`, not yet uploaded): that exact APK updated over 0.8.3 on the emulator, then 15 of 15 restarts and 5 of 5 first-time starts opened. **0.8.3 still has the fault: do not install or upload it** |
| F7-7 | **Debug builds are for the emulator only.** `npm run android:build` / `:test` make debug APKs: anyone with a USB cable and developer mode can copy the database (PIN hashes, sales, cloud sign-in) off a debug build. Never install one on a tablet that holds real shop data. Only the signed release build (T7-13 / T7-14) goes to the shop. | Rule until T7-14 |

#### T7-04 · Fence off the Windows-only parts      [Claude · S]
*Partly done in T7-02 (needed to build): single-copy guard and start-with-Windows are desktop-only; the
start-with-Windows switch reads "off" and refuses on Android; the Windows updater is off on Android.*
- [x] Windows printing, the Windows updater, roll-back, single-copy guard, start-with-Windows and the start-up message
  box are left out of the Android build; the start-up error becomes an on-screen page. *2026-11-22: printing says
  "not ready yet" on the tablet (T7-09/T7-10 add it); the updater and roll-back are off with tablet wording; start-up
  steps moved into `start_engine()`; on Android a failure shows a "Store POS could not start" card (plain reason,
  swipe-away instruction, small technical details, "(Store POS TEST app)" in the TEST app) and no database is opened.
  Also added (owner's choice A for F7-1): `index.html` shows "update Android System WebView" when the web engine is
  older than version 110. Tested on E1 (WebView 74 → message) and E2 (normal start; forced database failure → card;
  recovers after force-stop). Code review done, its notes applied.*
- [x] The Windows installer still builds and behaves the same (Windows QA scripts pass). *2026-11-22: engine tests
  209/209, clean Windows build, and the Windows app started once after the start-up change (test shop, dev mode):
  window titled "Store POS - TEST SHOP", test database written, real shop untouched, no errors. The installer itself
  is only built when the owner asks.*

## Epic B · Touch screen      [Claude + ui-ux]

The PC screens stay as they are; the tablet gets a touch layout of the same screens. Checked on the emulator and in
the visual harness, light and dark, after every change.

#### T7-05 · Touch rules for the whole app      [Claude · M]
- [x] Bigger touch targets, spacing for fingers, nothing that works only by hover or right-click, scrolling by swipe.
  *2026-11-22: one block at the end of `src/styles.css`, every rule under `:root[data-platform="tablet"]` (set by
  `index.html` on Android, `&tablet=1` in the harness; `src/platform.ts` has `isTablet()` / `deviceWord()`).
  56 px targets, 18 px inputs, `:active` press colours, stuck-hover reset, clear of Android's status bar
  (`viewport-fit=cover` + safe-area padding, finding F7-3 fixed). "this PC" → "this tablet" on the tablet;
  start-with-Windows row hidden; "Match the tablet".*
- [x] The app's own number pad (T7-D1) for amount received, quantities, discounts and PINs (builds on `PinPad.tsx`).
  *`src/components/NumberPad.tsx`: payment amount (pad beside the cash details), quantity (tap the number),
  discount. PINs already use `PinPad`. A scanner burst while a pad is open is ignored (tested). Android's
  keyboard stays hidden on the scan box (`mInputShown=false` on E2).*
- [x] Keyboard shortcuts (F2, F8, F9, F12) still work when a keyboard is plugged in; never needed.
- *Checked: Windows harness 48 screens before/after: no layout or wording change (only invisible letter-smoothing
  next to "this PC"). Real sale by touch on E2 (Android 17): TST-001166, 3 × Bath Soap + Biscuit Pack = ₱130,
  ₱500 typed on the pad, ₱370 change, stock went down. Reviews: code-reviewer and payments-security found no
  blocking issue; their notes applied (press colours, scan burst, backup wording, login edge colour).*

#### T7-06 · Cashier screen      [Claude · L]
- [x] Item tiles, search, cart with +/− and remove, discount, payment, hold/resume, void with admin PIN, receipt modal.
  *2026-11-22: top bar on one row at 8-inch; compact cart (3+ lines visible) on a small tablet, chosen once from
  the SCREEN size (`data-compact`, index.html), never the page height; every dialog fits the screen with its
  buttons pinned; keyboard badges hidden; Print Receipt disabled with a note until T7-09. Android's keyboard
  sits over the app (virtualKeyboard overlay + `--kb-h`), the open dialog shrinks above it and centres the box
  being typed in; after a sale the keyboard is put away. Voids are on the Inventory screen (T7-07).*
- [x] The scan box keeps focus for the scanner without popping up the on-screen keyboard. *Refocused after tile
  taps, +/−, Remove and closing any dialog; `mInputShown=false` on the emulator.*
- *Checked on emulators: E2 (10-inch): tile taps keep focus; sync chip tap shows its message; GCash typed with
  the keyboard up → reference and Complete sale visible, Enter completes (TST-001168…1170), keyboard hidden
  after, receipt in full incl. "THIS IS NOT A VALID RECEIPT". E3 (8-inch, real 213 dpi): compact layout on,
  3 cart lines visible, scan box keeps focus. Windows harness unchanged. Code review ×2, findings applied.*

#### T7-07 · Inventory, Analytics, Staff, Activity, Settings      [Claude · L]
- [x] Each screen usable by touch: tables that fit, forms with large fields, charts readable at tablet size.
  *2026-11-23: the T7-05 layer already covered most of it (56 px targets, tap tooltips and "Show as table" on every
  chart). Added: number keyboards on price, cost, low-stock level, opening stock, stock change and idle-lock minutes;
  Barcode column hidden on the 8-inch tablet (still in the edit form); short "last login" date; "Counter" instead of
  "PC" in the activity log, Analytics "Per counter" card and "Counters in this store" (those lists hold PCs and
  tablets); a visible note instead of the hover-only "You cannot deactivate yourself"; full pages make room for
  the keyboard (F7-20). Charts checked at 962 px wide: readable, no change needed.*
- [x] Settings shows Android-only choices (printer address, kiosk help) and hides Windows-only ones (start with Windows).
  *Printer pane on the tablet: plain "cannot print yet" note plus paper width (the printer address boxes come with
  T7-09, when they can print). "Keep cashiers inside the app": three screen-pinning steps (full setup T7-15). Backup
  folder shown read-only on the tablet (choosing one is T7-11). Start with Windows was already hidden.*
- *Checked: PC harness 20 screens before/after identical (only clock and cursor noise); tablet harness light/dark at
  1280×800 and 962×600 (new views `settings-printer`, and `&kb=N` fakes the keyboard); emulator E3 (8-inch): Settings
  box scrolled above the keyboard, Tab through the item form keeps each box in view, price/cost get the number
  keyboard, GCash reference + Enter completed TST-001175. code-reviewer and ui-ux reviewed; a first-draft rule that
  made every card scroll sideways broke the sticky table headers and was removed. Found F7-22 (comma in prices).*

#### T7-08 · Login and lock screen      [Claude · S]
- [x] Staff pick their name and type their PIN on the pad, same rules as the PC (6-digit new PINs, unlimited retries,
  failures logged).
  *2026-11-23: the rules were already the engine's (nothing changed there). On an 8-inch tablet the PIN pad and
  "Log in" ran off the bottom; the PIN step is now side by side on the tablet (name, greeting, Not me / Log in on the
  left, dots and keys on the right, 64–72 px keys). The idle lock and "Lock screen" use the same screen. Also F7-8
  (initials) and F7-19 (first-run card). Checked on E3: wrong PIN → "Wrong PIN. Please try again." and "Wrong PIN
  entered" in the activity log; right PIN logs in; Lock screen returns to the name list with the cart kept. PC PIN
  screen unchanged (one column).*

## Epic C · Printing      [Claude]

#### T7-09 · Network printer      [Claude · M]
*Set aside by the owner on 2026-11-23 ("ignore the network printer at the moment"). Not started; the tablet
keeps its "cannot print yet" note. Pick up when the owner asks.*
- [ ] Settings: printer address (IP) and port 9100, paper 58 or 80 mm, "Print test receipt".
- [ ] The engine sends the same receipt bytes it sends on Windows. Clear error when the printer cannot be reached;
  the sale is always saved first.

#### T7-10 · Bluetooth printer      [Claude · M]
*Skipped by the owner on 2026-11-23, together with T7-09: the tablet does not print for now. Its real-printer
checks in T7-19 and the printing part of the T7-20 pilot wait with it.*
- [ ] Small Android plugin; pick a paired printer in Settings; Bluetooth permission asked only when used.
- [ ] Out of paper, switched off, out of range: clear message, sale never lost. Tested on a real printer (T7-19).

## Epic D · Data safety      [Claude]

#### T7-11 · Backups that survive an uninstall      [Claude · M]
- [x] Automatic backup to Documents/StorePOS on the tablet, same schedule and file format as Windows.
  *2026-11-23: a small Android add-on written for this app (`src-tauri/plugins/storepos-files`, Kotlin + Rust, no
  storage permission needed) puts a copy of each backup into Documents/StorePOS (TEST app: StorePOS-TEST) through
  Android's MediaStore; newest 14 automatic and 5 manual kept there. **Every copy that leaves the app's own folder
  has no cloud sign-in** (`backup::shareable_copy`: the two sign-in keys deleted with secure_delete, then VACUUM;
  13 tests incl. a raw-bytes check). New: no automatic backup at all until the shop has a sale, item or staff PIN,
  so an empty copy can never be the newest one (also applies to the PC from its next version).*
- [x] "Export backup" and "Restore from backup file" use Android's file picker; a backup moves between tablet and PC.
  *Settings → Backups on the tablet: "Save a backup to…" (Android's save screen: Downloads, Documents, USB, Drive)
  and "Restore from a backup file…" (Android's file picker). A picked file is copied into the tablet's backup folder
  and goes through the normal restore and all its checks; it is deleted once restored, and at most 2 are kept.
  Files over 500 MB are refused.*
- [x] Android's own Google Drive auto-backup is switched off for this app (it would copy PIN hashes and could clone the
  device identity, like finding F-001). *Done early, 2026-11-22 (code review): `allowBackup="false"`,
  `fullBackupContent="false"`, `data_extraction_rules.xml` excludes everything; confirmed in both built apps.*
- [x] Empty database on startup: offer restore from the cloud, or from a backup file if offline (same as Windows).
  *First-run: "Join a store" (cloud, as before) and "Restore from a backup file" with **Choose a backup file…**,
  which feeds the existing "is this replacing the device that backup came from?" question.*
- *Checked on E3 (8-inch, Android 17), TEST app: save-as to Downloads + copy in Documents/StorePOS-TEST (3,530 sales,
  0 cloud keys); **uninstall → the Documents copy survived → reinstall → picked it → restored: 3,530 sales, receipt
  counter stepped to TST-002176, restore logged (AE-27 pass)**; Clear storage → first-run with the restore choice and
  no new empty backup (AE-28 pass). cargo test 266 pass; Windows build unchanged (all new engine code Android-only
  except the empty-shop rule). Reviews: code-reviewer (fixes applied: tidy picked/manual/temp files, answer-once in
  Kotlin), payments-security (no Critical/High; warning line added; two Medium items are F7-24/F7-25 below).
  Not tested: Android 10 (needs the real tablet, T7-19).*

#### T7-12 · CSV report export      [Claude · S]
- [x] Saved through Android's share menu or to Downloads.
  *2026-11-24: "Save as spreadsheet…" on the tablet opens Android's save screen (Downloads, Drive, USB) with the file
  marked as a spreadsheet (text/csv); the copy in the app's private folder is deleted either way, and any left by an
  app closed mid-save is swept on the next export. Logged only after a real save; Back = "Not saved. Nothing left the
  tablet." and no log entry. A save that fails partway deletes the half-written file. Checked on E3: cancel (no file,
  no log), save to Downloads (UTF-8 BOM, figures match the screen: 17,079.00 / 4,241.50 / 202 sales, one log entry).
  PC screenshots pixel-identical; only PC change is two error messages losing a run of spaces. Share menu (Messenger,
  Gmail) left for later if wanted. Reviews: code-reviewer + payments-security, fixes applied.*

## Epic E · Install, update, lock down      [Claude + Owner]

#### T7-13 · Signing key      [Claude + Owner · S]
- [x] Create the Android signing key in `%USERPROFILE%\StorePOS-keys`, never in the repo. Owner keeps a second copy
  (USB drive): a lost key means tablets cannot be updated without reinstalling.
  *2026-11-24: key made (`storepos-android.jks`, RSA 4096, "CN=Store POS", valid to 2054; random password in
  `storepos-android.properties` beside it, never shown or in the repo). SHA-256 0B:BF:2A:7D…EC:A0:B4 (full value in
  docs/release-checklist.md, with backup, checking and lost/copied steps). Release builds sign with it (build.gradle.kts);
  without it a release build stops with a plain message; debug/emulator builds unchanged (dry run: 0 release tasks).
  Proved on E3: signed TEST build verifies (apksigner v2, fingerprint matches); Android REFUSED it over the debug-signed
  app (signature mismatch, the protection working); after uninstall it installed, ran in release mode and restored a
  backup from Downloads. Reviews: code-reviewer + payments-security (no secret anywhere in the project, checked by
  searching for the password itself; doc fixes applied). Note: the emulator's TEST app is now the signed one, so the
  next debug build needs `adb uninstall com.storepos.app.test` first.*
- [x] **Owner:** copy the whole `StorePOS-keys` folder to the USB drive (and ideally a second place), away from the PC.
  *2026-11-24, at the owner's request (no USB drive yet): copied to `E:\StorePOS-keys-backup` and
  `D:\StorePOS-keys-backup`, two other physical disks in the same PC (not OneDrive); all 6 files checked byte for
  byte. Survives the C: disk failing or the folder being deleted, but NOT the whole PC being lost, stolen or burnt.
  **Still to do when a USB drive is bought:** copy the folder onto it and keep it away from the PC.*

#### T7-14 · Release routine and update check      [Claude · M]
- [x] The release routine also writes a signed APK; steps added to `docs/release-checklist.md`.
  *2026-11-24: `npm run release:android` (scripts/release-android.mjs, separate from the PC's `npm run release`):
  version from Cargo.toml, release notes required, ARM 64+32-bit, checks the tablet-key fingerprint and version with
  Android's own tools, signs with the update key FOR that version, writes release/android/<v>/ (apk +
  latest-android-pilot.json). `npm run promote/pull -- <v> --android`. F7-29 fixed: versionCode from the version
  (0.8.2 = 8002). Practice: `--rehearsal 0.8.90` (TEST app, rehearsal key, served from this PC).*
- [x] APK placed in the LIVE project's updates folder. The tablet checks, asks an admin, never offers mid-sale,
  makes a backup before a database upgrade, then hands over to Android's "Install update?" screen.
  *Engine: src-tauri/src/tablet_update.rs (own lane files, https only, 300 MB cap, minisign check bound to the
  version, backup + Documents copy + audit, then the add-on's installApk; first time it opens Android's "Install
  unknown apps" switch and carries on). Settings → Updates on the tablet (pilot switch, tablet wording, no "go back").
  **Practice run on E3 (Android 17), 0.8.90 → 0.8.91, all passed:** offer found via the pilot lane; a lane file
  claiming 0.8.92 with 0.8.91's file was REFUSED after download and logged; Update now blocked with items on the
  till; held sale kept through the update; unknown-apps switch → Android's "Update this app?" → App updated →
  versionCode 8091; pre-update backup in Documents/StorePOS-TEST; audit shows the refusal and the start. No-connection
  case: plain message, nothing changes. Found on the way: F7-30 (Android 17 local network permission). PC: 293 tests,
  Updates pane pixel-identical in 5 views. Reviews (code-reviewer + payments-security, twice each) → hardening, all
  applied: the add-on re-checks the file just before Android's installer (same SHA-256 as the checked bytes, Store
  POS's own app id, higher version, same signing key), opening the installer can no longer crash the app, "Allow from
  this source" is asked BEFORE the download, https-only redirects and the app file must be in the updates folder,
  150 MB cap, leftover copies cleared at start. **Second practice run, 0.8.92 → 0.8.93 on the hardened code:**
  declining the permission → "Nothing was changed" and no download; allowing → passed the last check → updated.
  Not verified on the emulator: the start-up clearing of cache/updates (release builds cannot be looked inside).*
- [x] Roll-back written down: Android refuses older versions over newer ones, so roll-back = ship a fixed higher
  version, or uninstall, reinstall and restore from backup.
  *docs/release-checklist.md "Tablet releases" → "Going back": pull, release a higher fix; last resort sync, save a
  backup off the tablet, uninstall, install the older apk by hand, restore (the before-update backup if the database
  changed).*

#### T7-15 · Kiosk mode      [Claude · S]
- [ ] Written setup steps: device passcode on, screen pinning on, so a cashier cannot leave the app.

#### T7-16 · Tablet's own cloud account and lost-tablet switch      [Claude + Owner · S]
- [ ] Owner creates a cloud account for the tablet (written steps, as for a PC). Admin signs the tablet in once.
- [ ] Lost tablet: owner removes that account in the Supabase dashboard; the tablet's next sync is refused with a
  clear message; the PCs carry on. Written steps.

## Epic F · Testing      [Claude + Owner]

#### T7-17 · Emulator tests      [Claude + Owner · M]
- [ ] Run the cases below on the emulator profiles. Write each run up in `docs/qa/runs/`. Failures go to
  `docs/qa/findings.md` before fixing.

#### T7-18 · Windows unaffected      [Claude · S]
- [ ] After each epic: `cargo test` all green, Windows QA scripts pass, PC 1 still sells and syncs as before.

#### T7-19 · Real tablet, printer and scanner      [Owner + Claude · M]
- [ ] Re-run AE-04 to AE-35 on the real tablet (TEST shop).
- [ ] Real printer: 20 receipts; out of paper, off, out of range. Real scanner: 50 scans in a minute.
- [ ] Tablet maker's battery saver left on: the app is not closed while open. Screen on for an 8-hour day.

#### T7-20 · Shop pilot      [Owner + Claude · S]
- [ ] One week as an extra till beside the PCs on LIVE. The PCs stay the main tills, so a problem never stops selling.
  Compare one day's tablet sales with its receipts.

### Emulator setup

- **Profiles:** E1 = 10-inch tablet, 1280×800, Android 10 (oldest supported); E2 = Pixel Tablet shape, 2560×1600,
  Android 17 (newest); E3 = 8-inch tablet, 1280×800, Android 17 (tightest layout). Created 2026-11-22 (T7-01).
- **Other PCs:** PC 1 and the two Step 6 virtual PCs on the TEST cloud supply the "other counters".
- **Printer stand-in:** a small program on the PC that listens on port 9100 and saves what it receives; the emulator
  reaches the PC at `10.0.2.2`.
- **Scanner stand-in:** a USB scanner on the PC types into the emulator; for repeatable runs, `adb shell input text <code>`
  then `adb shell input keyevent 66` (Enter).
- **No internet:** airplane mode, or `adb shell svc wifi disable` and `adb shell svc data disable`.

Run every case on E1 and E2; the layout case (AE-34) also on E3.

### Emulator test cases

| ID | Area | What to do | Passes when | Result |
| --- | --- | --- | --- | --- |
| AE-01 | Install | Install the TEST app on an empty emulator and open it | First-run setup appears and offers restore from cloud or file; no crash | Not run |
| AE-02 | Install | Register the tablet as "Tablet 1", prefix T1, then sync | It appears on PC 1 (TEST) with its own ID | Not run |
| AE-03 | Install | Install the TEST app and the real app side by side | Separate data; the TEST banner shows only in the TEST app | Not run |
| AE-04 | Selling | Cash sale of 3 items, type amount received | Change is right to the centavo; receipt T1-000001; stock goes down | Not run |
| AE-05 | Selling | GCash sale with a reference number | Reference is saved and shown in the summary and receipt | Not run |
| AE-06 | Selling | Same cart with a peso discount, then a % discount | Totals match the PC for the same cart, centavo for centavo | Not run |
| AE-07 | Selling | Hold a sale, start another, resume the first | Held cart comes back complete | Not run |
| AE-08 | Selling | Offline, void a sale with the admin PIN; try a cashier PIN too | Void logged, stock restored by a reversing entry; cashier PIN refused | Not run |
| AE-09 | Selling | Tap "Complete sale" twice very quickly | Exactly one sale is saved | Not run |
| AE-10 | Selling | Signed in as cashier, try every admin screen | Admin screens and admin actions are refused by the engine | Not run |
| AE-11 | Scanning | Script-scan a known barcode, then scan it again | Added with no tap; second scan makes quantity 2 | Not run |
| AE-12 | Scanning | Scan an unknown barcode as cashier, then as admin | "Item not found"; admin gets quick-add | Not run |
| AE-13 | Scanning | Scan after opening and closing each dialog | Scan box keeps focus; the on-screen keyboard never pops up | Not run |
| AE-14 | Scanning | Script 20 scans back to back | All 20 counted, none dropped or merged | Not run |
| AE-15 | Printing | Print to the stand-in printer at 10.0.2.2, port 9100 | Bytes match the PC's receipt for the same sale; "THIS IS NOT A VALID RECEIPT" present | Not run |
| AE-16 | Printing | Stop the stand-in printer, then print | Clear printer error; sale still saved; "Print again" works once it is back | Not run |
| AE-17 | Offline | Airplane mode, make 10 sales | All saved; status shows Offline and the right pending count | Not run |
| AE-18 | Sync | Turn the network back on | Pushed within seconds; PC 1 shows all 10; no duplicates | Not run |
| AE-19 | Sync | Turn on airplane mode in the middle of a push | Retried later; nothing lost, nothing doubled | Not run |
| AE-20 | Sync | Change one item's price on PC 1 and on the offline tablet, then sync both | Both end with the same price, chosen by the server's time | Not run |
| AE-21 | Sync | Set the tablet clock one day ahead, edit a price, sync | Tablet clock does not win; sync keeps working | Not run |
| AE-22 | Sync | Tablet and two virtual PCs sell one item offline until stock is negative, then sync | Every sale kept; item flagged as negative stock | Not run |
| AE-23 | Sync | Slow, weak network; make sales | Checkout never waits for the cloud | Not run |
| AE-24 | Lifecycle | Press Home with items in the cart, come back | Cart is intact | Not run |
| AE-25 | Lifecycle | Force-stop the app right after checkout (`adb shell am force-stop`) | Sale is there on reopen and still queued for sync | Not run |
| AE-26 | Lifecycle | Cold reboot the emulator, sign in offline | Data intact; offline login works | Not run |
| AE-27 | Data safety | Let the automatic backup run; uninstall; reinstall; restore from Documents/StorePOS | All sales back; device identity and receipt series not duplicated | **Pass (E3, 2026-11-23)**: 3,530 sales back, counter +1000 |
| AE-28 | Data safety | Android Settings → Clear storage, open the app | Empty-database flow offers restore from cloud | **Pass (E3, TEST app: file restore; cloud join covered by first-run)** |
| AE-29 | Data safety | Fill the emulator's storage, then try a sale | Clear message; database not damaged | Not run |
| AE-30 | Lifecycle | Turn the tablet sideways in the middle of a sale | Cart kept (or the screen stays landscape, per T7-D2) | Not run |
| AE-31 | Updates | Install version N, publish N+1 to the TEST updates folder | Admin is asked; not offered mid-sale; backup made before migration; data intact | Not run |
| AE-32 | Updates | Try to install N−1 over N | Android refuses; the written roll-back path works | Not run |
| AE-33 | Updates | Tablet on N, PCs on N+1, sell on both | Sync works both ways | Not run |
| AE-34 | Layout | Every screen on E1, E2, E3, light and dark, largest font | Usable by touch alone; large targets; no sideways scrolling | Not run |
| AE-35 | Kiosk | Turn on screen pinning, try to leave as cashier | Cannot leave without the device passcode | Not run |
| AE-36 | Lost tablet | Remove the tablet's cloud account, then sync the tablet | Clear refusal on the tablet; PCs keep syncing | Not run |
| AE-37 | Features | Go through every feature on the PC's menus | Each one exists and works on the tablet | Not run |

## Time estimate

Counted in working sessions with Claude (one sitting, like the ones that built Steps 2 to 6), plus the owner's time
for prompts and checks.

| Epic | Sessions | Owner's part |
|---|---|---|
| A. Engine on Android | 2–3 | Approve an admin prompt, one restart |
| B. Touch screen | 5–7 | Look at screenshots, approve each screen |
| C. Printing | 2–3 | A network or Bluetooth printer for the real test |
| D. Data safety | 2 | — |
| E. Install, update, lock down | 2–3 | Keep a copy of the signing key; create the tablet's cloud account |
| F. Testing | 3–4 | Real tablet, printer and scanner; a week's pilot |
| **Total** | **16–22** | |

About twice the read-only plan, because every screen gets a touch layout and printing, backups and kiosk mode come
back in. The biggest unknowns: Tauri's Android support (Epic A) and the printer, whose model is not known yet.

## Risks

| Risk | How we limit it |
|---|---|
| Touch work breaks the PC screens | PC layout kept separate; visual harness on both after every change; T7-18 after each epic |
| Lost sales on uninstall or "Clear storage" | Automatic backup to a shared folder; cloud sync; restore flow (AE-27, AE-28) |
| Stolen tablet holds sales, staff PIN hashes and a cloud sign-in | Device passcode (Android encrypts the app's data); own cloud account and lost-tablet switch (AE-36) |
| Printer turns out to be a kind we did not plan for | Network and Bluetooth first; tell Claude the model as soon as it is known |
| Signing key lost | Two copies from day one |
| No in-place roll-back | Test on the TEST copy first; written uninstall-reinstall-restore steps |
| Tablet maker's battery saver closes the app | Real-tablet check; kiosk mode; written setup per brand |
| Hypervisor Platform upsets the Step 6 virtual PCs | Checked straight after T7-01 |

## Order of work

T7-D1…D5 answered → A → B → C → D → E → F, stopping after each epic for the owner to check. Every code change gets
`code-reviewer` and `test-writer`; Epic B gets `ui-ux`; anything touching login, voids, PINs or the cloud account gets
`payments-security`.

Withdrawn the same day: the read-only "owner's phone" plan. A read-only cloud member type could still be useful
later (for example, an owner's phone for reports); not part of this step.
