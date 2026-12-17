# Suppliers and purchase orders

Status: **NOT PLANNED.** On 2026-11-19 the owner chose to keep the system simple: the suppliers list that had been built was removed before release (it never reached any database), and orders, deliveries and payments will not be built. Deliveries are recorded with Inventory → Restock; cost changes by editing the item. Kept only as a record of the idea.
Barcode labels were also asked for, then set aside by the owner on 2026-11-18.

## The goal

Record who you buy from, what you ordered, what actually arrived and what you still owe, so that:

- stock goes up correctly when a delivery comes in, with no typing the same numbers twice;
- each item's cost stays up to date, so profit figures stay right;
- you can see at a glance which orders are still waiting and how much you owe each supplier.

## Owner decisions (made 2026-11-18)

| | Decision |
|---|---|
| PO-D1 Cost when a delivery arrives | **The item's cost becomes the latest cost paid.** Past sales keep their own cost, so old profit figures don't change. |
| PO-D2 Money owed to suppliers | **Tracked.** Each order shows Unpaid / Partly paid / Paid, and payments are recorded. |
| PO-D3 Barcode labels | **Not now.** |

## How it will work (plain words)

1. **Suppliers.** Add a supplier: name, contact person, phone, notes. Suppliers are archived, never deleted, like items.
2. **Make an order.** Pick a supplier, add items, and set how many and the cost per unit. The order starts as a
   **Draft** that can be changed freely. Press **Mark as ordered** when it's sent to the supplier; after that its lines
   are fixed. Orders are numbered per PC, like receipts (e.g. `PO-PC1-0001`), so two PCs never clash.
3. **Receive a delivery.** Open the order and type what arrived. A **part delivery** is fine (10 of 12 now, 2 later).
   An extra unit the supplier added is allowed, with a warning. Each delivery:
   - adds a **restock** record per item. Stock goes up exactly as it does today; nothing is overwritten;
   - sets each item's **cost** to the cost paid (PO-D1);
   - is saved as its own record, so two PCs cannot receive the same delivery twice, even offline.
4. **Order status** works itself out: Draft → Ordered → **Partly received** → **Received**. **Cancelled** is
   possible at any time; anything already received stays in stock.
5. **Paying.** Record a payment against an order: amount, cash / GCash / bank / other, reference, date. The order shows
   **Unpaid / Partly paid / Paid**. What you owe = the value of what **arrived**, minus what you paid. A payment entered
   by mistake is undone by a **reversing entry**, never deleted (the same rule as voids).
6. **Lists.** Open orders still waiting for goods. **What you owe**, per supplier. **Spend per supplier** for a chosen
   period.

**Who:** admins only, checked in the engine. Cashiers see nothing new. Every create, order, receive, cancel and payment
goes in the activity log.

---

## Epic P1: Suppliers

#### P-01 · Suppliers table and screen      [M]
- [ ] ~~New **Purchasing** tab~~ (admin only). *Built 2026-11-18, then removed 2026-11-19 (not planned).*
- [ ] ~~Add, edit, archive a supplier.~~ *(removed)* A name is required. A duplicate name gets a warning, not a block.
- [ ] ~~Synced like items~~ *(removed)* (newest edit wins, by version number, never by PC clock).

## Epic P2: Purchase orders

#### P-02 · Make and edit an order      [M]
- [ ] Choose supplier, add items (search or scan), quantity, cost per unit (defaults to the item's current cost).
- [ ] Draft orders can be edited; a removed line is marked removed, never deleted (so the removal syncs).
- [ ] **Mark as ordered** freezes the lines. **Cancel** with a reason.
- [ ] Order number per PC: `PO-<prefix>-0001`.

#### P-03 · Print or save the order      [S]
- [ ] **Print / Save as PDF** opens a clean one-page order (supplier, items, quantities, costs, total) through the
  normal Windows print window, so it can go to any printer or be saved as a PDF to send.

#### P-04 · Receive a delivery      [L]
- [ ] Enter quantities received per line; part deliveries allowed; extra units allowed with a warning.
- [ ] In **one** database transaction: a receipt record per line, a restock stock record per line, the item's cost set
  to the cost paid, everything queued for sync. All of it happens, or none.
- [ ] Refuses an archived item, zero or negative quantities, and a cancelled order.

## Epic P3: Paying suppliers

#### P-05 · Record and reverse payments      [M]
- [ ] Payment: amount (in centavos), method (cash / GCash / bank / other), optional reference, date.
- [ ] A mistake is undone with a reversing entry and a reason, never deleted.
- [ ] Each order shows **Unpaid / Partly paid / Paid / Overpaid**.

#### P-06 · What you owe and spend per supplier      [M]
- [ ] **Owed** tab: per supplier, value received minus paid, oldest unpaid first.
- [ ] **Spend per supplier** for a chosen period (value received), with totals.

## Epic P4: Data, sync and safety

#### P-07 · Database and cloud      [M]  (db-specialist)
- [ ] New migrations (new tables only; no change to existing tables). *`009_suppliers.sql` was written 2026-11-18 and deleted 2026-11-19 before release; it never reached any database.*
  `suppliers`, `purchase_orders`, `purchase_order_lines` (edited, newest version wins),
  `purchase_receipts` and `supplier_payments` (append-only, never changed).
- [ ] The same tables in `supabase/schema.sql`, with store-locked row security like every other table.
- [ ] Added to sync, the daily backup and the cloud snapshot.

#### P-08 · Tests and reviews      [M]
- [ ] Engine tests: receiving raises stock by exactly the amount; part and extra deliveries; cancel keeps received
  stock; cost becomes the latest; payments and reversals give the right owed figure; every write is queued for sync;
  a cashier is refused everything.
- [ ] code-reviewer, payments-security, ui-ux (light and dark, 1366×768), and visual harness views.

---

## Owner actions when it ships

- Re-run `supabase/schema.sql` in **TEST**, then **LIVE**, before any PC on the new version syncs.
- Move **all PCs** to the new version in the same round. An older PC cannot store purchasing records, so it would skip
  them, but its stock would still go up correctly, because the stock records are the existing kind.

## Size

About 3 to 4 days of work, built and checked one epic at a time (P1, then P2, then P3, with P4 alongside).
