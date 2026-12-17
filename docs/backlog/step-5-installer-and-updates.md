# Step 5: Installer and controlled updates

Status: **in progress** since 2026-11-14. Step 4 approved by the owner on 2026-11-14.

> **2026-12-12: automatic updates removed (owner's decision).** Epics B (updater), C (pilot lane, promote,
> pull) and F (one-click roll-back), and every rehearsal ticket (S5-24, RB-06…), are **cancelled**: the code is
> gone and commands such as `npm run promote`, `npm run pull` and `npm run rehearsal:serve` no longer exist.
> New versions are installed by hand on each PC: see [../release-checklist.md](../release-checklist.md).

How this file is organized is explained in [README.md](README.md).

## The goal

Today the app only runs from the development tools on one PC. After Step 5:

- Any store PC can be set up by double-clicking one installer file.
- New versions reach the PCs without anyone carrying a USB drive around.
- An update never interrupts a sale, never installs without being asked, and never reaches every PC at once. One PC tries it first.
- A bad version can be stopped and undone.

These come from the owner's three concerns in the project brief: the store must never stop selling, local data must never be lost, and a bad update must not reach every PC at once without control.

## Summary

| Epic | Stories | Tickets |
|---|---|---|
| A. Install the app on any store PC | 3 | S5-01 to S5-07 |
| B. The app updates itself safely | 3 | S5-08 to S5-13 |
| C. The owner controls which PCs get a version | 2 | S5-14 to S5-17 |
| D. Data stays safe across versions | 2 | S5-18 to S5-21 |
| E. Releasing a version is a repeatable routine | 2 | S5-22 to S5-24 |
| F. One-click roll-back | 1 | RB-01 to RB-06 |

## Owner decisions needed first

These three tickets are the owner's. Nothing else in the step is blocked by D1, but D2 blocks Epic B and D3 blocks the first real release.

### S5-D1 · Decide on code signing      [Owner · S]

Windows shows an "unknown publisher" warning when an unsigned installer is opened. The app works the same either way.

| Option | Cost | What staff see |
|---|---|---|
| Unsigned (recommended to start) | Free | A blue "Windows protected your PC" box on first install. Click *More info*, then *Run anyway*. Once per PC. |
| Signed | Roughly US$100 to $400 a year, plus identity paperwork | No warning. |

Signing can be added later without rebuilding anything. Updates are protected separately and for free (see S5-08), so skipping this does not make updates less safe.

- [x] Owner picks unsigned or signed. **Decided 2026-11-14: unsigned for now.**

### S5-D2 · Decide where update files are kept      [Owner · S]

Each PC needs an internet address to check for new versions. The installer is about 10 MB.

| Option | Cost | Notes |
|---|---|---|
| Supabase Storage in the live project (recommended) | Free | No new account. Uses a small part of the 1 GB storage and 5 GB monthly download allowance. Three PCs downloading a 10 MB update is 30 MB. |
| GitHub Releases | Free | Needs a GitHub account and a public page for the installers. |

- [x] Owner picks one. **Decided 2026-11-14: Supabase Storage in the live project.**

### S5-D3 · Choose the pilot PC      [Owner · S]

One PC gets every new version first. It should be a PC the owner uses, not the busiest counter.

- [x] Owner names the pilot PC. **Decided 2026-11-14: Counter 1 (PC1).**

---

## Epic A: Install the app on any store PC

### Story A1. As the owner, I can set up a store PC by running one installer file.

#### S5-01 · Turn on installer building      [Claude · M]

The project currently has installer building switched off.

- [x] Switch on bundling and choose the installer type that supports self-updating.
- [x] Install per user, so no Windows administrator password is needed.
- [x] Set the app name, version, publisher name and icon shown in Windows.
- [ ] Build an installer and run it on this PC. *Built 2026-11-14 (`Store POS_0.5.0_x64-setup.exe`, 5.5 MB). Owner to run it.*

**Done when:** a single `.exe` installs Store POS, puts it in the Start menu and on the desktop, and the installed app opens and logs in.

#### S5-02 · Make sure the installer works on a PC with nothing else installed      [Claude · M]

The app needs a Windows component (WebView2) that Windows 11 includes and some Windows 10 PCs lack.

- [x] Have the installer fetch that component when it is missing. *Microsoft's small WebView2 setup is carried inside the installer.*
- [ ] Check what happens on a PC with no internet at install time, and show a clear message. *Moved to Step 6: needs a bare Windows 10 PC.*
- [x] Record the minimum Windows version in the release notes. *Windows 10 or 11, 64-bit. In step-5-notes.md.*

