# Store POS — Project Documentation

> Copy saved on 2026-11-28; update sections changed on 2026-12-12 (manual updates). The living version is the online doc:
> <https://claude.ai/artifact/GakmNap3QRFTWyCrM1yMpX>
> This copy does not update itself when the online doc changes.

## Overview

Store POS is a point-of-sale app for one store in the Philippines that keeps selling with no internet. It has been live on one Windows PC since November 22, 2026. The cloud is used only to back up data and keep counters in step.

The owner chose an installed desktop app over a web app for three reasons:

1. Selling must never stop because the internet or cloud is down.
2. Local data must survive a browser being cleared or uninstalled.
3. A bad update must not reach every PC at once.

| Area | Status on November 28, 2026 |
| --- | --- |
| Real shop PC (Counter 1) | Version 0.9.0 installed by hand on December 12, connected to the live cloud project |
| Newest Windows installer | 0.9.0 (no automatic updates, no key) |
| Source code | Version 0.9.0 |
| Android tablet app | 0.9.0 built; update over 0.8.6 tested on an emulator; not production ready |
| Receipt printer and barcode scanner | Not yet tested on the real PC |
| BIR compliance | None by design; receipts print "THIS IS NOT A VALID RECEIPT" |

## System requirements

The system needs one or more Windows PCs; internet and a Supabase account are needed only for sync and cloud snapshots.

### Hardware and software for the store

| Item | Requirement | State |
| --- | --- | --- |
| Store PC | Windows 10 or 11. The brief plans for 3 or more PCs; the real shop runs 1 today | In use |
| WebView2 (Windows part that draws the screens) | The installer carries the small WebView2 setup program for PCs that lack it | In use |
| Internet | Any ordinary connection. Not needed to sell | Optional for selling |
| Receipt printer | Thermal ESC/POS printer, 58 mm or 80 mm, installed in Windows | Model not chosen, not tested |
| Barcode scanner | USB or Bluetooth scanner that types like a keyboard | Not tested on the real PC |
| Backup place | A folder on a second disk or USB stick. The real PC uses E:\\StorePOS-backups | In use |
| Android tablet (optional) | 10-inch, 4 GB RAM, Android 10 or later with Android System WebView 110 or later | Emulator tests only; no printing yet |

### Accounts and services

| Account | Purpose | Notes |
| --- | --- | --- |
| Supabase Free, LIVE project | Real shop data, snapshots | Public sign-ups switched off. Its old "updates" folder is unused since 2026-12-12 |
| Supabase Free, TEST project | Trying changes before release | Used by the practice virtual PCs |
| Store cloud account (email and password) | Lets a PC sync | One account for the whole store |

