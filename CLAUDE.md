# Store POS — Project Brief

This file is the agreed plan for the project. Read it fully before doing anything.
It replaces the original prompt wherever the two differ.

## How to work on this project

- Build in the numbered steps under "Build order". Do one step at a time.
- **Stop after each step and wait for the owner's confirmation** before starting the next.
- Step 1 is a written proposal only. Write no application code until it is approved.
- The owner is not a professional developer. Explain choices in plain language,
  avoid jargon where possible, and say clearly what they need to do on their side.
- Keep code modular and well commented.
- If something in this brief is unclear or seems wrong, ask instead of guessing.

## What we are building

An offline-first Point of Sale (POS) for one store in the Philippines, running on
several Windows PCs. Each PC keeps working with no internet. The cloud is used only
as a backup and to keep the PCs in step with each other.

## Decisions already made

| Area | Decision |
|---|---|
| App type | Installed Windows desktop app built with Tauri. Not a browser app or PWA. |
| UI | Web technology inside Tauri (React + TypeScript + Vite proposed; confirm in Step 1). |
| Local data | SQLite database file in a normal, visible folder on each PC. |
| Cloud | Supabase (Postgres + Auth). Start on the Free plan. Moving to Pro must be a plan change only, not a rewrite. |
| Devices | Windows PCs only, 3 or more. No tablets or phones for now. |
| Scope | One store, multiple PCs. Still include a `store_id` on every table so a second store is possible later. |
| Payments | Cash, and manual GCash (cashier selects GCash and types the reference number). No payment gateway integration. |
| Login | Roles: admin and cashier. Username + PIN. Must work offline after the first online login. PINs stored hashed. PIN-level security is accepted for now. |
| Voids | Require an admin PIN entered on the same PC, work offline, and are logged. |
| Shifts / cash drawer counts | Out of scope for now. |
| Tax compliance | Not a BIR-registered receipt system. No VAT lines. |
| License code | No code, no app, on every Windows PC (owner, 2026-12-15, "strict": the owner's PCs and the test shop too, no trial days). The owner has 10 secret codes and types one at each install; the app saves a license for that PC only, never the code. Checked offline. Tablet later. See docs/license-codes.md. |

### Why a desktop app instead of a web app

The owner's main concerns, which drove this choice:

1. The store must never stop selling because the cloud or internet is down.
2. Local data must not be lost if a browser is uninstalled or its data is cleared.
3. A bad update must not reach every PC at once without control.

## Receipt

Printed on a 58mm or 80mm thermal printer, sent straight to the printer where possible.

Contents:

- Store name
- Date and time
- Receipt number
- Cashier name
- Item list: name, quantity, price
- Total
- Payment method (and GCash reference number if used)
- Amount received
- Change
- The line **"THIS IS NOT A VALID RECEIPT"**, printed prominently

After checkout, show a modal with the transaction summary and a "Print Receipt" button.

## Features

### Cashier screen

- Add items by search, click, or barcode scan.
- Cart with item names, quantity +/- controls, remove item, subtotal, optional discount, total.
- Enter amount received; the app computes change.
- Checkout saves the sale locally first and deducts stock.
- Hold and resume a transaction.
- Void a sale (admin PIN, logged, stock restored by a reversing event).

### Barcode scanning

- USB/Bluetooth scanners that act as a keyboard.
- A scan finds the item and adds it to the cart with no clicking.
- Keep scan input focused on the cashier screen.
- Scanning the same item again adds 1 to its quantity.
- Unknown barcode shows a clear "Item not found" message, with a quick-add option for admins.

### Inventory dashboard

- Add, edit, archive items: name, barcode/SKU, price, cost, category, stock, low-stock threshold.
- Low-stock badge and a "Low Stock" list.
- Stock adjustments (restock, damage, correction) with a reason, recorded as stock movements.
- Flag items with negative stock for admin review.
- Sales overview: today's sales, number of transactions, top-selling items, sales per cashier,
  and totals split by cash and GCash.
- Per-PC sync status and last-synced time.

### Status indicator

Always visible: Online / Offline, number of pending changes, last synced time,
and a manual "Sync now" button. Warn when a PC has gone a long time without syncing.

## Data rules

- Every record, device and transaction uses a UUID.
- Receipt numbers are unique per PC: device prefix + sequence.
- Store money as integer centavos, never floating point.
- Items are never hard-deleted. Use an archived flag.
- Each sale line stores a snapshot of the item name, price and cost at the time of sale.
- Every sale records the cashier and the PC it was made on.
- Sales, voids and stock changes are append-only events ("sold 2 units"), never
  overwritten stock totals. Current stock is calculated from the events.
- Voids and refunds are new reversing events, never deletions.

## Sync design

- The cloud is the central source of truth. PCs sync only with the cloud, never directly with each other.
- Each PC writes locally first, then pushes its changes and pulls changes from other PCs.
- Incremental sync: only send records new or changed since the last successful sync.
- Writes must be idempotent using the UUIDs, so retries never create duplicates.
- Never lose a transaction.
- Master data (item names, prices) uses last-write-wins. Do not trust PC clocks for this:
  use a server-assigned timestamp or a per-record version number.
- If merged offline sales make stock negative, allow it and flag it. Never block a sale.
- When online, push each sale and inventory change within a few seconds.
- When offline, queue changes and push automatically when the connection returns.
- Background retry every 1 to 5 minutes (configurable) for anything still pending.
- Supabase Realtime is optional. Push-on-write plus periodic pull is acceptable.
- Cloud security: row-level security tying every row to its store.

## Backup and recovery

- **Local backup file:** automatic export to a folder the admin chooses, plus a manual
  "Export backup" button and a "Restore from backup file" button.
- **Cloud daily snapshot:** keep the last 30 days. Supabase Free has no built-in backups,
  so this must be built by us (scheduled job) and stay within the Free plan's storage limit.
- **Restore scope:** selective restore (for example, recover deleted items or a given day's
  master data). Not a full rollback of all PCs.
- **Empty local database on startup:** offer to restore from the cloud, or from a backup file if offline.
- During development on Supabase Free, add a small scheduled ping so the project is not paused for inactivity.

## Updates and releases

- **Manual updates (owner's decision, 2026-12-12):** the app does not update itself. Each new
  version is installed by hand on each PC, by USB stick or over AnyDesk, never mid-sale. No
  update signing key is used. This replaced the earlier automatic updater (Step 5, 2026-11-18).
  Steps in docs/release-checklist.md.
- Local database schema changes are versioned migrations. Export a backup automatically before applying one.
- PCs on different app versions must still sync correctly with each other.
- Test changes against a separate test Supabase project before releasing.
- Code signing is optional; the owner will decide at the installer step.

## Build order

Pause for confirmation after every step.

1. **Proposal (document only):** full tech stack, local SQLite schema, cloud Postgres schema,
   sync protocol, security rules. Verify current Supabase Free limits on supabase.com/pricing.
2. **Offline POS:** cashier screen, inventory dashboard, barcode scanning, receipt printing.
   Local only, no cloud.
3. **Login and roles:** admin and cashier, offline PIN login, PC registration, admin PIN for voids.
   Expanded on 2026-11-13 at the owner's request to include staff management (create, edit,
   deactivate — never delete), an activity log (who did what, on which PC, when), per-cashier
   reports, and permissions enforced in the engine. By the owner's choice (2026-11-14), new
   PINs must be exactly 6 digits (older shorter PINs still log in), there are no other strength
   rules, and wrong PINs can be retried without limit; every failure is logged.
   Shifts and cash counts stay out of scope. Details in docs/step-3-notes.md.
4. **Cloud sync:** Supabase push/pull, queue, retries, status indicator, daily snapshot,
   backup file export and restore.
5. **Installer and controlled updates.** Automatic updates were built, then removed at the owner's
   request on 2026-12-12: updates are now installed by hand on each PC (see "Updates and releases").
6. **Multi-PC testing:** 3 or more PCs, offline conflict cases, with a written test matrix.
7. **Android (added by the owner on 2026-11-22):** started 2026-11-22 at the owner's request;
   Step 6's first-week check is deferred until the owner's first real week of selling.
   A **full till on an Android tablet**: the same features as the PC, made for touch
   (owner, 2026-11-22; this replaced an earlier "read-only owner's phone first" choice made
   the same day). Printers network first, then Bluetooth. Install by signed APK directly (no
   Play Store for now). The tablet gets its own cloud account and a "lost device" switch.
   Proposal in docs/android-proposal.md; ticket plan (approved 2026-11-22) in
   docs/backlog/step-7-android-tablet.md.

## Not in scope for now

- Local store hub (a main PC relaying sync over the store's own network during internet
  outages). Dropped by the owner on 2026-11-13; may be revisited after steps 1 to 6 work.
  Each PC still sells fine offline on its own; only PC-to-PC catch-up waits for the internet.
- Integrated GCash or any payment gateway
- Shifts, cash drawer counts, X/Z reports
- iPad or browser versions (Android is now Step 7: a full till on a tablet)
- Multiple stores
- BIR-compliant official receipts

## General requirements

- Clean, fast UI for counter use: large buttons, keyboard-friendly.
- Clear error messages for failed sync, missing items and printer errors.

## What the owner needs to provide

- A free Supabase account (needed at Step 4)
- Thermal printer model and paper width, 58mm or 80mm (Step 2)
- A USB barcode scanner for testing (Step 2)
- Store name for the receipt (Step 2)
- A decision on code signing (Step 5)

---

# For developers (and Claude Code): working on the code

Everything above is the owner's brief and takes priority. The notes below are a
quick orientation to the actual codebase and the helper subagents.

## What this app is, in code terms

An installed **Tauri 2** Windows desktop app. Two halves:

- **Engine (all business rules):** Rust in `src-tauri/`, crate `store_pos_lib`.
  Owns the SQLite database, receipt printing and cloud sync. SQLite is reached
  through `rusqlite` 0.32 (bundled). Commands are `#[tauri::command]` functions in
  `src-tauri/src/commands/*.rs`, listed in `commands/mod.rs`, and registered in the
  `generate_handler!` macro in `src-tauri/src/lib.rs`. Local data lives at
  `C:\StorePOS\data\store-pos.db`; backups at `C:\StorePOS\backups`.
- **UI:** React 18 + TypeScript + Vite 6 in `src/`. Screens in `src/screens/`,
  shared pieces in `src/components/`, typed command wrappers in `src/api.ts`, types
  in `src/types.ts`. The UI reaches data **only** through the engine's commands.
- **Cloud:** Supabase (Postgres + Auth + Storage), schema in `supabase/schema.sql`,
  per-store row-level security. Used for backup and to keep PCs in step, never as
  the thing a sale waits on.

## How to run and test

- UI only: `npm run dev` serves the screens at http://localhost:1420, but that bare page has
  no engine and stays on "Starting…". Fake-data screens are the visual harness (below).
- Whole app: `npm run tauri dev`
- **License code:** on a PC that is not unlocked, both shops open on the license screen (docs/license-codes.md). Never print the
  owner's secret codes (`%USERPROFILE%\StorePOS-keys\secret-codes.txt`) in chat, logs or the repo.
- **Test shop:** `npm run tauri:test` (or the installed app started with `--test`) opens a
  separate shop in `C:\StorePOS-TEST` with cloud sync locked off in the engine, a "TEST SHOP"
  banner, and "Fill with sample shop" (3 months of made-up trading; PINs 111111 / 222222 /
  333333). Only one copy of the app runs at a time, so close the real one first. See `src-tauri/src/mode.rs`.
- Typecheck / build UI: `npm run build` (`tsc && vite build`)
- Build the installer: `npm run release` (NSIS, unsigned, no updater and no signing key). Writes
  `release/<version>/` (installer + `WHAT-CHANGED.txt`), installed by hand on each PC. Steps in
  `docs/release-checklist.md`. Only build when the owner asks. The tablet build (`npm run release:android`)
  still needs the Android key in `%USERPROFILE%\StorePOS-keys`, never in the repo.
- Rust engine: from `src-tauri/`, `cargo check` / `cargo build` / `cargo test`.
  `cargo` may not be on PATH — it is at `C:\Users\<user>\.cargo\bin` (in a POSIX
  shell, `"$HOME/.cargo/bin/cargo"`).
- **Automated tests:** `cargo test` from `src-tauri/` (hands-on QA also lives in
  `docs/qa/`). Tests run against an in-memory SQLite database built from the real
  `MIGRATIONS`, via the shared harness in `src-tauri/src/testing.rs` (`TestDb::new()`,
  `add_user`, `add_item`, the `sale(...)` builder). They never touch `C:\StorePOS`.
  Add new engine tests with the `test-writer` subagent.
- Check a screen by eye with the visual harness:
  `docs/qa/visual/harness.html?view=<cashier|login|payment|inventory|…>`
  (`&theme=dark`, `&nopics=1`).

## Conventions that must hold (the short list)

- Money is integer **centavos** (`i64` / `number`), never floating point.
- Stock is **append-only** `stock_movements`; current stock is the `item_stock`
  view (a sum), never a stored total. Items are **archived, never deleted**.
- **The license lock** is one gate in front of every command (`license::gate` in `lib.rs`). While locked, only
  `OPEN_WHILE_LOCKED` in `license.rs` answers; never add a command there that reads or changes shop data.
- Permissions are enforced **in the engine** (`require_active_user` / `require_admin`
  / `verify_admin_pin` in `src-tauri/src/auth.rs`). The `actor_id` from the UI is a
  claim the engine re-checks, not a grant.
- Every write **enqueues** its row for sync inside the same transaction
  (`enqueue(&tx, "table", &id)`); money operations are one transaction.
- Colours are **CSS tokens** in `src/styles.css` (`:root` / `:root[data-theme="dark"]`);
  never hardcode a colour. Design rules in `docs/design/theme.md`.
- **Migrations are append-only:** add a new numbered file in `src-tauri/migrations/`
  and register it at the end of the `migrations!` list in `db.rs` (it builds `MIGRATIONS`). Never edit a shipped one.

## Subagents

Project-specific agents live in `.claude/agents/`. Claude Code picks them
automatically from the "when to use" in each description; you can also call one by
name. Each is tuned to this codebase.

| Agent | When to use it |
|---|---|
| **code-reviewer** | After **any** code change, to catch bugs and convention breaks. Read-only. |
| **test-writer** | After new/changed engine logic, to write and run `cargo test` cases (checkout, voids, discounts, stock, receipt numbers). |
| **payments-security** | Whenever money, payments, GCash refs, voids, discounts, roles, PINs, the audit log or cloud credentials are touched. Read-only. |
| **db-specialist** | Schema changes, new migrations, query/index work, keeping the local SQLite and the Supabase schema in step. |
| **ui-ux** | Anything about how a screen looks, feels or is laid out — spacing, touch targets, keyboard, wording, light/dark. |
| **inventory-logic** | Product, stock and pricing logic — deduction on sale, restock on void, adjustments, low-stock, barcodes. |
| **reports-analyst** | Sales reports and totals (daily overview, cash/GCash split, top items, per-cashier). Verifies every figure against raw rows. |
| **debugger** | A bug, crash or failing test — reproduce, find the root cause, smallest fix, verify. |
| **researcher** | Facts that live outside the code — hardware (printers, scanners), vendor/library docs, APIs, receipt/tax rules. Web research, read-only on the code. |

## Orchestration rules

- **After any code change, run `code-reviewer`** before calling the work done.
- **Whenever payments, refunds, voids, discounts, roles or customer data are
  touched, run `payments-security`** before telling the owner it is finished. This
  is in addition to the code review, not instead of it.
- **After writing new logic, run `test-writer`** to cover it (and actually run the
  suite).
- **For schema changes, use `db-specialist`** (new migration + matching
  `supabase/schema.sql`, never editing a shipped migration).
- **For anything about screens or appearance, use `ui-ux`** (and check light + dark
  at 1366×768).
- Reviewers (`code-reviewer`, `payments-security`) are read-only: they report, the
  main session or another agent applies the fix — then re-review.
- Keep the owner's "stop after each build step and wait for confirmation" rule: the
  agents help within a step; they do not start the next step on their own.

## Planning rule

Before starting any task that touches multiple files, money/payments,
permissions, or the database:
1. Write a short plan: what will change, which files, and any risks.
2. Wait for my approval before editing code.

Small, obvious fixes (typos, single-line changes) can be done directly.

## Communication style

Explain things in a plain-English senior engineer tone. Clear, like you are talking
to a developer who knows the project but does not want dense technical language.

Rules:
- Use simple words.
- Avoid heavy jargon unless it is necessary. When you use a technical term, explain it briefly.
- Prefer short sentences.
- Explain what happened, why it matters, and what we should do next.
- Replace abstract language with concrete meaning.
- Use small tables only when they make the answer clearer.
- Always end with a clear recommendation.

Format every update like this:
1. **What happened**
2. **What it means**
3. **What is risky**
4. **My recommendation**
5. **Next prompt / next action**

When summarising diagnostics, separate:
- Facts we proved
- Guesses or interpretations
- What still needs testing

Keep the tone calm, clear, and practical. Do not sound like an academic paper.
