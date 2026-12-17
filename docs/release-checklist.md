# Releasing a new version of Store POS

How a new version reaches the store PCs. Rewritten 2026-12-12 when the owner chose **manual updates**:
Store POS no longer updates itself. Each new version is installed by hand on each PC, from a USB stick or
by connecting to the PC with AnyDesk.

## Why manual (owner's decision, 2026-12-12)

Automatic updates needed a private signing key to be kept and backed up. The owner preferred not to manage
a key and to install each version by hand instead. What this means:

- **No key is needed** for the Windows app. `npm run release` builds a plain installer.
- **Nothing changes on a PC until someone installs the new version on it.** A bad version can only reach the
  PCs you install it on, one at a time.
- There is no "Update now" button, no pilot-PC switch and no one-click "Go back" button any more. Going back
  is done by hand (below).
- The tablet still needs **its own Android key** (`storepos-android.jks`): Android refuses any app that is not
  signed. See "The tablet's signing key".

## Each release

1. Claude (or a developer) writes the list of changes in `release-notes/<version>.txt`, in plain words, one
   line per change. The release script stops if that file is missing.
2. Raise the version in `src-tauri/Cargo.toml` (the only place it lives). The release script stops if the
   number is not higher than every version already in the `release` folder.
3. If the release needs a change to the cloud database, run the new `supabase/schema.sql` in TEST, then
   LIVE, **before** installing the new version on any PC (see "Rules").
4. Run `npm run release`. It writes, in `release/<version>/`:
   - `StorePOS-<version>-setup.exe`, the installer
   - `WHAT-CHANGED.txt`, the list of changes and the installer's **fingerprint** (SHA-256), a long code
     used to check the file on each PC (see "Check the file")
5. **Try it on one PC first** (Counter 1, the least busy counter) for a full selling day. Sell, void, hold,
   print, sync. Check the other PCs still sync with it (Settings → Cloud sync → *PCs in this store*).
6. If all is well, install it on every other PC (next section). Tell staff when you do.
7. Afterwards, check every PC's version in Settings → Cloud sync → *PCs in this store* → **App version**.
8. **Copy the whole `release` folder to a USB stick** kept away from this PC. It is the only copy of older
   installers if this PC is lost, and going back to an older version needs its installer.

## Installing a new version on a PC

Takes about a minute per PC. Do it before opening, after closing, or when that counter is free.

**There is no need to uninstall the old version.** Installing over the top keeps everything: sales, staff,
items, settings, cloud sign-in and held sales live in `C:\StorePOS`, which the installer never touches. If the
new version changes how data is stored, the app makes a backup by itself first, when it opens.

**Only the owner installs, and only an installer from the owner's own `release` folder** (or the USB copy of
it). Never run a Store POS installer that arrived any other way, such as by message, email or a download
link. The installer is not code-signed, so Windows' "Run anyway" warning appears for a real one too: the
fingerprint check below is what tells a real one apart.

### Check the file (both ways, before running it)

On the store PC, open **PowerShell** (Start menu, type "PowerShell") and type, with the real file name and
the folder you put it in (`Downloads` or `Desktop`):

```
Get-FileHash "$HOME\Downloads\StorePOS-<version>-setup.exe"
```

The long code it prints must be **exactly** the one in that version's `WHAT-CHANGED.txt` **on the build PC**
(or a photo of it on your phone). Do not compare with a copy of `WHAT-CHANGED.txt` that travelled with the
installer: whoever could swap the installer on the way could swap that too. If the codes differ, the file
was damaged or swapped: do not run it, copy it again from the build PC. (The check proves the file is the one
you built; it does not replace keeping the build PC itself safe.)

### At the PC, with a USB stick

1. Optional but cheap: Settings → Backups → **Export backup now**.
2. Copy `StorePOS-<version>-setup.exe` onto the USB stick, then onto the PC (the Desktop or Downloads is
   fine). Check the file (above).
3. On that PC, finish or hold the current sale, then close Store POS.
4. Double-click the installer. Windows may say "Windows protected your PC" because the installer is not
   code-signed: choose **More info**, then **Run anyway**.
5. On the installer's last page, leave **Run Store POS** ticked and press **Finish** (or open it from the
   desktop shortcut). Check Settings → Updates shows the new number.

### From anywhere, with AnyDesk

1. Connect to the store PC with AnyDesk. Check nobody is in the middle of a sale on it.
2. Optional but cheap: Settings → Backups → **Export backup now**.
3. Send the installer to the PC with AnyDesk's file transfer (the **File transfer** / **File manager** button
   in the AnyDesk toolbar), into the PC's Downloads or Desktop. Check the file (above).
4. On the remote screen: close Store POS, then double-click the installer. **More info** → **Run anyway** if
   Windows warns. The installer needs no administrator password (it installs for the signed-in Windows user),
   so AnyDesk does not get stuck on a Windows permission screen.
5. On the last page leave **Run Store POS** ticked and press **Finish**. Check Settings → Updates shows the new
   number, then disconnect.

**Keep AnyDesk itself locked down**, because anyone who gets into a till through it can see the shop's data:

