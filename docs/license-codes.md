# License codes

Owner's decisions, 2026-12-15: **no code, no app**, on every Windows PC, including the owner's own. The owner
has **10 secret codes**. Any one of them unlocks any PC, and no internet is needed.

(Version 0.9.1 used a different, longer code made separately for each PC. The owner found that too much work,
so 0.9.2 replaced it. 0.9.1 never went to a customer.)

## Where the codes are

`C:\Users\<you>\StorePOS-keys\secret-codes.txt`, with copies in `D:\StorePOS-keys-backup` and
`E:\StorePOS-keys-backup`. **Print it or write the codes down, and keep the paper at home.** Then a broken PC
cannot cost you the codes.

## Unlocking a PC

1. Install Store POS on the PC (see [release-checklist.md](release-checklist.md)) and open it.
2. It asks **Enter your license code**. Type one of your 10 codes. It shows as dots.
3. Click **Unlock Store POS**.

That PC never asks again, also after installing a newer version. One unlock opens both the real shop and the
test shop on that PC.

**Type the code yourself, every time**, at the PC or over AnyDesk. Don't send a code by chat, don't paste it
(Windows can remember what was copied), and don't let anyone watch. Anyone who learns a code can unlock as many
PCs as they like.

Tip: use one code for your own shop and a different one for each customer, and write down who got which. If
a code ever leaks, you will know where it came from.

## Why copying the app does not work

The code is not kept on the customer's PC. The app uses it once to make a license for **that PC only**, saves
the license in `C:\StorePOS\license.txt`, and forgets the code. Copied to another PC, the app and its files stay
locked.

## When a PC asks again

| What happened | What to do |
|---|---|
| New version installed, or Store POS uninstalled and installed again | It does not ask. The license stays in `C:\StorePOS` |
| Windows reinstalled, disk or motherboard replaced, or a new PC | It may ask again. Type a code |
| It asks for no clear reason | Restart the PC. If it still asks, type a code again |

While a PC is locked its data is safe: nothing is deleted, the daily local backup is still made, and sales not
yet uploaded wait until it is unlocked. A replacement PC must be unlocked **before** it can restore a backup or
join the store, so answer those customers first.

## If a code leaks

Stop using it and ask for a new version that refuses it. PCs already unlocked with it keep working, and your
other codes are not affected. This stops ordinary people, but it is not a complete cancel: old installers still
accept the leaked code, and a skilled person who has it could still make a license file by hand.

## What this does not stop

- Someone who knows one of the codes.
- A skilled person who changes the app itself.
- **Versions up to 0.9.0**, which have no lock at all. Never give those to a customer.
- **The tablet app**, which has no lock yet. Do not give the `.apk` to customers.
- Some cheap PCs whose Windows was copied from another PC's disk: they look like the same PC.

The monthly cloud fee is a separate thing.

## For developers

- Engine: `src-tauri/src/license.rs`. `license::gate` stands in front of every command in `lib.rs`; only
  `OPEN_WHILE_LOCKED` answers while locked. The check runs at start-up, so a running till is never locked
  mid-sale. Background sync also waits for it.
- A secret code is turned into a signing key (SHA-256, Ed25519). The app holds the 10 public keys (`CODE_KEYS`),
  signs "this PC's ID + today" with the typed code's key, and saves only that. `scripts/make-secret-codes.mjs`
  made the codes; a test checks that the two agree.
- **Retiring a leaked code:** keep its line in `CODE_KEYS` (removing it locks every PC unlocked with it) and
  refuse its number in `make_license`. That stops people typing it. Someone who can write a script could still sign
  a license file with it; the only full cancel is to refuse it in `check_license` too, which locks every PC
  unlocked with it until another code is typed there.
- A license is looked for in `C:\StorePOS\license.txt` and `C:\StorePOS-TEST\license.txt`; one good one is
  enough. To see the license screen in the real app, move both files away and run `npm run tauri:test`.
- Looks: `docs/qa/visual/harness.html?view=license` (also `license-wrong`, `license-copied`).