**Done when:** the installer works on a PC that has never had the development tools on it.
**Needs:** S5-01. Fully proven in Step 6 on the real store PCs.

#### S5-03 · Ship the cloud settings inside the app      [Claude · M]

The cloud addresses and keys now sit in a file at `C:\StorePOS\supabase-config.json`. A newly installed PC would not have that file.

- [x] Build the cloud addresses and publishable keys into the app at build time, read from a file kept outside the project.
- [x] Keep the file on disk as an optional override, for testing.
- [x] Confirm no passwords or secret keys are included. Only the publishable keys go in. *Checked in the built app 2026-11-14: both addresses and publishable keys present; no secret key, no email. The build stops if a secret key is found.*

**Done when:** a freshly installed PC can open *Join a store*, sign in and download the store with no manual file copying. *Proven in Step 6 (S6-01), the first time there is a second PC.*

### Story A2. As the owner, I know installing, reinstalling or removing the app never touches the store's data.

#### S5-04 · Keep data outside the installed program      [Claude · S]

- [x] Confirm the database and backups stay in `C:\StorePOS`, separate from the program files. *Program installs to the user's own program folder; data paths are fixed to `C:\StorePOS`.*
- [ ] Reinstall over an existing copy and confirm sales, staff and settings are unchanged. *Owner to try.*
- [ ] Uninstall and confirm `C:\StorePOS` is left alone, with a message saying so. *Message built into the uninstaller. Owner to try.*

**Done when:** install, reinstall and uninstall have each been tried on a PC with real data, and the data is intact after each.
**Needs:** S5-01.

#### S5-05 · Stop two copies of the app running at once      [Claude · S]

Two copies open on one PC would both write to the same database.

- [x] Opening the app a second time brings the first window to the front. *Built. The database now opens only after this check, so a second launch never touches it. Owner to try.*

**Done when:** double-clicking the shortcut twice leaves one window.

### Story A3. As a cashier, the app is easy to find and I can tell which version I am on.

#### S5-06 · Show the version number in the app      [Claude · S]

- [x] Show the version in Settings and on the login screen.
- [x] Record each PC's app version with its sync status, so *PCs in this store* shows it. *Needs `supabase/schema.sql` re-run in each project to reach the cloud.*

**Done when:** the owner can read every PC's version from one PC's Settings screen.

#### S5-07 · Option to start the app when Windows starts      [Claude · S]

- [x] Add a Settings switch, off by default. *Owner to try with a restart.*

**Done when:** with the switch on, the app opens at the login screen after a restart.

---

## Epic B: The app updates itself safely

### Story B1. As the owner, a PC only ever installs a genuine update made by us.

#### S5-08 · Create and protect the update signing key      [Claude + Owner · M]

Every update is stamped with a private key, and the app refuses any update without that stamp. This is free and separate from the paid code signing in S5-D1.