Free plan limits checked on November 13, 2026 ([Supabase pricing](https://supabase.com/pricing)): 500 MB database, 1 GB file storage, 5 GB download per month, 2 projects, pause after 1 week without activity, no built-in backups.

### What the system must do

| Area | Requirement |
| --- | --- |
| Selling | Add items by search, tap or barcode; change quantities; one whole-cart discount in pesos or percent; compute change; hold and resume a sale |
| Payment | Cash, or manual GCash with a typed reference number. No payment gateway |
| Voids | Need an admin PIN on the same PC, work offline, are logged, and restore stock |
| Receipts | Store name, date and time, receipt number, cashier, items, total, payment method, amount received, change, and a large "THIS IS NOT A VALID RECEIPT" |
| Inventory | Add, edit and archive items; price, cost, category, stock, low-stock level; restock, damage and correction with a reason; flag negative stock |
| Staff | Admin and cashier roles; username plus PIN; offline login; deactivate, never delete; activity log |
| Reports | Sales, transaction count, top items, per cashier, per PC, cash and GCash split, profit, stock outlook, spreadsheet (CSV) export |
| Sync | Save locally first, upload within seconds when online, retry every 1 to 5 minutes, never duplicate or lose a sale |
| Backup and recovery | Automatic and manual backup files, restore from file, cloud daily snapshot kept 30 days, restore items from a snapshot |
| Updates | Installed by hand on each PC (USB stick or AnyDesk), never during a sale; automatic backup before database changes |

### Rules that must always hold

- Money is stored as whole centavos, so ₱125.50 is stored as 12550.
- Stock is the sum of stock events. It is never overwritten.
- Items and staff are never deleted. Sales are never erased; a void is a new reversing event.
- Every record has a unique ID (UUID). Receipt numbers are unique per PC, for example PC1-000001.
- The engine checks permissions; hiding a button is not enough.
- Safety limits, from version 0.8.2: 9,999 of one item per line, 99,999 pieces of stock, and ₱1,000,000 for a sale, price, cost or amount received.

### Not in scope

BIR official receipts and VAT lines, payment gateways, shifts and cash-drawer counts, multiple stores, a local store hub, iPad or browser versions.

## What we did

Between November 13 and 25, 2026 the project went from a written proposal to a live Windows till and a test-stage Android tablet app.

### Build steps

| Step | What it covered | State |
| --- | --- | --- |
| 1. Proposal | Tools, local and cloud database design, sync and security | Approved November 13 |
| 2. Offline POS | Cashier screen, inventory, scanning, receipts | Done November 13 |
| 3. Logins and roles | PIN login, staff, activity log, per-cashier reports | Signed off November 14 |
| 4. Cloud sync | Upload and download, snapshots, backup and restore | Approved November 14 |
| 5. Installer and updates | Windows installer; self-update, pilot lane and roll-back were built, then replaced by manual updates on December 12 | Installer in use; updates by hand |
| 6. Multi-PC testing and go-live | 3 PCs, offline and clash cases, live setup | Cases passed; went live November 22; first-week check deferred |
| 7. Android tablet (added November 22) | Full till on a tablet | In progress |

### Build log, newest first

| Date | Version | What was done |
| --- | --- | --- |
| Dec 12 | Windows 0.9.0 | Automatic updates removed at the owner's request: no update key; each version installed by hand. Also brings the 0.8.3–0.8.6 restore preview and safer cloud sign-in to Windows |
| Nov 25 | Android 0.8.6 | Safer cloud sign-in; tablet no longer shows a waiting count |
| Nov 25 | Android 0.8.5 | Cloud made optional on tablet; short "Local" status; leftover sign-ins cleared on new store |
| Nov 25 | Android 0.8.4 | Fixed the tablet app sticking on "Starting…" found in 0.8.3 |
| Nov 24 | Android 0.8.3 | Tablet signing key, tablet self-update, first release build (do not install this one) |
| Nov 24 | In 0.8.3 | Restore checks and previews a backup first; spreadsheet save on tablet |
| Nov 23 | In 0.8.3 | Tablet backups kept in Documents so they survive uninstall |
| Nov 23 | Windows 0.8.2 | Safety limits, comma and stock-number fixes, barcode box first in Add item |
| Nov 22 | — | Step 7 started: Android tools, app on emulators, touch layout, number pad. Printing set aside on November 23 |
| Nov 22 | — | Went live: live cloud locked down, fresh store on the real PC, 10-minute check passed |
| Nov 19–21 | Windows 0.8.1 | Multi-PC tests on 3 PCs (all passed), two-store isolation test, fixed stale price and join failure |
| Nov 18 | Windows 0.8.0 | Self-update with signed files, pilot lane, promote and pull, one-click roll-back (in 0.8.1), retry rules for refused uploads |
| Nov 18 | — | Suppliers built, then removed the next day to keep the system simple |
| Nov 18 | Windows 0.7.0 | Analytics part two, test shop mode, faster checkout and scanning |
| Nov 16–17 | In 0.7.0 | Best sellers, categories, slow movers, stock outlook, per cashier and per PC, CSV export; figure checks; faster reports |
| Nov 16 | In 0.7.0 | New font weights, Settings side menu, unsaved-changes warning, pages on long lists |
| Nov 15 | Windows 0.6.0, 0.6.1 | Analytics part one with profit; daily snapshots also saved to disk |
| Nov 15 | Windows 0.5.1–0.5.3 | "Counter" look, item pictures, dark mode, account menu, first automated tests, QA fixes |
| Nov 14 | Windows 0.5.0 | First installer; start with Windows; one copy at a time |
| Nov 14 | — | Cloud sync built and approved; QA plan with 72 hands-on cases |
| Nov 13 | — | Proposal approved; offline POS and logins built |

Alongside the app we set up helper agents for review, testing and security (November 15), wrote work plans and a QA plan in `docs/`, and researched pricing for selling the system (November 16).

### Decisions the owner made along the way

- New PINs are exactly 6 digits. There are no weak-PIN rules and no lockout after wrong tries; each failure is logged.
- The local store hub was dropped. Shifts and cash counts stay out.
- The Windows installer is not code-signed for now.
- Updates are installed by hand on each PC, by USB stick or AnyDesk (December 12). No update signing key.
- Android changed from a read-only owner's phone to a full till on a tablet.
- Tablet printing, kiosk lock and the tablet's own cloud account are postponed.

## How the system works

Each PC holds its own full database and sells without the cloud; sync runs in the background.

```text
EACH WINDOWS PC                                 SUPABASE CLOUD

Screens (React; the scanner types here)
    ^
    |  commands
    v
Engine (Rust: rules, printing, sync)  <-sync->  Store database (row security)
    |                |                              |
    v                v                              v
SQLite database    Backup files                 Daily snapshots (30 days, no sales)
(C:\StorePOS\data)

New versions: installed by hand on each PC (USB stick or AnyDesk)

Other counters work the same way. They sync through the cloud, never directly.
```

| Topic | How it works |
| --- | --- |
| Upload | Within about 5 seconds when online, in batches. An entry leaves the queue only after the cloud confirms it |
| Download | Every 1 to 5 minutes, only what changed |
| No duplicates | Every record has a unique ID, so a retry is recognised |
| Edit clashes | For items and staff the newer version wins; on equal versions the later upload won in testing. PC clocks are not used |
| Offline stock | Two PCs can sell the last unit. Both sales are kept; stock goes negative and is flagged |
| Refused changes | Retried after 1, 5, 15, then 60 minutes; listed for an admin after 3 refusals |
| Cloud protection | Nothing can be deleted; sale lines, stock events and the activity log cannot be edited |
| Restore | Saves a safety copy and moves receipt numbers 1,000 ahead. A stricter file check and preview are not in a Windows installer yet |
| Updates | None automatic. A new installer is run by hand on each PC; data in `C:\StorePOS` is kept |

## Keys, passwords and PINs

The Android signing key is the most important thing to protect: if every copy is lost, tablets can no longer take a new version without being wiped and restored. The Windows app needs no key since December 12. No secret value is written in this document; keep it that way.

| Key or secret | Purpose | Where it lives | Secret? |
| --- | --- | --- | --- |
| Old Windows update key: `storepos-updater.key` (+ `.pub`) | **Deleted** on December 12 (every copy), after Counter 1 moved to 0.9.0. Not needed: updates are installed by hand | — | — |
| Android signing key: `storepos-android.jks` | Android accepts an update only if signed with the same key | `C:\Users\<you>\StorePOS-keys`; copies in `D:\StorePOS-keys-backup` and `E:\StorePOS-keys-backup` | Yes |
| Its password: `storepos-android.properties` | Lets the build use the Android key | Same folders, beside the key (owner's choice) | Yes |
| Old practice key: `rehearsal-updater.key` | **Deleted** on December 12 (every copy) | — | — |
| Supabase publishable key (`anon_key`) | Tells the app which cloud project to talk to | `C:\StorePOS\supabase-config.json`, and built into the app | No: reads nothing without sign-in |
| Supabase secret (`service_role`) key | Full control of the cloud database | Supabase dashboard only. The app never uses it and the build refuses it | Highly secret |
| Store cloud account (email + password) | Signs a PC in to the cloud | Owner's password manager or safe place. Not stored on the PC | Yes |
| Saved cloud sign-in (token) | Keeps the PC signed in | Inside the database and Windows backup files | Yes |
| Staff PINs | Log in and approve sensitive actions | Database, scrambled with Argon2 | Yes |

### Old update signing key (Windows), no longer used

- Since December 12, `npm run release` builds a plain installer and needs no key. PCs still on 0.8.6 or older keep looking for automatic updates, but none are uploaded any more.
- Every copy of `storepos-updater.key` and `rehearsal-updater.key` was deleted on December 12, once Counter 1 ran 0.9.0. The `StorePOS-keys` folders (main, D:, E:) now hold only the Android key; never delete those files.
- Still to do: empty the LIVE project's Storage → `updates` folder (nothing reads it any more).

### Android signing key

- **Use:** `npm run release:android` signs the tablet app with it. It is the only key a release needs.
- **Still to do:** copy the whole `StorePOS-keys` folder to a USB stick kept away from the PC. The D: and E: copies are in the same computer.
- **Check a release:** `apksigner verify --print-certs <file.apk>` must show this public fingerprint: `0B:BF:2A:7D:67:D8:A3:95:CE:A9:4B:96:47:92:F0:92:22:92:24:CA:4E:37:63:57:E9:F5:49:2A:FA:EC:A0:B4` (SHA-256).
- **If lost:** a tablet must be uploaded to the cloud, backed up off the device, uninstalled, reinstalled and restored. Follow `docs/release-checklist.md` step by step.

### Supabase publishable keys and the settings file

The file has one section for each cloud project:

```json
{
  "live": { "url": "https://<project>.supabase.co", "anon_key": "<publishable key>" },
  "test": { "url": "https://<project>.supabase.co", "anon_key": "<publishable key>" }
}
```

1. Copy each project's address and publishable key from the Supabase dashboard.
2. Save the file as `C:\StorePOS\supabase-config.json` on the build PC. The release build puts both into the app.
3. A store PC needs no file. If one exists there, it overrides the built-in values.

Never put a secret key in this file.

### Store cloud account

1. Create it once in the Supabase dashboard: Authentication → Users → Add user, with Auto Confirm.
2. Keep "Allow new users to sign up" switched off.
3. On each PC, an admin opens Settings → Cloud sync, chooses Live, and signs in once.
4. If the password is forgotten, reset it in Supabase.

All counters share this one account, so a lost device cannot be cut off on its own. A separate account for the tablet is planned but not built.

### Staff PINs

| Task | How |
| --- | --- |
| Log in | Pick your name, type your PIN. Works offline |
| Create a staff member | Admin: Staff tab. New PINs are exactly 6 digits |
| Change your own PIN | Name badge at the top → Change my PIN |
| Reset a forgotten PIN | Another admin resets it in the Staff tab |
| Approve a void | An admin types their PIN on that PC |

Keep a second admin account sealed away. If the only admin forgets the PIN, the way back is an older backup whose PIN is still known. There is no lockout after wrong PINs, so check the Activity log for failed attempts.

The practice shop has public sample PINs, for fake data only: Owner 111111, Ana 222222, Ben 333333.

### Keyboard keys on the cashier screen

| Key | Does |
| --- | --- |
| F2 | Jump to the search box |
| F8 | Hold the sale |
| F9 | Resume a held sale |
| F12 | Checkout |
| Enter | Confirm in a window; a scanner sends it after each barcode |
| Esc | Close the open window; clear the PIN pad |
| Backspace | Delete the last PIN or number-pad digit |

## How to use the system

Cashiers see only the Cashier screen; admins also see Inventory, Analytics, Activity, Staff and Settings.

### Set up a new PC

1. Run the installer, `StorePOS-<version>-setup.exe`. It is unsigned, so Windows shows a warning.
2. Choose one: set up a new store, **Join a store that already uses Store POS**, or **Restore from a backup file**.
3. New store: enter the store name, PC name, receipt prefix, your admin name, username and 6-digit PIN, then **Finish setup and start**.
4. Joining: sign in with the store cloud account (**Find my store**), then join. Give each PC a different receipt prefix, including a replacement PC.
5. In Settings, set the backup folder to a second disk or USB stick, and turn on opening with Windows.
6. In Settings → Cloud sync, choose Live and sign in.
7. In Settings → Receipt printer, choose the printer and paper width, then **Test print**.

### Sell

1. Log in.
2. Scan, search or tap items. Scanning the same item again adds 1.
3. Change quantities or add a discount if needed.
4. Press **Checkout** (F12), choose Cash or GCash, and enter the amount received. GCash needs the reference number.
5. Press **Complete sale**, then **Print Receipt** if wanted.

To park a sale, press F8; bring it back with F9. If a barcode is unknown, an admin can add the item on the spot.

### Admin tasks

| Task | Where |
| --- | --- |
| Add or edit an item | Inventory → **+ Add item**. Scan into the barcode box (box order changed in 0.8.2) |
| Restock, damage, correction | Inventory → **Stock** on the item row |
| Remove an item from selling | Inventory → **Archive** |
| Check low or negative stock | Inventory → **Stock alerts** |
| Void a sale | Inventory → **Recent sales**, give a reason, admin PIN |
| See figures and export them | Analytics, pick a period, **Save as spreadsheet** (files go to `C:\StorePOS\reports`) |
| See who did what | Activity |
| Manage staff | Staff |

### Sync, backup and recovery

- The status at the top shows Online or Offline, waiting changes and last sync. **Sync now** forces a round.
- If changes need attention, open Settings → Cloud sync to see why and try again.
- A backup file is written automatically once a day; the newest 14 automatic ones are kept. **Export backup now** makes one on demand.
- Settings → Backups → **Restore** replaces this PC's data with a chosen file, after saving a safety copy. Receipt numbers jump ahead by design.
- **Restore items from a cloud snapshot** brings back chosen item details from one of the last 30 days. Sales are not touched.

### Updates

Store POS does not update itself. For each new version, on each PC:

1. Copy `StorePOS-<version>-setup.exe` to the PC, from a USB stick or with AnyDesk's file transfer.
2. Finish or hold the current sale, then close Store POS.
3. Double-click the installer (**More info** → **Run anyway** if Windows warns). No need to uninstall first.
4. Store POS reopens on the new version. Settings → Updates shows the version number.

Sales, staff, items and settings stay in `C:\StorePOS`, which installing never touches. Try each new version on one PC for a full selling day before installing it on the rest. To see which PCs still need it, check the **App version** column in Settings → Cloud sync → *PCs in this store*. Going back to an older version is done by hand; the steps are in `docs/release-checklist.md`.

### Practice shop

Close the real app, then open **Store POS (TEST)** and choose **Fill with sample shop**. It uses `C:\StorePOS-TEST`, never syncs, and marks receipts as test.

## Developer guide

The source lives in `c:\pos-system-project`, and all 302 engine tests passed on November 28, 2026 (2 speed tests are off by default).

### What the build PC needs

- Node.js (22.17.1 on this PC), Rust (cargo 1.100.0) and Visual Studio Build Tools.
- `C:\StorePOS\supabase-config.json` for releases, and the `StorePOS-keys` folder for tablet releases.
- For Android only: Android Studio, SDK 36, build tools 36.0.0, NDK 29, the Rust Android targets, and Windows Developer Mode.

### Commands

| Command | What it does |
| --- | --- |
| `npm install` | Download the screen libraries |
| `npm run tauri dev` | Run the whole app (it uses the real shop data on this PC) |
| `npm run tauri:test` | Run the practice shop |
| `npm run build` | Type-check and build the screens |
| `cargo test` (in `src-tauri`) | Run the engine tests |
| `npm run release` | Build the Windows installer (no key needed) |
| `npm run release:android` | Build the signed tablet app |
| `npm run android:build:test` | Build the tablet practice app for emulators |

### Where things are

| Path | Contents |
| --- | --- |
| `src/` | Screens (React and TypeScript) |
| `src-tauri/src/` | Engine (Rust): rules, database, printing, sync |
| `src-tauri/migrations/` | 8 numbered database changes; add new ones, never edit old ones |
| `supabase/schema.sql` | Cloud tables and security rules |
| `release/`, `release-notes/` | Built versions and their change lists |
| `docs/` | Proposal, step notes, plans, test matrix, release checklist |
| `C:\StorePOS` | Real data, backups, cloud settings |
| `C:\StorePOS-TEST` | Practice shop data |

### Releasing a new version

1. Write `release-notes/<version>.txt` and raise the version in `src-tauri/Cargo.toml`.
2. If the cloud database changed, run `supabase/schema.sql` in TEST, then LIVE, first.
3. Run `npm run release`. It writes the installer and `WHAT-CHANGED.txt` to `release/<version>/`.
4. Install it by hand on one PC and use it for a full selling day.
5. Install it on the other PCs, then check every PC's App version under *PCs in this store*.
6. Copy the `release` folder to a safe second place.

Full steps, including tablet releases and roll-back, are in `docs/release-checklist.md`. Build only when the owner asks.

## Open items, risks and next steps

The biggest risk is losing this computer: the project folder is not under version control, and no copy of the code or keys outside this PC is recorded.

### Next steps, most important first

- [ ] Copy the project folder, `StorePOS-keys` and `supabase-config.json` to a drive kept away from this PC
- [ ] On the real shop PC: set the real store name and items, and archive the test items
- [ ] Make one sale with the internet off and confirm it uploads later
- [ ] Test a real receipt printer and barcode scanner
- [ ] Compare one day's Analytics figures with the receipts or cash count
- [ ] Glance at the sync status daily during the first selling week
- [ ] Decide whether to install 0.8.2 on the real PC (it adds safety limits and input fixes)
- [ ] Decide whether cashiers may see item cost prices

### Known gaps and limits

| Area | Gap | What it means |
| --- | --- | --- |
| Backups | Daily files sit on a second disk inside the same PC | Synced sales are also in the cloud; keep a file copy off the PC too |
| Cloud snapshots | Hold items, staff, PC names and store, not sales | Sales history relies on sync and backup files |
| Supabase Free | A project pauses after 1 week idle; no separate keep-alive ping was built | Unpause it in the dashboard; selling is not affected |
| Security | No lockout on wrong PINs; cashiers receive item costs | Accepted or awaiting the owner's decision |
| Sync | A sale refused by the cloud stays on its PC only | It shows under "need attention" |
| Installer | Not code-signed | Windows shows a warning |
| Android | No printing, no kiosk lock, no own cloud account, no real-tablet test; some cloud sign-in tests not run | Do not use it for the real shop yet |
| Android 0.8.3 | Sticks on "Starting…" | Never install or upload it |
| Older notes | `docs/HANDOVER.md` stops at November 18; the findings table still shows the live-cloud item as open | Trust the test matrix for go-live status |
| Shop PC version | 0.8.1 lacks the 0.8.2 safety limits and input fixes. The restore preview and safer cloud sign-in have no Windows installer yet | They reach the shop only with a new release |

### Selling to other stores (idea stage)

The working idea is a one-time license per PC plus a monthly cloud fee per store. Before several owners share one cloud project, fix the gap that lets a signed-in account claim another store whose ID it knows (finding F-017). Copy protection for Windows PCs was built on 2026-12-15 (the owner unlocks each PC with a secret code, see [license-codes.md](license-codes.md)); the tablet has none yet.