- Set a strong password for **unattended access** on each store PC, and keep it private.
- Turn on **two-factor authentication** for unattended access in AnyDesk's security settings, if your
  AnyDesk version offers it.
- If AnyDesk offers an **access control list** (allow-list), allow only your own AnyDesk ID.
- Staff must **never accept** an AnyDesk connection they did not expect, whoever the caller claims to be.

### If you uninstall by mistake

Nothing is lost. The uninstaller leaves `C:\StorePOS` alone and says so. Install the new version and Store POS
picks up where it left off. If the uninstaller offers to "delete the application data", leave that **unticked**:
it does not touch `C:\StorePOS`, but it clears small things kept by the window (such as an unfinished cart).

### The license code (0.9.2 and newer)

The first time 0.9.2 or newer opens on a PC, it shows **Enter your license code** and nothing else works until you
type one of your 10 secret codes. This includes the owner's own PCs and a PC that had 0.9.1. So do that first
install outside selling hours, with your codes at hand. Later versions do not ask again. Type the code yourself;
never send it or paste it. Details: [license-codes.md](license-codes.md).

## Rules that must hold

- **Cloud first, app second.** If a release needs a change to the cloud database, run the new
  `supabase/schema.sql` in TEST, then LIVE, **before** installing the release on any PC.
- **Add, never remove.** A release may add cloud tables or columns, never remove or rename them, until every
  PC runs a version that no longer needs them. PCs on different versions keep syncing that way, which matters
  more now: PCs are updated one by one, so for a while they run different versions.
- **A new column needs a default.** A PC on an older version does not know a new column, so the rows it sends
  leave it out. With a default (in both the local migration and `supabase/schema.sql`) the row still saves.
- **One PC first.** Try every new version on one PC for a full selling day before installing it everywhere.
- **Never install mid-sale.** Finish or hold the sale and close Store POS first.
- **Never two builds with one number, never a lower number.** The release script enforces this.

## Putting one PC back on an older version

Only for a PC that has a bad version. Do it when the shop is quiet; it takes about five minutes. The fix itself
goes out later as a new, higher version.

1. **Sync it first:** status bar → *Sync now*, and wait until it shows no pending changes. Every sale made
   on the bad version is then safe in the cloud. **If it cannot sync, stop here and ask Claude first.** Going
   back on a PC with unsynced sales can make it reuse receipt numbers those sales already have.
2. Settings → Backups → **Export backup now**. Keep this file: it holds everything up to this moment.
3. Close Store POS. Run the older version's installer, from the `release` folder or the USB copy. If the
   installer mentions a newer version already being installed, choose to continue. Installing never touches
   your data.
4. Open Store POS.
   - **It opens normally:** the bad version did not change the database. Press *Sync now*. Done.
   - **It says "This data was last used by Store POS version X, which is newer…":** the bad version changed
     the database, and the older app refuses to open it so it cannot damage it. Go to step 5.
5. Close the message. In `C:\StorePOS\backups`, find the backup the app made just before it changed the
   database: the newest file named `store-pos-before-0…` followed by the change's number, for example
   `store-pos-before-009_…-20261215-083000.db` (or `store-pos-before-update-…` for a version installed by the
   old updater).
   Copy it over `C:\StorePOS\data\store-pos.db`, and delete `store-pos.db-wal` and `store-pos.db-shm` beside it
   if they are there. Open Store POS again.
6. Press *Sync now* **before anyone sells on this PC.** Don't hand the PC back until the status bar shows 0
   pending and "synced just now". The sales made on the bad version then come back down from the cloud (they
   synced in step 1), and the next receipt number continues after the highest one.

Nothing is lost: every sale on the bad version is in the cloud (step 1) and in the step 2 backup.

**Never go back to 0.8.0 or older** after a version that changed the database: those versions do not have the
"newer data" check. Ask Claude instead.

## Moving from the old automatic updates (one time)

PCs on 0.8.6 or older still have the old **Settings → Updates → Update now** screen, and still look at the
cloud's "updates" folder every few hours. So do tablets on 0.8.3 to 0.8.6. Until every PC and tablet runs a
manual version, that old path still trusts the old Windows update key, so tidy it up **before the first
manual install**:

1. **Check who may write to the folder.** Supabase dashboard (LIVE project) → **Storage** → **Policies**.
   There must be **no** policy that lets "anon" or "authenticated" upload, change or delete files in
   `updates`. Only you, signed in to the dashboard, may write there.
2. **Empty the "updates" folder** (Storage → updates → select all → delete). Old PCs and tablets then simply
   find nothing new, and nothing can ever be offered to them from there.
3. **Delete the spare copies of the old Windows update key** that are not needed (**done 2026-12-12**: the
   Desktop folder is gone; D: and E: now hold only the Android files): in each spare copy of the
   key folder (the Desktop, D: and E:), delete only `storepos-updater.key`, `rehearsal-updater.key` and their
   `.pub` files. **Never delete a key folder itself, and never `storepos-android.jks` or
   `storepos-android.properties`**: those are the tablet's key, and a copy must stay off the PC.