- [x] Create the key pair. The public half goes into the app. *2026-11-18. Owner chose no password; key in `%USERPROFILE%\StorePOS-keys`, outside the project.*
- [x] Store the private half outside the project folder. *(No password, by the owner's choice.)*
- [ ] Owner saves one offline copy (USB stick) of the `StorePOS-keys` folder. *Owner to do.*
- [x] Write down what happens if it is lost. *In `docs/release-checklist.md`.*

**Done when:** an update signed with the key installs, and one that has been tampered with is refused.

#### S5-09 · Add the update check      [Claude · M]

- [x] The app asks the update address for the newest version at startup and every few hours. *1 min after start, then every 4 h.*
- [x] No internet, or the address being down, causes no error and no delay. The app carries on.
- [x] The check sends nothing about the store. *A plain download of a public file.*

**Done when:** a PC on an older version detects a newer one, and a PC with no internet starts normally.
**Needs:** S5-08, S5-D2.

### Story B2. As a cashier, I am never interrupted by an update in the middle of a sale.

#### S5-10 · Ask before installing, and only at a safe moment      [Claude · M]

- [x] "Update now" is refused while items are on the till. *Owner decision 2026-11-18: a sale on hold does NOT block (held sales survive the update); the popup just says so.*
- [x] It is never shown over the payment or receipt windows. *Owner decision 2026-11-18: nothing on the main screen at all; it lives in Settings → Updates (admins only), and the owner tells staff.*
- [x] *Update now* in Settings → Updates; not pressing it is "later". Nothing nags.
- [x] An admin approves with their PIN on that PC, whoever is signed in (owner decision 2026-11-18, same rule as a void). Checked in the engine.

**Done when:** with items in the cart, no prompt appears. After the sale is finished, it does.
**Needs:** S5-09.

#### S5-11 · Show what is in the update      [Claude · S]

- [x] The prompt shows the new version number and a short plain-language list of changes. *From `release-notes/<version>.txt`.*

**Done when:** the admin can read what will change before agreeing.

### Story B3. As the owner, an update that fails leaves the PC working as before.

#### S5-12 · Back up before every update      [Claude · S]

- [x] Make a full backup file before the update installs, named with the old and new versions.
- [x] If the backup cannot be made, do not update, and say why.

**Done when:** a backup file dated just before the update exists in the backup folder.

#### S5-13 · Survive a failed or interrupted update      [Claude · M]

- [x] If the download fails or the file does not pass the signature check, keep the old version and report it. *Rehearsed 2026-11-18 with an altered file: refused, nothing changed.*
- [ ] If the PC loses power during the update, it starts on the old or the new version, never a broken one. *Cannot be fully guaranteed during the ~10 s the installer copies files; mitigation: data lives outside the program folder and a copy of the installer is kept in `C:\StorePOS\installers` for an offline re-install. Power-cut test belongs in Step 6.*
- [x] After a successful update, the new version shows in Settings → Updates. *(A one-time "Updated to X" message was built and rehearsed, then dropped at the owner's request with the rest of the main-screen notices.)*

**Done when:** pulling the network cable during a download leaves the app working on the old version.

---

## Epic C: The owner controls which PCs get a version

### Story C1. As the owner, a new version reaches one PC first, and the rest only when I say so.

#### S5-14 · Two update lanes: pilot and everyone      [Claude · M]

- [x] Publish two small "latest version" files: one for the pilot PC, one for all other PCs. *`latest-pilot.json` (pilot) and `latest.json` (everyone, same name as before so 0.8.0 PCs keep working). The pilot reads both and takes the newer. Built 2026-11-18.*
- [x] Add a Settings switch, admin only: *This PC tries new versions first*. *Settings → Updates; checked again in the engine (`set_update_pilot`, require_admin), logged in the activity log, stored per PC (never synced).*
- [x] A new release goes to the pilot lane only. *`npm run release` now writes `latest-pilot.json` only.*

**Done when:** after a release, the pilot PC is offered the update and the other PCs are not.
**Needs:** S5-09, S5-D3.

#### S5-15 · Promote a version to every PC      [Claude · S]

- [x] One command copies the pilot version to the everyone lane. *`npm run promote -- <version>` writes `latest.json`; the owner uploads it by hand (owner's choice 2026-11-18: no cloud key on the PC).*
- [x] Write the rule down: promote only after the pilot PC has run it through at least one full selling day. *In `docs/release-checklist.md`, and printed by the command.*

**Done when:** after promoting, the other PCs are offered the update.

### Story C2. As the owner, I can stop a bad version and go back.

#### S5-16 · Pull a release      [Claude · S]

- [x] One command points a lane back at the previous version, so no more PCs are offered the bad one. *`npm run pull -- <version>`: only touches a lane that is offering the bad version, sends the everyone lane back only to a version that was promoted, and marks the bad one `PULLED.txt` so it cannot be promoted later. Tried on fake release folders 2026-11-18.*
- [x] Keep the last three installers available at all times. *Rule in the checklist; the pull reminds the owner to check the previous installer is still in the folder. Each PC also keeps three in `C:\StorePOS\installers`.*

**Done when:** after pulling, a PC that has not updated yet is no longer offered the bad version.

#### S5-17 · Put a PC back on the previous version      [Claude · M]

- [x] Write the steps: install the previous installer, and when the bad version changed the database, restore the backup made before that update. *"Putting one PC back on the previous version" in the checklist.*
- [x] Sales made on the bad version that already reached the cloud come back down through sync. Say clearly which ones would not. *The steps require a full sync first, and say to stop and ask if the PC cannot sync (unsynced sales could have their receipt numbers reused).*
- [ ] Rehearse it once on a test PC. *Part of the full rehearsal (S5-24), with the rehearsal build and `npm run rehearsal:serve`.*

**Done when:** a PC has been taken from a new version back to the old one with its data intact, following only the written steps.
**Needs:** S5-12.

---

## Epic D: Data stays safe across versions

### Story D1. As the owner, PCs on different versions still sync correctly.

#### S5-18 · Prove an old and a new version sync together      [Claude · M]

Sync was built in Step 4 to ignore fields a PC does not know about. This ticket proves it.

- [x] Prove the local half with automated tests: a PC ignores cloud fields it does not know, keeps its own value for a field an older PC left out, never sends fields it does not have, and the version rule still holds. *2026-11-18, in `sync.rs` tests. The cloud half (an upsert only changes the columns it is sent) is how Supabase works, not our code.*
- [ ] Run one PC on a newer version and one on the current version, both on the test project; sell, edit prices and adjust stock on both. *Moved to Step 6, on the virtual PCs, where two PCs are at hand.*

**Done when:** both PCs end up with the same sales and stock, and the older PC shows no sync errors.

#### S5-19 · Write the rule for cloud changes      [Claude · S]

- [x] Rule: a release may add things to the cloud database, never remove or rename them, until every PC is on a version that no longer needs them.
- [x] Rule: cloud changes go to the test project first, then live, before the app release that uses them.
- [x] Rule added: a new column needs a default, locally and in the cloud.

**Done when:** both rules are in the release checklist (S5-22).

### Story D2. As the owner, an older app never damages a newer database.

#### S5-20 · Refuse to open a database newer than the app      [Claude · S]

This can happen when an old installer is run after a newer version has already upgraded the database.

- [x] On startup, compare the database's version with what the app knows. *`db::check_not_newer`: the file records a database change this build does not have. Runs before any change is made. A newer version with no database change is not refused (harmless).*
- [x] If the database is newer, do not open it. Show "This PC's data was last used by a newer version. Install version X or later." *A Windows message box at start (the window would otherwise never appear); X comes from the version stamped in the file. A restore of a newer backup is refused the same way and the PC's data is put back.*

**Done when:** an old build pointed at a newer database shows that message and changes nothing.

#### S5-21 · Confirm the backup before a database upgrade still happens after an update      [Claude · S]

Built in Step 3. This checks it in the installed app, not just in development.

- [ ] Update a PC to a version that upgrades the database, and find the backup it made. *Waits for the first real release that includes a database change; nothing to update across before then.*

**Done when:** the backup file exists and can be restored.

---

## Epic E: Releasing a version is a repeatable routine

### Story E1. As the owner, every release is made the same careful way.

#### S5-22 · Write the release checklist      [Claude · M]

A one-page list in `docs/`, in plain language.

- [x] Before: version number raised, change list written, tried against the **test** project, cloud changes applied in the right order.
- [x] Release: build, sign, upload to the pilot lane.
- [x] After: pilot PC runs a full day, then promote, then check every PC's version in Settings.
- [x] If it goes wrong: pull the release, roll back.

**Done when:** a release has been made by following the list, with no step missing from it.

#### S5-23 · One command to build and publish      [Claude · M]

- [x] A script that builds the installer, signs the update and uploads both to the pilot lane. *Builds, signs and writes the pilot-lane file; the upload is by hand and the script prints the exact steps (owner's choice 2026-11-18). A rehearsal copies to a local stand-in folder instead.*
- [x] It refuses to run when the version number was not raised. *Also refuses a number below one already released.*
- [x] It never contains keys or passwords. It reads them from outside the project.

**Done when:** running the script produces a release the pilot PC is offered.
**Needs:** S5-08, S5-14.

### Story E2. As the owner, I have seen the whole thing work before relying on it.

#### S5-24 · Full rehearsal      [Claude + Owner · M]

- [ ] Install version A on this PC from the installer.
- [ ] Release version B to the pilot lane. Confirm the prompt waits for the sale to end, the backup is made and the update installs.
- [ ] Promote B. Pull it. Roll back to A.
- [ ] Owner does the install and the update by hand once.

**Done when:** the owner has installed, updated and rolled back a PC, and says Step 5 is approved.

---

## Epic F: One-click roll-back (approved 2026-11-18 with RB-D1 to D3 as recommended; built the same day)

The owner asked for a button instead of the manual roll-back steps. The manual steps stay in the checklist as
the fallback for when the new version will not open at all.

### Story F1. As an admin, I can put this PC back on the previous version with one button and my PIN.

**Where:** Settings → Updates, a section "Go back to version X", admin only, under the update offer.

**What the button does, in order** (all checked again in the engine):

1. Refuses if: items are on the till, an update or roll-back is already running, it is the test shop (except
   a rehearsal build), there is no record of a previous version on this PC, or the previous installer and its
   `.sig` are not in `C:\StorePOS\installers`.
2. Admin types their PIN on this PC (same rule as a void or an update).
3. Checks the previous installer against the signature key built into the app **before** changing anything.
   A file that fails is never run.
4. Works out whether the update changed the database (compares the `before-update-<old>-to-<new>` backup's
   database changes with this version's).
   - **No database change (the usual case):** nothing to put back. Make a `before-rollback` backup, then run
     the old installer. Sales, settings and held sales are untouched.
   - **Database changed:** the old version cannot open today's data, so the data from just before the update
     must be put back. Then it also refuses unless every change has synced (0 pending, cloud reachable) and no
     sales are on hold (held sales live only on this PC and would be lost). Then: `before-rollback` backup;
     put the `before-update` file in place **without** upgrading it; move its receipt counter past every
     receipt this PC has issued (the same protection the in-app restore uses); run the old installer. The sales
     made since the update come back down from the cloud on the first sync.
5. Writes "Rolled back from X to Y" to the activity log (into the data that stays, so it is not lost in the swap).
6. Remembers on this PC not to offer the rolled-back version again. Only a newer version is offered.
7. The app closes; the old installer runs and reopens it on the previous version.

**If something fails part-way:** before step 7, nothing has changed except backups. If the old installer fails
or is cancelled after the data swap, the new version is still installed and simply upgrades the data again on
next start; the sales come back from the cloud. Nothing is lost either way.

#### RB-01 · Roll-back status in the engine      [Claude · M]
- [x] `rollback_status`: previous version, whether its installer and signature are on this PC, whether the
      database changed, and every reason the button is unavailable, in plain words. *Reads the database briefly,
      then the files without holding the till. Every check fails shut.*

#### RB-02 · The roll-back itself      [Claude · L]
- [x] `roll_back(admin_id, admin_pin, version)` doing steps 1 to 7 above. *Hardened after both reviews: every
      check is repeated while holding the till just before anything changes (a sale made meanwhile stops it);
      only a private copy of the checked installer bytes is run; the old data is prepared beside the live file
      and switched in with one rename; this PC's settings and cloud sign-in are kept; changes the old file had
      queued are dropped; the backup must be undamaged and from this PC; a stale backup (older than a roll-back
      from this version) is never used; a double failure closes the app rather than sell into nothing.*
- [x] Start the older installer quietly: the same switches the updater uses (`/P /UPDATE /R`), and
      `allowDowngrades` is set explicitly in tauri.conf.json. *Still to be seen on a real PC in RB-06.*

#### RB-03 · Do not offer the rolled-back version again      [Claude · S]
- [x] The update check skips that version on this PC and says so in Settings → Updates; a newer one is offered.

#### RB-04 · The button and its screen      [Claude · M]
- [x] Section in Settings → Updates: which version it goes back to, what will happen (a plain list), the
      reason when it is unavailable, admin PIN, progress, light + dark at 1366×768. *Harness views
      `update-back`, `update-back-data`, `update-back-blocked`.*

#### RB-05 · Tests      [Claude · M]
- [x] Status rules, the "database changed?" check, the swap without upgrading, the receipt counter after the
      swap, the activity-log line surviving, and the skipped version. Run with mutation checks. *43 tests (41 in
      rollback.rs, 2 in activity.rs), 8 mutations all caught. `run()` itself exits the process, so it is proven
      in RB-06.*

#### RB-06 · Rehearsal      [Claude + Owner · M]
- [ ] Two rehearsal versions with the button: update, then one-click back (no database change).
- [ ] Also the harder case, using a rehearsal-only practice database change that real builds never contain.
      *Built: `npm run release -- --rehearsal <v> --practice-db-change`. A build with that change and no rehearsal
      address does not compile.*

**Owner decisions needed:**

- **RB-D1. Unsynced changes when the database changed.** Refuse until synced (recommended: it is the only way
  to be sure no sale or receipt number is lost) or allow with a warning.
- **RB-D2. Sales on hold when the database changed.** Refuse until they are finished or deleted (recommended)
  or discard them.
- **RB-D3. Previous installer not on this PC.** This happens once per PC: a version installed by hand (like
  the very first install) has no saved installer. Either show "use the manual steps" (recommended, nothing new
  to upload) or upload one extra small file per release (the `.sig`) so the app can download older installers.

**Limits, stated plainly:**

- Goes back **one version per press**. Pressing again on that version (if it has the button) goes back another,
  within the 3-version rule.
- Can't help when the new version won't open at all; the manual steps cover that.
- When the database changed, settings changed on this PC since the update (for example the printer or theme)
  go back to how they were before the update.
- First useful from the version after the one that introduces the button.

---

## Order of work

1. Owner decisions: S5-D1, S5-D2, S5-D3.
2. Epic A (installer), since everything else needs an installed app.
3. Epic B (updates), then Epic C (control).
4. Epic D (safety across versions), alongside B and C.
5. Epic E (routine), ending with the rehearsal in S5-24.

## Not in Step 5

- Testing on the three real store PCs. That is Step 6.
- Switching the store to the live cloud project. That is the last part of Step 6.
- Installing on anything other than Windows.
