# Step 2 — the offline POS (what was built)

Built and approved 2026-11-13. Step 2 produced the working app rather than a document, which is why there is no
proposal for it — this file records what shipped so `docs/` tells the whole story.

Everything here runs with no internet and no cloud account. The database is a single file at
`C:\StorePOS\data\store-pos.db`.

## What works

| Area | What it does |
|---|---|
| Cashier screen | Search or tap items, cart with +/− and remove, whole-cart discount in pesos or percent, amount received with automatic change, cash or GCash (reference number required). |
| Barcode scanning | USB/Bluetooth scanner guns that type like a keyboard. A fast burst of characters ending in Enter is treated as a scan; scanning the same item again adds 1 to its quantity. Unknown barcodes offer an admin quick-add. |
| Hold and resume | Park a cart with a note ("Sir in gray jacket") and bring it back later. Held carts never touch stock. |
| Inventory | Add/edit/archive items (never delete), low-stock badges and list, stock adjustments with a reason, negative-stock flagging for review. |
| Sales overview | Today's total, transaction count, cash vs GCash split, top items, totals per cashier. |
| Receipts | Built as ESC/POS and sent straight to a 58mm or 80mm thermal printer — no Windows print dialog. Includes the required "THIS IS NOT A VALID RECEIPT" line, printed large. |
| Voids | Mark a sale voided and restore stock with reversing movements. The sale itself is never deleted. |

## Data rules honoured

Every record has a UUID; money is integer centavos throughout; sale lines snapshot the item's name, price and
cost at the time of sale; stock is calculated from append-only movements rather than stored as a total; receipt
numbers are `PREFIX-000001` per PC so two offline tills can never collide.

## Known gaps at the end of Step 2

These were expected and are addressed in later steps:

- **No security.** A dropdown let anyone pick "Admin". Closed in Step 3.
- **No cloud, no backups yet.** Data lives on this one PC only. Step 4.
- **Developer mode.** No installer yet; the app is launched from the project folder. Step 5.
- **Two things untested on real hardware** — thermal printing and a barcode scanner gun — because the owner does
  not have the devices yet. The code is complete for both; Settings has a Test print button for when a printer
  arrives.

## Fixed during Step 2 testing

The Settings screen froze the app for several seconds when opened: asking Windows for the printer list ran on
the main thread. Printing had the same flaw, which would have frozen the till whenever a printer was slow or
jammed. Both now run in the background.
