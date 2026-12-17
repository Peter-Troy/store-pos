# Step 3 — decisions and notes

Recorded 2026-11-13. Step 3 covers logins, roles, staff management and the activity log.

## What the owner asked for

Own account per cashier with no shared logins; admin-only control of items, prices, stock adjustments, voids and
staff accounts; a log of every action with person, device and timestamp; per-cashier reports; and offline login
using credentials cached on each PC.

## Decisions taken

| Decision | Choice | Why |
|---|---|---|
| Shifts and cash-drawer counts | **Out of scope for now** | The owner marked them optional and the brief already lists them out of scope. Revisit after cloud sync (Step 4) works. |
| Login style | **PIN for everyone** | Fastest at a busy counter and matches the approved brief. Admin actions such as voids ask for an admin PIN on the spot. |
| PIN length | **Exactly 6 digits for new PINs** (2026-11-14) | Applies whenever a PIN is created or changed. PINs set earlier (4 or 5 digits) keep working at login and approvals — rejecting them could lock the only admin out — and are replaced with a 6-digit one the next time that person changes their PIN. |
| PIN strength rules | **None** (2026-11-14) | Any 6 digits is accepted, including 123456 or 111111. An earlier rule refusing obvious PINs was removed at the owner's request. |
| Wrong PINs | **Unlimited retries, every failure logged** (2026-11-14) | An earlier 5-tries-then-5-minute lockout was removed at the owner's request, on login and on the void approval prompt. The trade-off was explained: with obvious PINs allowed and no lockout, a cashier could guess an admin PIN at the void prompt. What remains is detection — every wrong PIN appears in the Activity log with name, PC and time. The `failed_attempts` and `locked_until_utc` columns stay in the database unused, so a lockout can be restored later without a schema change. |
| Deleting staff | **Deactivate, never delete** | Old receipts and the activity log must keep naming who made each sale. A deactivated account cannot log in anywhere. Same rule as items. |
| Where permissions are enforced | **In the engine, not the screens** | Before Step 3 the screens merely hid buttons while the engine trusted whatever it was told. Every sensitive command now checks the acting user's role in the database. |
| Activity log shape | **One source of truth, one view** | Sales, voids and stock movements already record who/which PC/when as first-class rows. Duplicating them into `audit_log` would create two sources that can disagree, so `audit_log` only stores actions with no other home (logins, staff changes, price changes) and the Activity screen merges all three. |

## Known limits of this step

- **"Who is logged in, on which device" shows this PC only.** Each PC can only see itself until the PCs talk to
  each other through the cloud in Step 4. Session records are written now, so the store-wide view is a small
  addition later rather than a rebuild.
- **The app now starts at a login screen.** There is no way back to the convenient user dropdown from Step 2. A
  forgotten admin PIN on a PC with no second admin means restoring from a backup.
