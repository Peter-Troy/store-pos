# Step 6: Multi-PC testing and going live (lean version)

Status: **in progress** since 2026-11-19. Rewritten that day, at the owner's request, as a lean plan:
keep the tests that prove the brief, drop the rest.

## The goal

Prove the system on three PCs at once, including the awkward cases (PCs offline, two PCs changing the same thing,
a PC that has to be brought back), then switch the store to the live cloud project. The brief asks for a written
**test matrix**: that is [docs/test-matrix.md](../test-matrix.md), filled in as each part is done.

## The three PCs

The owner has one PC free, so the other two are **virtual PCs** (Hyper-V, built into Windows 11 Pro) on the same
machine. Each is a full, separate Windows with its own Store POS, database and receipt prefix, exactly like a real
counter PC. Cutting one off the internet is a single switch, which makes the offline tests quick and repeatable.

| Name | What it is | Receipt prefix |
|---|---|---|
| PC 1 | This PC (the installed Store POS) | PC1 |
| PC 2 | Virtual PC on this machine | PC2 |
| PC 3 | Virtual PC on this machine | PC3 |

All three use the **TEST** cloud project until part H.

**Not covered by virtual PCs:** real hardware and the speed of a weaker counter PC. The thermal printer is skipped for
now (owner, 2026-11-19). Before going live, each **real** counter PC gets a 10-minute check (part H).

---

## A. Set up      [Claude + Owner]
- [x] Switch on Hyper-V; add the owner's account to Hyper-V Administrators. *2026-11-19. Takes effect at next sign-in.*
- [x] Owner downloads the **Windows 11 Enterprise evaluation** ISO (free, 90 days) from Microsoft's Evaluation Center.
- [x] Create PC 2 and PC 3 (4 GB memory, 2 processors, ~40 GB disk each), on a virtual network with internet, plus a way
  to cut each one off on its own.
- [x] Owner clicks through Windows setup in each (Claude guides). *Local accounts pos2 / pos3 via "Domain join instead".*
- [x] Re-run `supabase/schema.sql` in the **TEST** project (it now allows the "Lock screen" sign-out reason).
- [x] Install Store POS 0.8.0 on PC 2 and PC 3; join the store on TEST with prefixes PC2 and PC3; PC 1 on 0.8.0 too.
- [x] Same staff on all three; check all three show the same items. *2026-11-19: 3 PCs on 0.8.0, 4 items, 2 admins, no sync errors. The cloud account's password was reset in the TEST project (owner had forgotten it).*

## B. Normal selling      [Owner at the PCs, Claude checks]  — *passed 2026-11-19, see the test matrix*
- [x] Sell on all three at once (cash and GCash, with a discount). Every sale appears on every PC within a few minutes.
- [x] Void, on PC 1, a sale made on PC 2. Stock goes back everywhere.
- [x] Change a price and add a cashier on PC 1. Both reach PC 2 and PC 3; the new cashier can sign in there.
- [x] Deactivate that cashier on PC 1. They can no longer sign in on PC 2 and PC 3 once those have synced.

## C. Offline      [Owner + Claude]  — *passed 2026-11-19 (PC 1 stayed online in C2); found and fixed the stale-price bug*
- [x] PC 2 offline for a selling session, then back online. Its sales reach the others; nothing is lost.
- [x] All three offline, all selling, then back online. Every sale ends up on every PC; receipt numbers never repeat.
- [x] Close a virtual PC "hard" (power off) in the middle of a sale. On restart, nothing half-saved, the cart can be redone.

## D. Clashes      [Owner + Claude]
- [x] The last unit of one item sold on two offline PCs. Both sales are kept; stock shows −1 and is flagged, not blocked.
- [x] One item's price changed differently on two offline PCs. After syncing, all PCs agree on one price (the later
  upload wins).

## E. "Needs attention"      [Owner + Claude]
- [x] Give PC 3 the same receipt prefix as PC 2 by mistake (Claude does it directly, since Settings refuses it), make a
  sale that clashes. The refused sale appears under **Settings → Cloud sync → Needs attention**, stays safe on PC 3,
  and "waiting" goes back to 0. Fix the prefix; check what happens to the stuck sale (repairing it is out of scope;
  this records the behaviour).

## F. Recovery      [Owner + Claude]
- [x] Restore PC 2 from a backup file. Its own sales and receipt numbers carry on correctly.
- [x] Bring back an item's old price from a cloud snapshot.
- [x] Set up a "replacement" PC 3 from the cloud (empty Store POS → restore from cloud).

## G. Updates      [Claude + Owner]
- [x] Publish 0.8.1 to the updates folder and install it from **Settings → Updates** on PC 1, then PC 2 and PC 3. All keep
  syncing. (Corrected: the app only reads the **LIVE** project's updates folder, even on PCs that sync with TEST, so it
  was published to LIVE. Done 2026-11-21, with a roll-back test on PC 3.)

## H. Go live      [Owner + Claude]
- [x] Re-run `supabase/schema.sql` in **LIVE**; turn off public sign-ups; create the "updates" folder (see
  `docs/release-checklist.md`); confirm no storage policy lets PCs upload there. (2026-11-22: schema ran to the end,
  sign-ups off, one store cloud account created by the owner; checked from outside with the public key only.)
- [x] Decide what to keep. (Owner chose a **fresh start**: nothing carried over. The old test store was moved aside to
  `C:\StorePOS-archive\test-2026-11-22`, not deleted.)
- [x] 10-minute check on each **real** counter PC. The owner has **one** real PC (this one, Counter 1 / PC1); the two
  virtual PCs stay on TEST as a test lab. Passed 2026-11-22 (test matrix H1–H3). Not yet done: barcode scan (no
  scanner yet), printer (model not known), and confirming the offline sale was really made offline.
- [ ] First week: glance at the status bar daily; Claude checks a copy of the database on request. *Deferred: the
  owner will not use the POS for a week (2026-11-22) and chose to start Step 7 now. This box stays open until the
  owner's first real week of selling.*

---

## Cut from the earlier plan (2026-11-14), and why

| Earlier ticket | Why it's not needed now |
|---|---|
| A PC offline for a week | Same code path as part C; the retry timing is covered by automated tests. |
| PCs on different app versions | Covered in part G (PCs update one at a time) and by the sync's "unknown column" handling. |
| Pilot lane, pull and roll back a release | No pilot lane by the owner's choice; updates are installed by hand from Settings. |
| Receipt printing on every PC | Printer skipped by the owner for now; back in when the model is known. |
| Barcode scanning at speed | Already measured on 2 years of data (till_speed); quick scan check stays in part H. |
| Load realistic data, one-click "all PCs agree" check | The existing QA scripts (`docs/qa/scripts`) already do this; Claude runs them after each part. |

## Order of work

A → B → C → D → E → F → G → H, stopping after each part to fix anything that failed and re-test it.
