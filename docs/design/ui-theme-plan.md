# UI/UX theme for Store POS: "Counter"

> **Status: built in version 0.5.1 (2026-11-15).** Approved by the owner after seeing the preview page.
> One addition was made at the owner's request after approval: **item pictures**, which does change the
> database and sync (this plan originally said it would not). What was built is recorded in
> [../step-5-notes.md](../step-5-notes.md); the lasting design rules are in [theme.md](theme.md).

## Context

The app works, but it looks like a default template: cold grey background, generic blue buttons, a plain
dark bar. Nothing on screen says which thing matters most, and the total (the one number the cashier and the
customer both look for) is the same weight as everything around it.

The owner asked for a UI/UX pass and left the choice of theme to me. This plan sets one theme for the whole
app and a short list of usability fixes for the counter. It changes how the app **looks and feels only**:
no engine, database, sync or cloud changes, and every existing feature keeps working the same way.

This is a detour inside Step 5, at the owner's request. Automatic updates (Epic B) resume afterwards.

## The theme

**Name: Counter.** A bright, warm, calm screen for a shop counter, with one loud element: the total.

**Who it is for:** a cashier standing at arm's length, in a bright store, for a whole shift, often on a
small or cheap monitor. So: a light theme (dark screens wash out in daylight), big type, big buttons, and
colour used only where it carries meaning.

| Part | Choice | Why |
|---|---|---|
| Background | Warm paper white, not cold grey | Easier on the eyes over a long shift; feels like a shop, not an office tool. |
| Main colour | Deep pine green | Green already means "go" and "money". Used for the one main action on each screen (Checkout, Complete sale, Save). |
| Cash vs GCash | Cash is green, GCash is blue | Matches what cashiers already associate with each. Picking the wrong payment method becomes harder. |
| Warnings | Amber | Offline, TEST mode, low stock, "no sync for a day". |
| Danger | Red, used rarely | Void, remove, deactivate, errors. Never for decoration. |
| Top bar | Very dark green-black | Frames the screen; status chips stand out on it. |
| Typeface | Atkinson Hyperlegible (bundled inside the app, works offline) | Designed for legibility at a distance. Its 0/O and 1/l/I are clearly different, which matters for GCash reference numbers and barcodes. Falls back to Segoe UI. |
| Numbers | Same width for every digit, right-aligned | Prices and totals line up in columns and do not jiggle as they change. |

**The signature element: the till display.** The cart's total sits in a dark panel with large light numerals,
like the display on a cash register. It is the loudest thing on the cashier screen, readable from the
customer's side of the counter. Everything else stays quiet so this stands out.

No dark mode in this pass. It can be added later as a setting because all colours will live in one place.

## Usability fixes included

Each of these is a look-and-feel change in the screens; none touches the engine.

**Cashier screen** (`src/screens/CashierScreen.tsx`)
- Till display for the total (above). Subtotal and discount shown smaller above it.
- Quantity − and + buttons become 44 px targets; the remove button moves apart from + so it is not hit by accident.
- Item cards: out-of-stock and low-stock items are visibly marked, not just a small red number.
- Empty cart shows a clear instruction instead of one grey line.
- Keyboard shortcuts with the key printed on each button: **F2** search, **F8** hold, **F9** resume,
  **F12** checkout. They are ignored while a dialog is open. The barcode scanner listener
  (`src/scanner.ts`) is left exactly as it is.

**Payment dialog** (same file, `PaymentModal`)
- Total due shown large. Cash and GCash become one two-part switch, green and blue.
- Quick-cash buttons larger. If the amount is short, the change line says "Short by ₱X" in red instead of "—".
- **Enter** completes the sale when it is valid.

**Sale complete dialog** (`ReceiptModal`)
- **Change** shown as a large headline above the receipt preview. It is the number the cashier needs next.

**All dialogs** (`src/components/ui.tsx`, `Modal`)
- **Esc** closes. The first field is focused. Error messages stay 7 seconds (now 4) and close when clicked.

**Top bar** (`src/App.tsx`, `src/components/SyncBar.tsx`)
- Clearer active tab. While on the test cloud project, a thin amber strip across the top says TEST, so test
  mode cannot be mistaken for live.

**Login** (`src/screens/LoginScreen.tsx`, `src/components/PinPad.tsx`)
- Staff tiles with initials. Larger PIN keys. Same behaviour.

**Inventory, Activity, Staff, Settings**
- Restyled through the shared classes: table headers stay visible while scrolling, money columns
  right-aligned, clearer row hover, consistent section headings and spacing. No layout rework.

**Everywhere**
- A visible focus outline for keyboard use. Minimum 44 px click targets and 15 px text.
- Checked at 1366 × 768, the smallest screen a store PC is likely to have.

## How it will be built

1. **Preview first, before the app changes.** Build one static page, `docs/design/theme-preview.html`, showing
   the cashier screen, payment dialog, sale-complete dialog and login in the new theme. The owner opens it in a
   browser and approves or asks for changes. Cheap to adjust at this point.
2. **Tokens.** Rewrite the top of `src/styles.css` as named values (colours, spacing, corner radius, type sizes)
   and restyle the existing classes with them. The class names already used across the screens (`btn`,
   `panel`, `field`, `table`, `badge`, `chip`, `modal`, and so on) are kept, so most screens change without
   being edited.
3. **Font.** Add the bundled font with `npm install @fontsource/atkinson-hyperlegible-next` and import it in
   `src/main.tsx`. If that package is unavailable, the fallback is Segoe UI with the same number settings.
4. **Screen edits** for the usability fixes above: `CashierScreen.tsx`, `ui.tsx`, `App.tsx`, `SyncBar.tsx`,
   `LoginScreen.tsx`, `PinPad.tsx`. The four inline `style={{…}}` uses become classes.
5. **Record it.** `docs/design/theme.md`: the colours, type, spacing and rules, so later screens match.
   Add the keyboard shortcuts and the new dialog behaviour to `docs/qa/test-cases.md`.
6. **Release as 0.5.1.** Raise the version in `src-tauri/Cargo.toml`, rebuild the installer, and the owner
   installs it over 0.5.0. That also exercises the "reinstall keeps your data" check (ticket S5-04).

Reused as they are: `fmtMoney` / `parsePesos` in `src/money.ts`, `Modal` and `useToast` in
`src/components/ui.tsx`, `useBarcodeScanner` in `src/scanner.ts`, `timeAgo` in `SyncBar.tsx`.

## Not in this pass

- Dark mode, a logo or icon redesign, new screens, new features.
- Rearranging Inventory, Activity, Staff or Settings beyond restyling.
- Anything in the engine, database, sync or cloud.

## Verification

1. `npm run build` and `cargo check` pass with no errors.
2. Run the app with `npm run tauri dev` and go through every screen: login, cashier, payment (cash and
   GCash), sale complete, hold and resume, inventory, activity, staff, settings, first-run tabs.
3. Keyboard: F2, F8, F9, F12, Enter and Esc each do what the plan says, and a barcode typed quickly still
   lands in the cart.
4. Shrink the window to 1366 × 768 and confirm nothing is cut off or overlapping on the cashier screen.
5. Contrast: body text, muted text, buttons and chips all meet the standard readability ratio (4.5 : 1).
6. Run `python -I docs/qa/scripts/check_local_data.py` after a few test sales: still 0 failed, proving the
   restyle changed nothing about how sales are saved.
7. Owner tries the rebuilt 0.5.1 installer at the counter and says whether it reads well from where a
   cashier stands.
