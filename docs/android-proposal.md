# Store POS — Android Proposal

> **This file is a point-in-time copy.** The living version is the shared doc at
> <https://claude.ai/artifact/6CBCRs9rGJePFtKW4nuoUV>, where the owner can edit and comment.
> This copy exists so the plan travels with the code and survives a lost link.
>
> Snapshot taken: 2026-11-22 · Status: **owner answered the six decisions on 2026-11-22.**
> Android is now Step 7 in `CLAUDE.md`, starting after Step 6: a full till on a tablet.
> No code until a ticket plan is approved.

## Summary

Recommendation: if we add Android, build it as the **same Tauri app, compiled for Android**, so one engine holds every money, stock and permission rule on both Windows and Android. Test it on the Android emulator first, then on one real device, and only after Steps 5 and 6 are finished on Windows.

**This is a proposal only. No code is written and nothing in the build order changes.** Android is listed under "Not in scope for now" in the project brief. Approving this document would mean "this is the plan if we go ahead", not "start building". Adding Android to the build order is a separate decision for the owner (see Decisions needed).

What stays the same: offline-first selling, SQLite on the device, the cloud as backup and sync only, UUIDs, centavos, append-only stock, admin PIN for voids, "THIS IS NOT A VALID RECEIPT".

What is genuinely new work: receipt printing (Android has no Windows printer system), where the data and backups live, installing and updating (no Windows installer), and a layout for smaller touch screens. Most of the rest carries over.

Code base checked on 2026-11-22 at app version 0.8.1.

## What Android would be used for

This plan targets **an Android device as a full till**: it sells, prints and syncs exactly like a counter PC. That is the hardest case, so the other two uses below become subsets of it.

| Use | What it does | Why someone wants it | Extra work over a PC till |
| --- | --- | --- | --- |
| Full till (this plan) | Sell, print, void, hold, sync | Cheaper hardware than a PC; all-in-one Android POS terminals with a built-in receipt printer; future customers who own no Windows PC | Printing, storage, updates, touch layout |
| Stock handheld | Scan to check price and stock, record restocks and counts | Walk the shelves instead of carrying items to the counter | Camera or built-in scanner; small-screen layout |
| Owner's phone | Read-only today's sales and Analytics | Check the shop from home | Small-screen layout; reading only, no printing |

Open question for the owner: which of the three do you actually want first? If it is only the owner's phone, a much smaller plan is possible (see Decisions needed).

## Recommended approach

Build the Android version from **the same project**, using Tauri 2's Android support. Tauri 2 can package one app for Windows and for Android. The engine (Rust) is compiled for the phone's processor, and the screens (React) run in Android's built-in web view.

Why this matters: every rule that protects money and stock lives in the engine. With one engine, a fix to checkout, voids or sync reaches both kinds of device at once, and the 64+ automated tests protect both.

Windows-only parts are already fenced off in the code (for example, printing is marked "Windows only"). On Android those fences get an Android version instead.

| Option | Verdict | Reason |
| --- | --- | --- |
| Same Tauri app for Android | **Recommended** | One engine, one set of tests, same screens; only the Windows-specific parts are redone |
| Separate native Android app (Kotlin) | No | Every money and stock rule written twice; the two copies will drift apart |
| Flutter or React Native app | No | Same problem: a second engine, plus a new UI to build |
| Browser app / PWA on the tablet | No | Ruled out in the brief: browser data can be wiped, and that loses sales |