4. Install the first manual version on each PC by hand, as above. From then on the old screen is gone.
5. Once every PC and tablet runs a manual version, delete `storepos-updater.key` and `rehearsal-updater.key`
   (and `.pub`) from `C:\Users\<you>\StorePOS-keys` too (**done 2026-12-12**, after Counter 1 moved to 0.9.0). New versions have no use for them: if automatic
   updates were ever wanted again, they would need a new key anyway.

**Keep the Android key files** (`storepos-android.jks`, `storepos-android.properties`) in every copy of the
folder (next section).

## The tablet's signing key (Step 7, T7-13)

Every Android app is signed. A tablet only installs a new version over the old one if both are signed with
**the same key**. The key was made on 2026-11-24:

| File in `C:\Users\<you>\StorePOS-keys` | What it is |
|---|---|
| `storepos-android.jks` | The key itself |
| `storepos-android.properties` | Its password (a long random one), so builds can use the key. The password sits beside the key on purpose (the owner's choice), so it does **not** protect the folder: whoever has the folder has the key |

**Its public ID (fingerprint).** This is not secret. Every tablet release must show exactly this, or it was
signed with the wrong key:

```
SHA-256: 0B:BF:2A:7D:67:D8:A3:95:CE:A9:4B:96:47:92:F0:92:22:92:24:CA:4E:37:63:57:E9:F5:49:2A:FA:EC:A0:B4
```

Name inside it: "Store POS". RSA 4096-bit, valid until April 2054. The real app (`com.storepos.app`) and the
TEST app (`com.storepos.app.test`) are both signed with it; Android treats them as separate apps.

**Builds.** Only release builds use the key. Emulator builds (`npm run android:build`, `android:build:test`)
use Android's throwaway debug key and need nothing. A release build without the key stops with a message
saying where the key should be.

**Back it up.** Copy the whole `StorePOS-keys` folder to a USB stick kept away from the PC. Never put it in
OneDrive, Google Drive, email or a shared folder.

**If it is lost:**
- **USB copy still there:** copy the folder back to the same place. Nothing else changes.
- **Every copy gone:** the tablets keep selling and syncing normally, but can never take a new version over the
  old one. Each tablet has to be moved to a new key. **Uninstalling wipes everything inside the app**, so on
  each tablet, in this order:
  1. the status bar's **Sync** button, until Settings → Cloud sync says **Nothing waiting to upload**.
  2. Settings → Backups → **Save a backup to…**, and save it somewhere off the tablet.
  3. Uninstall Store POS, install the new version (signed with the new key).
  4. Restore that backup (the setup screen offers **Restore from a backup file**), then an admin signs the
     tablet in again under Cloud sync.
- **Someone may have copied it:** treat it as lost (same fix, as soon as possible). With the key, someone can
  build an app that Android installs **over** Store POS as if it were an update, and that app gets everything
  inside the real one. Android still shows an "Install update?" screen, so it cannot happen without someone on
  the tablet saying yes. Until the tablets are moved to a new key, install nothing on them that did not come
  from your own `release` folder.

## Tablet releases (Step 7)

**Build.** One command, separate from the PC's:

```
npm run release:android
```

It reads the version from `src-tauri/Cargo.toml` (the same number as the PC) and needs
`release-notes/<version>.txt`. It builds the app for real tablets (64-bit and 32-bit ARM), checks with
Android's own tools that it is signed with the tablet key (fingerprint above) and says the right version, and
writes `release/android/<version>/StorePOS-<version>.apk` and `WHAT-CHANGED.txt`.

**Install on the tablet, by hand.** Finish or hold the current sale. Copy the `.apk` to the tablet (USB cable,
or a USB stick with an adapter) and open it from the tablet's Files app. Android asks whether to update the
app: tap **Update** (on some tablets **Install**), then **Open**. The first time, Android asks to allow the
Files app to install apps: switch on **Allow from this source**, then go back. **Do not uninstall first**: on a
tablet, uninstalling deletes its data.

**Version numbers.** Every tablet release must be numbered higher than the one on the tablet, or Android
refuses it. The release script refuses a number that was already released. Android's own number is made
from the version: 0.8.2 is 8002, 0.9.0 is 9000. Minor and patch stay below 1000.

**Going back.** A tablet cannot go back to an older version in place: Android never installs an older version
over a newer one. If a version is bad, fix it and release a **higher** version. Only if the tablet cannot
wait: **Sync** until Settings → Cloud sync says **Nothing waiting to upload**, then Settings → Backups → **Save
a backup to…** somewhere off the tablet. **Do not uninstall until that copy is safely off the tablet.** Then
uninstall, install the older `.apk` from `release/android/`, restore that backup from the setup screen, and
sign the tablet in again under Cloud sync. If the newer version changed the database, the older version may
refuse that backup; then restore the newest automatic backup in Documents/StorePOS from **before** the new
version was installed, and let it **Sync** so the newer sales come back down from the cloud. (The backup the
app makes just before a database change stays inside the app's own folder, so uninstalling deletes it.)

**Local network permission.** The app declares Android 17's "Local network access" permission but never
asks for it, so on a real tablet it stays off. It is there for a future network receipt printer (F7-30).