Known weak spot: Tauri's Android side is younger than its Windows side, and some plugins are desktop-only. The updater plugin's setup, for example, is documented for desktop only ([Tauri updater](https://v2.tauri.app/plugin/updater/)). Each plugin we use is listed in the next section with its Android plan.

## What carries over and what changes

About two thirds of the app carries over as it is. The changes cluster in five places: printing, file locations, installing and updating, start-up behaviour, and screen layout.

| Part of today's app | On Android | Work |
| --- | --- | --- |
| Sales, voids, holds, discounts, stock, logins, permissions, activity log, Analytics (engine) | Same code | None beyond testing |
| SQLite database (rusqlite, bundled) | Same code, file moves into the app's own storage | Small |
| Cloud sync (push, pull, retries, refused-row handling) | Same code; runs while the app is open | Small: check behaviour when Android pauses the app |
| Fixed paths: `C:\StorePOS`, `C:\StorePOS-TEST`, `supabase-config.json` (mode.rs, sync.rs) | Paths come from Android's app folder instead | Small but touches many files |
| Receipt printing (Windows print spooler, printer.rs) | Replaced: Bluetooth, network or built-in printer | **Large** (see Hardware) |
| Barcode scanning (scanner acts as a keyboard) | Same idea works with USB-OTG or Bluetooth scanners | Medium: stop the on-screen keyboard popping up on the scan box |
| Updater, roll-back, saved installers (update.rs, rollback.rs) | Replaced: no Windows installer on Android | **Large** (see Installing and updating) |
| Single-copy guard (single-instance plugin) | Not needed: Android runs one copy | Remove on Android |
| Start with Windows (autostart plugin) | Not available; use Android's "pin this app" kiosk mode | Small |
| Backup folder the admin chooses, CSV report export | Android limits folder access; use the share menu and the Downloads folder | Medium |
| Test shop (`--test` start-up flag) | Android has no start-up flags; ship a separate "Store POS TEST" app beside the real one | Small |
| Screens designed for 1366×768 with keyboard | Need a touch layout for a 10-inch tablet first; phones later | **Large** (UI work) |
| Start-up error box (Windows message box in lib.rs) | Needs an on-screen error page | Small |

## Hardware

The receipt layout itself (the ESC/POS bytes built in receipt.rs) is reused. Only the last step, "send these bytes to a printer", is new on Android.

**Devices.** Target a 10-inch Android tablet or an all-in-one Android POS terminal, Android 10 or newer, 4 GB memory, used in landscape. Phones come later and only for the owner's read-only view. The exact device list is a research task once the owner picks a use.

**Receipt printers**, in the order we would support them:

| Printer type | How the app reaches it | Work | Can the emulator test it? |
| --- | --- | --- | --- |
| Network printer (Wi-Fi or LAN, port 9100) | Engine opens a direct connection and sends the bytes | Small: plain Rust, no Android code | Yes, with a fake printer program on the PC |
| Bluetooth thermal printer (58 mm portable) | Small Android (Kotlin) plugin; Bluetooth permission prompt | Medium | No: the emulator has no Bluetooth printer |
| Built-in printer on a POS terminal | That maker's own Android library | Medium per maker; one maker at a time | No |
| USB printer through an OTG cable | Android USB plugin | Medium; leave until asked | No |

**Barcode scanners.** A USB (with an OTG adapter) or Bluetooth scanner set to "keyboard mode" types the code and presses Enter, just like on Windows, so today's scan logic works. One change: the scan box must not pop up the on-screen keyboard. Camera scanning is possible with Tauri's barcode plugin but is slower; keep it as a backup for the stock handheld only.

Still pending from the owner (also needed for Windows): printer model and paper width, and a scanner for testing.

## Data, backups and security

The biggest Android difference touches the owner's second concern in the brief: **local data must not be lost**. On Android, the app's database lives in a private folder that is deleted if the app is uninstalled or someone taps "Clear storage". That is the same kind of risk that ruled out a browser app, so it needs three guards:

1. **Automatic backup to a shared folder** (Documents/StorePOS on the tablet) that survives an uninstall. Same schedule and same file format as the Windows backups, so a backup can be restored on either kind of device.
2. **Cloud sync as usual**, so every sale is also in the cloud within seconds when online.
3. **The existing "empty database on startup" flow**: offer restore from the cloud, or from a backup file if offline.

Other rules:

- **Turn off Android's own Google Drive auto-backup for this app.** It would copy PIN hashes to a personal Google account, and restoring it onto a second tablet would clone the device identity and receipt series (the same problem as finding F-001).
- **Kiosk mode**: use Android's screen pinning so a cashier cannot leave the app or open settings without the device passcode.
- **Device passcode required** on every tablet. The app's private folder is then encrypted by Android, which is better protection than a plain `C:\` folder.
- **Permissions asked for**: internet, and Bluetooth only if a Bluetooth printer is used. Camera only if camera scanning is turned on. Nothing else.
- **PINs, roles, admin PIN for voids, activity log**: unchanged. All enforced in the engine.
- **New risk, a tablet is easy to carry off.** It holds the store's sales and the cloud sign-in. Proposal: an admin can mark a device as "lost" from another device, and the cloud then refuses its sign-in. This is new work and needs the owner's yes.

## Sync and a mixed Windows + Android store

No change to the sync design or the cloud schema. An Android till is just another registered device with its own UUID and its own receipt prefix (for example `T1-000123`). It pushes and pulls through the same Supabase tables, under the same per-store row-level security.

What must be true, and is tested in the plans below:

- A sale made offline on the tablet reaches the Windows PCs once the tablet is online, and the reverse.
- A price changed on a PC shows on the tablet after the next pull, and last-write-wins still uses the server's timestamp, never the tablet's clock. Tablet clocks drift and are easy to change.
- Retrying an upload never creates a duplicate (same UUIDs).
- Mixed app versions keep syncing, the same rule as between PCs.

One Android-specific behaviour: Android pauses apps that are in the background or when the screen is off. That is fine for a till that stays open, but a sale made just before the screen sleeps may wait until the app is opened again. The status indicator already shows pending changes, so the cashier can see it. We will **not** add hidden background sync on Android in the first version.

The monthly cloud fee in the owner's business plan is per store, so an extra Android till adds no cloud cost; it only adds rows.

## Installing and updating

Recommendation: install a **signed APK file directly** (no Play Store) for the pilot, and keep the same controlled-update rules as Windows.

How it would work:

1. We build a signed Android app file (APK). Every Android app must be signed with a key file ([Tauri Android signing](https://v2.tauri.app/distribute/sign/android/)). That key lives in `%USERPROFILE%\StorePOS-keys` beside the Windows update key, never in the project folder.
2. The new version is uploaded to the same update location as Windows (Supabase Storage in the LIVE project), with the same pilot lane: pilot device first, then promote or pull.
3. The app checks for a newer version, asks the admin, and never offers it during a sale. Android then shows its own "Install update?" screen, so nothing installs silently.
4. Before a database migration, the app exports a backup automatically, as on Windows.

| Topic | Windows today | Android |
| --- | --- | --- |
| Updater | Tauri updater plugin | Our own small check-and-download step; the plugin's documented setup is desktop-only |
| Roll back to the old version | Re-run the saved old installer | **Not possible in place.** Android refuses to install an older version over a newer one. Roll-back = ship a fixed higher version, or uninstall and restore from backup |
| First install | Run the installer | Allow "install unknown apps" once, open the APK |
| Lost signing key | New key, reinstall | **Serious:** existing tablets cannot take updates without uninstalling. The key must be backed up in two places |

Google Play (a private testing track) is an option later, mainly if the owner sells the app to other stores. It handles installs well but gives less control over when each device updates.

## Emulator test plan

The emulator is a pretend Android tablet that runs inside Windows. It lets us test selling, sync, offline behaviour, data safety and updates on this PC before anyone buys hardware. It cannot test Bluetooth printers, real scanners or real-world speed; those wait for the real-device plan.

**Ground rules**

- Only the **TEST** Supabase project and the **Store POS TEST** Android app are used. The LIVE project and the real shop on `C:\StorePOS` are never touched.
- Every run is written up in `docs/qa/runs/` with the date, app version and emulator profile, like the Windows QA runs.
- A failed case becomes a finding in `docs/qa/findings.md` before anything is fixed.

### One-time setup on the development PC

1. Install Android Studio. In its SDK Manager add: SDK Platform, Platform-Tools, NDK (Side by side), Build-Tools and Command-line Tools.
2. Set `JAVA_HOME` to Android Studio's bundled Java, and set `ANDROID_HOME` and `NDK_HOME` ([Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)).
3. Add the four Android Rust targets with `rustup target add` (aarch64, armv7, i686 and x86_64 Android).
4. Turn on the Windows feature **Windows Hypervisor Platform** and restart. CPU virtualisation must be on in the BIOS. Check with `emulator -accel-check`. Do not use the older AEHD driver: Google says it is retired on 31 December 2026 ([emulator acceleration](https://developer.android.com/studio/run/emulator-acceleration)).
5. Use x86_64 emulator images. They run fast on an Intel or AMD PC.
6. Start the app on the emulator with `tauri android dev`. Open `chrome://inspect` in Chrome on the PC to see the app's screen errors.

### Emulator profiles

| Profile | Pretend device | Android version | Why |
| --- | --- | --- | --- |
| E1 | 10-inch tablet, 1280×800, landscape | Android 10 | Oldest version we support |
| E2 | 10-inch tablet, 1920×1200, landscape | Newest stable at test time | Newest rules on permissions and background apps |
| E3 | 8-inch tablet, 1280×800 | Newest stable | Tightest till layout |
| E4 | Phone, portrait | Newest stable | Owner's read-only view only; run later |

Run the full case list on E1 and E2. On E3, run the layout cases (AE-34). Each profile is also run once in dark mode and once with Android's largest font size.

### Stand-ins for hardware

- **Printer:** a small program on the PC listens on port 9100 and saves whatever it receives to a file. The emulator reaches the PC at the address `10.0.2.2` (the emulator's standard name for its host PC). The saved bytes must match the Windows receipt for the same sale.
- **Scanner:** a USB scanner plugged into the PC types into the emulator window, because the emulator passes the PC keyboard through. For repeatable runs, a script types codes with `adb shell input text <code>` followed by Enter (`adb shell input keyevent 66`). This checks correctness, not speed.
- **No internet:** airplane mode in the emulator, or `adb shell svc wifi disable` and `adb shell svc data disable`.
- **Slow internet:** the emulator's Extended Controls, Cellular, set to a slow network and weak signal.

### Test cases

IDs start with AE (Android emulator) so they never clash with the Windows cases in `docs/qa/test-cases.md`. Set Result as each case is run (Not run / Pass / Fail / Blocked).

| ID | Area | What to do | Passes when | Result |
| --- | --- | --- | --- | --- |
| AE-01 | Install | Install the TEST app on an empty emulator and open it | First-run setup appears and offers restore from cloud or file; no crash | Not run |
| AE-02 | Install | Register the device as "Tablet 1", prefix T1, then sync | It appears on the Windows TEST app with its own ID | Not run |
| AE-03 | Install | Install the TEST app and the real app side by side | Separate data; the TEST banner shows only in the TEST app | Not run |
| AE-04 | Selling | Cash sale of 3 items, type amount received | Change is right to the centavo; receipt T1-000001; stock goes down | Not run |
| AE-05 | Selling | GCash sale with a reference number | Reference is saved and shown in the summary and receipt | Not run |
| AE-06 | Selling | Same cart with a peso discount, then a % discount | Totals match the Windows app for the same cart, centavo for centavo | Not run |
| AE-07 | Selling | Hold a sale, start another, resume the first | Held cart comes back complete | Not run |
| AE-08 | Selling | Offline, void a sale with the admin PIN; try a cashier PIN too | Void logged, stock restored by a reversing entry; cashier PIN refused | Not run |
| AE-09 | Selling | Tap "Complete sale" twice very quickly | Exactly one sale is saved | Not run |
| AE-10 | Selling | Signed in as cashier, try every admin screen | Admin screens and admin actions are refused by the engine | Not run |
| AE-11 | Scanning | Script-scan a known barcode, then scan it again | Added with no tap; second scan makes quantity 2 | Not run |
| AE-12 | Scanning | Scan an unknown barcode as cashier, then as admin | "Item not found"; admin gets quick-add | Not run |
| AE-13 | Scanning | Scan after opening and closing each dialog | Scan box keeps focus; the on-screen keyboard never pops up | Not run |
| AE-14 | Scanning | Script 20 scans back to back | All 20 counted, none dropped or merged | Not run |
| AE-15 | Printing | Print to the fake printer at 10.0.2.2, port 9100 | Bytes match the Windows receipt for the same sale; "THIS IS NOT A VALID RECEIPT" present | Not run |
| AE-16 | Printing | Stop the fake printer, then print | Clear printer error; sale still saved; "Print again" works once it is back | Not run |
| AE-17 | Offline | Airplane mode, make 10 sales | All saved; status shows Offline and the right pending count | Not run |
| AE-18 | Sync | Turn the network back on | Pushed within seconds; Windows TEST app shows all 10; no duplicates | Not run |
| AE-19 | Sync | Turn on airplane mode in the middle of a push | Retried later; nothing lost, nothing doubled | Not run |
| AE-20 | Sync | Change one item's price on Windows and on the offline tablet, then sync both | Both end with the same price, chosen by the server's time | Not run |
| AE-21 | Sync | Set the tablet clock one day ahead, edit a price, sync | Tablet clock does not win; sync keeps working | Not run |
| AE-22 | Sync | Two emulators and the Windows app sell one item offline until stock is negative, then sync | Every sale kept; item flagged as negative stock | Not run |
| AE-23 | Sync | Slow, weak network; make sales | Checkout never waits for the cloud | Not run |
| AE-24 | Lifecycle | Press Home with items in the cart, come back | Cart is intact | Not run |
| AE-25 | Lifecycle | Force-stop the app right after checkout (`adb shell am force-stop`) | Sale is there on reopen and still queued for sync | Not run |
| AE-26 | Lifecycle | Cold reboot the emulator, sign in offline | Data intact; offline login works | Not run |
| AE-27 | Data safety | Let the automatic backup run; uninstall; reinstall; restore from Documents/StorePOS | All sales back; device identity and receipt series not duplicated | Not run |
| AE-28 | Data safety | Android Settings, Clear storage, open the app | Empty-database flow offers restore from cloud | Not run |
| AE-29 | Data safety | Fill the emulator's storage, then try a sale | Clear message; database not damaged | Not run |
| AE-30 | Lifecycle | Rotate the screen in the middle of a sale | Cart kept (or rotation is locked to landscape) | Not run |
| AE-31 | Updates | Install version N, publish N+1 to the TEST update location | Admin is asked; not offered mid-sale; backup made before migration; data intact | Not run |
| AE-32 | Updates | Try to install N-1 over N | Android refuses; written roll-back path (uninstall and restore) works | Not run |
| AE-33 | Updates | Tablet on N, Windows on N+1, sell on both | Sync works both ways | Not run |
| AE-34 | Layout | Every screen on E1, E2, E3, light and dark, largest font | Usable in landscape; large touch targets; no sideways scrolling | Not run |
| AE-35 | Kiosk | Turn on screen pinning, try to leave as cashier | Cannot leave without the device passcode | Not run |

### When the emulator phase passes

- Every case passes on E1 and E2, and the layout cases pass on E3.
- Any failure in selling, sync or data safety (AE-04 to AE-09, AE-17 to AE-29) blocks the real-device phase until fixed and re-run.
- All 64+ automated engine tests still pass, plus new tests for the Android-only engine parts (paths, network printing).

### What the emulator cannot prove

- Bluetooth and built-in printers, and real paper (cut, width, darkness).
- A real scanner's speed: it types a whole code in a fraction of a second, faster than the script.
- Phone makers' battery savers, which can close a background app harder than plain Android does.
- Speed on a cheap tablet. The emulator borrows this PC's processor, so it is faster.
- Store Wi-Fi drops, screen glare and touch accuracy at the counter.

## Real-device test plan

After the emulator phase passes, one real tablet, one printer and one scanner are tested in the TEST shop, then piloted as an extra till beside the Windows PCs.

1. **Re-run the emulator cases** AE-04 to AE-35 on the real tablet.
2. **Hardware cases** that the emulator could not cover:
    - Pair the Bluetooth printer; print 20 receipts; check width, cut and darkness on 58 mm or 80 mm paper.
    - Printer out of paper, switched off, and carried out of range: clear message each time, sale never lost.
    - Real scanner: 50 scans in a minute, no missed or merged codes.
    - Phone maker's battery saver left on: the app is not closed while open on the counter.
    - Screen on for an 8-hour trading day: no slowdown, sync still current at closing.
    - Store Wi-Fi switched off and on during sales.
3. **Pilot in the real shop** for one week as an extra till. The Windows PCs stay the main tills, so a problem never stops selling. The owner compares one day's tablet sales against its receipts (the same check as AN-15 on Windows).

Results go in `docs/qa/runs/` like every other run.

## Build phases, effort and risks

Android would be four phases, each ending with the owner's confirmation, and none starting before Steps 5 and 6 are finished on Windows. A time estimate comes with the detailed ticket plan, once the owner picks a use and a printer.

| Phase | What gets built | Size |
| --- | --- | --- |
| A1. Engine on Android | Android build set up; fixed `C:\` paths replaced; Windows-only parts fenced; app opens on the emulator | Medium |
| A2. Till on the emulator | Network printing, touch layout, scan box, shared-folder backups, update check, TEST app | Large |
| A3. Real device | Bluetooth (or built-in) printer plugin, hardware cases, battery-saver fixes | Medium |
| A4. Shop pilot | One tablet beside the Windows PCs for one week | Small to build, a week to watch |

| Risk | What could go wrong | How we limit it |
| --- | --- | --- |
| Lost data on uninstall or "Clear storage" | Sales not yet synced are gone | Automatic backup to a shared folder; cloud sync; restore flow (AE-27, AE-28) |
| Touch layout work breaks Windows screens | Shared screens change for both | Visual harness checks of both layouts on every change |
| Tauri Android gaps | A plugin we need is desktop-only | Already known for the updater; our own small replacement |
| Printer variety | Each maker's built-in printer differs | Network and Bluetooth first; one built-in maker at a time |
| Signing key lost | Tablets cannot be updated without reinstalling | Key backed up in two places from day one |
| No in-place roll-back | A bad update cannot be undone with the old file | Pilot device first, as on Windows; written uninstall-and-restore steps |
| Phone maker battery savers | App closed while open | Real-device case; kiosk mode; written setup steps per brand |
| Delay to Windows go-live | Android work pushes back Step 6 | Do not start until Step 6 is signed off |

## Decisions needed from the owner

Owner's answers, 2026-11-22:

| # | Decision | Owner's answer |
| --- | --- | --- |
| 1 | Add Android to the build order? | **Yes, as Step 7**, started only after Step 6 is signed off |
| 2 | Which use first? | **Full till on an Android tablet**: same features as the PC, made for touch. (First answered "owner's phone, read-only"; changed by the owner the same day.) |
| 3 | Printer type | **Network first, then Bluetooth** (applies when a till is built) |
| 4 | Installing | **Signed APK directly** for the pilot; Google Play only if the app is sold to other stores |
| 5 | "Lost device" switch | **Yes**, if tablets are used |
| 6 | Android tools on the development PC | **Yes, when Step 7 starts** (about 10 GB and one restart) |

What answer 2 means: this proposal's "full till" plan applies as written. The ticket plan is `docs/backlog/step-7-android-tablet.md`, which carries the emulator cases forward (AE-01 to AE-37) and adds the tablet's own cloud account (decision 5).

## Recommendation and next action

Approve this as the Android plan, but **do not start it yet**. Finish Step 5 (your rehearsal) and Step 6 (multi-PC testing and go-live) on Windows first. That gives the Android version a proven engine and sync to build on, and keeps the shop's go-live on track.

Next action for the owner: answer the six decisions above, starting with "which use first". With those answers, the next document is a ticket plan in `docs/backlog/` (like the Step 5 and Step 6 plans), with a time estimate. Still no code until that plan is approved.

## Sources

- [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) (Android build setup on Windows)
- [Tauri Android code signing](https://v2.tauri.app/distribute/sign/android/)
- [Tauri updater plugin](https://v2.tauri.app/plugin/updater/) (setup documented for desktop)
- [Tauri develop guide](https://v2.tauri.app/develop/) (`tauri android dev`, `chrome://inspect`)
- [Android emulator hardware acceleration](https://developer.android.com/studio/run/emulator-acceleration) (WHPX; AEHD retired 31 Dec 2026)

The emulator's `10.0.2.2` host address and the `adb` commands are standard Android tooling, from memory; they were not re-checked on a source page for this draft.
