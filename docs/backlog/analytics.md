# Analytics

Status: **part one done; part two started 2026-11-16** (AN-03 and AN-08 built)
Earlier status: part one built (started 2026-11-15, after the owner answered AN-D1 to AN-D3 and chose to
see part one before the rest). Requested by the owner on 2026-11-15.
How this file is organized is explained in [README.md](README.md).

## The goal

Give the owner a screen that answers the questions a store owner actually asks:

- How much did we sell, this week compared with last week?
- How much of that was profit?
- Which items sell best, and which are sitting on the shelf?
- When is the store busiest?
- What will run out soon?
- How is each cashier and each PC doing?

Today the app only shows **today's** figures (Inventory → Today's sales): total, number of sales, cash and
GCash split, top items, per cashier. There is no way to look at last week, a month, or a trend.

## How it will work

- **A new "Analytics" tab**, for admins only, checked in the engine like every other admin screen.
- **Pick a period:** Today, Yesterday, Last 7 days, Last 30 days, This month, Last month, or any two dates.
- **Everything is worked out from the records the app already keeps.** Every sale stores its date, cashier,
  PC, payment method and discount, and every sale line stores the item's price **and cost at the time of
  sale**. So analytics needs no new data entry, and past sales are included from day one.
- **It works with no internet.** The figures come from this PC's own database, which holds every PC's sales
  once they have synced. The screen says how fresh it is, for example "Counter 2 last synced 3 hours ago".
- **It only reads.** Analytics never changes a sale, an item or stock, and nothing new is sent to the cloud.
  The cloud setup file (`schema.sql`) does not change.
- **Voided sales are never counted** as sales. They are shown separately, as a count and a value.
- **Both looks.** Charts use the theme's named colours, so they work in light and dark mode.

### What "profit" means here

Profit = what the items sold for, minus what they cost you, minus discounts given. The cost used is the one
saved on the sale line at the moment of sale, so changing an item's cost later does not rewrite history.

Two honest limits, which the screen will state plainly:

1. **An item with no cost entered counts as costing ₱0**, which makes profit look too high. The screen will
   say "5 items sold have no cost entered" and list them, so they can be fixed in Inventory.
2. **A discount applies to the whole sale, not to one item.** So the totals show profit after discounts, while
   the per-item tables show each item before discounts. Both are labelled.

It is gross profit only. Rent, wages and electricity are not known to the app.

## Summary

| Epic | Stories | Tickets |
|---|---|---|
| A. The figures (engine) | 2 | AN-01 to AN-04 |
| B. The Analytics screen | 4 | AN-05 to AN-11 |
| C. Getting the numbers out | 1 | AN-12 |
| D. Trust and release | 2 | AN-13 to AN-15 |

Rough size: four to five days of work. It can be built in two parts: Epics A, B (first half) and D give a
useful screen in about three days; the rest follows.

## Owner decisions needed first

### AN-D1 · Which figures matter most      [Owner · S]

The list below is what I propose for the first version. Strike out anything not wanted, or add what is missing.

| Section | Shows |
|---|---|
| Summary | Sales, number of sales, average sale, items sold, gross profit and margin, discounts given, voids. Each with the change against the previous period. |
| Sales over time | A bar per day (or per hour when the period is one day). |
| Busiest times | Sales by hour of the day, and by day of the week. |
| Payment | Cash and GCash split. |
| Items | Best sellers by quantity, by sales and by profit. Slow movers: items in stock that have not sold in the period. Sales by category. |
| Stock | Value of stock on hand at cost. Items likely to run out soon, from how fast they have been selling. |
| People and PCs | Sales, voids and discounts per cashier, and sales per PC. |

- [x] Owner confirms or changes the list. **Confirmed as proposed on 2026-11-15 ("the lists are good enough").**

### AN-D2 · Should profit and costs be shown      [Owner · S]

| Option | Result |
|---|---|
| Show profit (recommended) | The most useful number for an owner. Only admins can open Analytics, so cashiers never see costs or profit. It is only as good as the costs entered in Inventory. |
| Sales only | Simpler, and nothing sensitive on screen if someone looks over a shoulder. Profit can be added later. |

- [x] Owner picks one. **Show profit, chosen 2026-11-15.** Gross profit and margin are in; Analytics stays
  admin-only, and the "items sold with no cost entered" notice must be shown wherever profit is.

### AN-D3 · Getting figures out of the app      [Owner · S]

| Option | Result |
|---|---|
| Save as a spreadsheet file (recommended) | A button saves the period's figures as a CSV file that opens in Excel or Google Sheets. |
| Print a summary | A one-page summary on a normal printer. More work, and the thermal printer is too narrow for tables. |
| Neither for now | View on screen only. |

- [x] Owner picks one or more. **Save as a spreadsheet (CSV), chosen 2026-11-15.** Printing a summary is not
  wanted. Built in AN-12, after part one.

---

## Epic A: The figures (engine)

### Story A1. As the owner, the numbers are right, and they are the same numbers everywhere.

#### AN-01 · One place that works out the figures      [Claude · L]

All figures come from one new engine module (`src-tauri/src/commands/analytics.rs`), so the same rule for
"what counts as a sale" is used by every chart and table.

- [x] A command that takes a start date and an end date and returns the summary: sales, count, average,
  items sold, cost, gross profit, discounts, voids, cash and GCash.
- [x] The same figures for the period just before, of the same length, for the comparison.
- [x] Admin only, checked in the engine (`require_admin`), like the activity log.
- [x] Days are the store's days (the `local_date` saved on each sale, Philippine time), never the cloud's
  or UTC days, so a sale at 11:50 pm counts on the right day.
- [x] Completed sales only; voided sales reported separately.
- [x] Money stays in whole centavos throughout. Percentages are worked out at the end, never stored.

**Done when:** for any period, the summary equals what adding up the sales by hand gives (checked in AN-13).

#### AN-02 · Sales over time and busiest times      [Claude · M]

- [x] Sales and number of sales per day across the period, including days with no sales (as zero, so gaps show).
- [x] Per hour when the period is a single day.
- [x] Totals by hour of the day and by day of the week across the period.

**Done when:** the daily figures add up exactly to the summary total for the same period.
**Needs:** AN-01.

#### AN-03 · Items, categories, cashiers and PCs      [Claude · M]

Built 2026-11-16 as two commands in `analytics.rs`: `analytics_items` and `analytics_people`.

- [x] Per item: quantity sold, sales, cost, profit, and its share of total sales. Sortable by any of them.
  Grouped by `item_id`, so renaming an item does not split its history; shown under its current name.
- [x] Per category: the same totals, added up from the item rows in memory so there is only one count.
  Items with no category are grouped as "No category". The category is the item's category **today**.
- [x] Slow movers: items that are in stock, not archived, and had no sales in the period, with the
  money tied up in each and when it last sold (searched back one year, no further).
- [x] Per cashier and per PC: sales, count, average, voids, discounts. Voids are counted against the
  cashier who **made** the sale. Deactivated staff still appear, marked as no longer active.
  (The screen for this is AN-10; the figures are ready.)
- [x] The list of sold items that have no cost entered. **Already done in AN-01.**

**Done when:** the per-item sales add up to the summary's sales before discounts.
**Needs:** AN-01.

### Story A2. As the owner, I know what to restock before it runs out.

#### AN-04 · Stock value and run-out estimate      [Claude · M]

Built 2026-11-16 as `analytics_stock`. It takes **no period**: stock is what is on the shelf now, so
"when does it run out?" is a question about now. The rate always comes from the last 30 days.

- [x] Stock on hand for each item, valued at its current cost, and the total. Negative stock counts as
  nothing towards the total rather than as a negative amount, and archived items are left out.
- [x] For each item: average pieces sold per day over the last 30 days, and the days of stock left at
  that rate. The rate is over the whole 30 days, not over the days it happened to sell on — an item
  that sells 30 on three days is 1 a day, not 10. Rounded down, so the warning comes early.
- [x] Items with too little history (new, or sold on fewer than 3 separate days) are marked "not enough
  history" and kept out of the run-out list, not given a made-up number.
- [x] Items with negative stock are listed first, as they need a count. An item at zero that sells well
  shows "out now", which is the most urgent row of all.

**Done when:** an item that sells 10 a day with 30 in stock shows "about 3 days left".
**Needs:** AN-01.

---

## Epic B: The Analytics screen

### Story B1. As the owner, I open one screen and see how the store is doing.

#### AN-05 · The Analytics tab and the period picker      [Claude · M]

- [x] A new top-bar tab, "Analytics", shown to admins only.
- [x] Period buttons: Today, Yesterday, Last 7 days, Last 30 days, This month, Last month, and "Choose dates".
- [x] The chosen period is written out in words, for example "1 to 7 November 2026, compared with 25 to 31 October".
- [~] Partly done: the period line says the figures include every PC that has synced. The per-PC
  last-synced detail and the over-a-day warning are still to do (the top bar already carries a sync status).
- [x] A clear empty state when the period has no sales.

**Done when:** switching period redraws every section, and a cashier cannot reach the tab or its figures.
**Needs:** AN-01.

#### AN-06 · Summary tiles      [Claude · M]

- [x] One tile per headline figure from AN-D1, large and readable.
- [x] Each shows the change against the previous period, with an arrow and a word ("up 12%"), so it is not
  told by colour alone. Up is not always good: for voids and discounts, up is shown as a warning.
- [x] The profit tiles are left out if AN-D2 says sales only.
- [x] The "items with no cost entered" notice sits beside the profit tile when it applies.

**Done when:** the tiles match the engine's figures to the centavo.
**Needs:** AN-05.

### Story B2. As the owner, I can see trends and busy times at a glance.

#### AN-07 · Charts      [Claude · L]

Charts are drawn by the app itself, with no outside chart library, so they stay small, work offline, and
follow the theme in light and dark.

The form of each chart is chosen by what the owner needs to do with the figures (decided 2026-11-15):

- [x] Sales over time: one bar per day for periods up to about a month (or per hour for a single day),
  because the owner compares individual days. A line for longer periods, where the direction matters more.
- [x] Busiest times: a heat grid, days of the week down the side and hours across the top, darker meaning
  busier. It shows combinations such as "Saturday 5 to 7 pm" that two separate bar charts cannot.
- [x] Categories: horizontal bars, biggest at the top, so they can be ranked at a glance and long names
  fit beside them (`RankedBars`, built 2026-11-16). Best sellers ended up as a sortable table instead:
  the owner wants to read exact figures and compare three measures, which bars cannot do.
- [x] Cash and GCash: one split bar, green and blue as everywhere else in the app, with the amounts printed on it.
- [x] One colour (the app's green, darker meaning more) for everything else. Amber and red stay reserved for
  warnings. No pie or donut charts, and never two different scales on one chart.
- [x] Hovering or clicking a bar shows its exact figure. Every chart also has its figures as a table beneath
  or behind a "Show as table" button, for exact reading.
- [x] Axis labels in pesos, shortened sensibly (₱12.5k), with the full figure on hover.

**Done when:** each chart has been photographed in light and dark at 1366 × 768 and reads clearly in both.
**Needs:** AN-02, AN-05.

### Story B3. As the owner, I know which items make money and which do not move.

#### AN-08 · Items and categories      [Claude · M]

Built 2026-11-16.

- [x] Best sellers table with category, quantity, sales and profit, sorted by Sales / Quantity / Profit
  buttons. Paged at 25. **Share dropped by the owner on 2026-11-16** after seeing it: it said little the
  Sales column does not. Category stayed, for spotting a whole shelf doing badly. Share is still shown
  per category, where it answers a real question ("Drinks is 30% of the shop"). **Changed from the plan:** no item picture in this table. The rows are dense
  and the picture added height without telling the owner anything the name does not. Column headings
  are not click-to-sort either; three plain buttons say what is being sorted, which is easier to hit.
- [x] Sales by category, as horizontal bars, biggest first, top 8 drawn and the rest in the table view.
- [x] Slow movers list, with stock on hand, the value tied up, and when each last sold.
- [x] Clicking an item opens it in Inventory, already searched for it (and with archived items shown
  when the item is archived, or the list would arrive empty).
- [x] Sales here are labelled as **before** a whole-sale discount, because the headline tiles are after
  one and the two figures must not look like a mistake.

**Done when:** sorting by profit and by quantity gives different, correct orders on test data.
**Needs:** AN-03, AN-05.

#### AN-09 · Stock outlook      [Claude · M]

Built 2026-11-16 as the "Stock outlook" card at the foot of Analytics.

- [x] Total stock value, with a warning when items in stock have no cost entered (the total is too low
  by whatever they are worth).
- [x] "Runs out next" list, soonest first, with days left and the usual daily sales, paged at 25.
  A three-day **reorder** mark was built and then **dropped by the owner on 2026-11-16**: the line has
  to match their real resupply time or it is a warning that is trusted while being wrong, and they did
  not want to maintain that number. The list is sorted soonest-first, which says the same thing without
  claiming a threshold.
- [x] Negative-stock items flagged at the top, worded as a counting problem rather than a reorder.
- [x] The card says in plain words that it is an estimate, and what it assumes.

**Done when:** the list matches AN-04's figures.
**Needs:** AN-04, AN-05.

### Story B4. As the owner, I can compare cashiers and PCs fairly.

#### AN-10 · People and PCs      [Claude · S]

The figures were built on 2026-11-16 with AN-03; this ticket is now the screen only.

Built 2026-11-17.

- [x] Per cashier: sales, number of sales, average sale, discounts, and the sales of theirs that were
  later voided. Nothing on this card can be sorted or ranked.
- [x] Per PC: sales and number of sales, with a note that a PC which has not synced looks quiet.
- [x] Deactivated staff still appear for periods when they sold, marked "no longer active".
- [x] **Wording, from the security review (2026-11-16):** this table can be used to judge people, so it
  must not overstate what it knows. Head the void column "Sales by this person that were later voided",
  not "Voids", and put it beside their number of sales so it reads as a rate rather than a tally. A void
  can be a customer changing their mind, a price typed wrong, or a staff member still learning. Do not
  offer a sort by voids or discounts, and never a "worst cashier" view.

**Done when:** the per-cashier totals add up to the summary total.
**Needs:** AN-03, AN-05.

#### AN-11 · Move "Today's sales" under Analytics      [Claude · S]

Inventory → Today's sales shows a small part of what Analytics will show. Keeping both would mean two
places that could disagree.

Built 2026-11-17.

- [x] Replace Inventory's "Today's sales" tab with a link to Analytics set to Today. The link passes a
  counter, not a flag, so asking for it twice works twice.
- [x] Remove the old today-only command. `today_overview` and its `TodayOverview` / `TopItem` /
  `CashierTotal` structs are deleted from the engine, with the registration, the wrapper and the types.
  Everything it showed — today's total, number of sales, cash, GCash, voids, top items, per cashier —
  is on the Analytics screen with Today chosen, and all of it is admin-only.

**Done when:** there is one place for sales figures, and it is admin-only.
**Needs:** AN-06.

---

## Epic C: Getting the numbers out

### Story C1. As the owner, I can take the figures to a spreadsheet.

#### AN-12 · Save as a spreadsheet file      [Claude · M]

Only if chosen in AN-D3.

Built 2026-11-17.

- [x] A "Save as spreadsheet" button beside the period buttons. One CSV holding seven blocks: the
  summary with the previous period beside it, day by day (hour by hour for a single day), the items,
  the categories, what is in stock but did not sell, per cashier and per PC.
- [x] Saved into `C:\StorePOS\reports`, named `<store>-<from>-to-<to>.csv`.
- [x] Amounts written as plain peso numbers (1234.50) - no peso sign, no thousands separator - so a
  spreadsheet adds them up instead of treating them as text. The file starts with a byte-order mark,
  without which Excel on Windows turns an accented item name into mojibake.
- [x] The export is written to the activity log: who, which period, how many rows, and when.
- [x] 10 engine tests on `build_csv`, `pesos` and `csv_field`, mutation-tested 10 of 10. They include a
  walk of every money cell in the finished file against a plain-number pattern, so a figure formatted
  for looks would fail the build.

**Done when:** the file opens in Excel with correct columns, and its totals match the screen.
**Needs:** AN-06, AN-08, AN-10.

---

## Epic D: Trust and release

### Story D1. As the owner, I can trust the figures.

#### AN-13 · Prove the numbers      [Claude · M]

Done 2026-11-17.

- [x] Analytics checks added to `docs/qa/scripts/check_local_data.py` (L40 to L47). For five periods —
  one day, 7 days, 30 days, everything, and a span with no sales — every headline figure is worked out
  twice: once by the engine's own SQL, once row by row in Python. They must agree to the centavo. It also
  proves every slice adds back to the whole (per day, per hour, per cashier, per PC, per item), that the
  per-item figures minus the discounts equal the headline, that no voided sale is counted, that each
  sale's day matches the time on its receipt, and that the stock value is the same counted either way.
- [x] A scratch database of awkward cases: `docs/qa/scripts/make_tricky_db.py`. Built from the real
  migration files, never touching `C:\StorePOS`, holding a voided sale, a discounted sale, a sale at
  11:59 pm and one at 12:01 am, an item with no cost, an item renamed after it sold, an item archived
  after it sold, a stretch with no sales, a deactivated cashier, a cashier whose only sale was voided,
  an item below zero, an item that arrived mid-month, and a second PC.
- [x] The checks are proved able to fail: `docs/qa/scripts/prove_checks_bite.py` breaks one thing at a
  time in a copy and expects a complaint. **10 of 10 breakages caught.**
- [x] Blind spots written down rather than left unsaid. These checks compare two records of the same
  fact, so they cannot catch a single value that is simply wrong and contradicts nothing: an item's cost,
  a cost snapshot, an opening stock figure, stock that walked off the shelf, or a sale on a PC that has
  not synced. Only AN-15 — the owner checking a real day — covers those.
- [x] Add engine tests for the profit and comparison arithmetic. **Done 2026-11-15:** 18 `cargo test` cases
  in analytics.rs, including one that proves the headline total, the daily chart and the busy-times grid all
  add up to the same money across a week of cash, GCash, discounts and a void. (F-004 was already started by
  the tests written for `my_sales_today`.)

**Done when:** every check passes, and a deliberately wrong figure makes a check fail.
**Result:** 40 checks pass on the scratch database and 42 on the owner's own, with 10 of 10 deliberate
breakages caught. One pre-existing failure on the owner's PC, unrelated to analytics: L23, two sessions
left open on Counter 1 (see docs/qa/findings.md).
**Needs:** AN-01 to AN-04.

#### AN-14 · Fast enough on a busy store's history      [Claude · M]

- [x] Build a scratch database with two years of made-up sales (about 150,000 sales).
  `docs/qa/scripts/make_big_db.py`: 156,427 sales, 391,340 lines, 395,541 stock movements, 400 items, 3 PCs.
- [x] Every section must appear within one second for a 30-day period, and within three for a full year.
  Measured 2026-11-17 after migration 007, release build, with
  `STOREPOS_BENCH_DB=<path> cargo test --release analytics_speed -- --ignored --nocapture`:

  | What | Before | After |
  |---|---|---|
  | 30 days, whole screen | 2,608 ms | 382 ms |
  | A year, whole screen | 4,935 ms | 1,456 ms |
  | Stock outlook | 3,691 ms | 116 ms |
  | A year as a spreadsheet | 5,359 ms | 1,455 ms |

  Slowest single section: "items and categories" for a year, 727 ms.
- [x] Add a database index if a section is slow. Migration 007 swaps the stock-movements index for a
  "covering" one (item, date, quantity), so stock totals and "first stocked" are read from the index alone.
  (An index is a local speed-up only; it changes no data and nothing in the cloud.)
- [ ] **Known candidate, found 2026-11-16:** the Stock outlook asks
  `SELECT item_id, substr(MIN(created_at_utc), 1, 10) FROM stock_movements GROUP BY item_id` to find when
  each item was first stocked. It cannot be bounded by date — it needs the earliest row ever — so it reads
  every movement row, under the till's lock, and that table grows with every sale line for ever. (It used
  to call `date()` on each row; taking `MIN` of the raw timestamp and cutting it afterwards already removed
  that cost, since the timestamps are one fixed shape and sort correctly as text.) If it is still slow on
  the two-year test data, the fix is a covering index on `stock_movements(item_id, created_at_utc)` or
  caching "first stocked" on the item row; a `db-specialist` job.
- [x] Selling must never wait for analytics: the figures are worked out without holding up the till.
  Done 2026-11-17: Analytics reads through its own READ-ONLY connection (`ReportDb`, `db::open_reader`), each
  request inside one read transaction so its figures are one moment. Backup restore closes that connection
  before swapping the file. Proven by `report_connection_tests` (a sale commits mid-report without waiting).
  **Hands-on check still owed:** open Analytics, restore a backup, confirm Analytics shows the restored figures.
- [x] **Cashier-screen stress test** (2026-11-18): `src-tauri/src/till_speed.rs`, ignored by default, run with
  `STOREPOS_BENCH_DB=<path> cargo test --release till_speed -- --ignored --nocapture`. Calls the real code
  (`checkout_on`, `list_items_on`, `find_item_by_barcode_on`; each command is a one-line hand-over to these)
  on a copy of the two-year scratch shop, then rings up 1,000 sales back to back. Target: 95% under 250 ms.

  | What | Middle | 95% under | Worst |
  |---|---|---|---|
  | Scan a known barcode | 60 ms | 80 ms | 110 ms |
  | Search box, one keystroke | 63 ms | 73 ms | 79 ms |
  | Checkout | 48 ms | 71 ms | 202 ms |
  | Reload items after a sale | 63 ms | 75 ms | 114 ms |
  | Checkout + reload (what the cashier waits) | 112 ms | 148 ms | 266 ms |

  First 100 checkouts averaged 48 ms, last 100 averaged 51 ms: no slowdown across the burst. Checks passed:
  1,000 unique receipt numbers with no gaps, every sale adds up, stock fell by exactly what was sold, every
  new row queued for the cloud. Reviewed by code-reviewer and payments-security (no findings above low).
- [x] **Two steps that grow with history** — FIXED 2026-11-18 (owner-approved). Scan: `ITEM_SELECT` sums one
  item's movements through the migration-007 covering index. Checkout: one shared `next_receipt_seq()`
  (sales.rs, also used by backup.rs) jumps to this PC's highest receipt via migration 008's index; proven equal
  to the old rule on 960 random awkward cases plus edge tests. Re-run on the two-year scratch shop:
  scan 59 → 0.2 ms, checkout 45 → 3 ms, search 59 → 37 ms, checkout + reload 106 → 40 ms (middle figures);
  first and last 100 checkouts both about 5 ms. Reviewed by code-reviewer and payments-security: clean.
  Original note:
  a scan sums EVERY item's stock movements to show one item's stock (the `item_stock` view is materialised
  whole), and checkout's receipt-number guard reads all of this PC's past sales (no index on
  `sales(device_id, receipt_number)`). Re-run the stress test before and after any fix.

**Done when:** the timings are measured and written in the build notes.
**Needs:** AN-13.

### Story D2. As the owner, I have tried it on my own store's data.

#### AN-15 · Record it and release it      [Claude + Owner · S]

- [x] Added the Analytics screen to `docs/design/theme.md` (2026-11-17): the chart colour tokens and why
  the brand green is not among them, the form rules (24px bar cap, rounded data end, bars up to a month
  then a line, horizontal bars for ranked names, no pie charts, always a table view), the harness views
  for both looks, and four things learned the hard way on this screen.
- [x] Added hands-on cases to `docs/qa/test-cases.md` (2026-11-17): section L, 33 cases, including the
  ones only a person can do — comparing a tile against the cash drawer, an item's stock against the
  shelf, and a cashier's total against their own "My sales today".
- [ ] Raise the version and build a new installer.
- [ ] Owner compares one day's Analytics figures against that day's receipts or cash count.

**Done when:** the owner has checked a day they know against the screen and says the numbers are right.
**Needs:** AN-05 to AN-14.

---

## Order of work

1. Owner decisions AN-D1 to AN-D3.
2. **Part one (about three days):** AN-01, AN-02, AN-05, AN-06, AN-07, AN-13. This gives the tab, the period
   picker, the summary tiles, the sales chart and proven numbers.
3. **Part two:** AN-03, AN-04, AN-08, AN-09, AN-10, AN-11.
4. AN-12 (export), AN-14 (speed), AN-15 (release).

## Not included

- **Viewing analytics on a phone or from home.** The figures live on the store PCs. A web or phone view would
  be a separate project, and Android, iPad and browser versions are out of scope in the project brief.
- **Net profit.** Rent, wages and other expenses are not recorded in the app.
- **Sales forecasts** beyond the simple "days of stock left" estimate.
- **Customer analytics.** The app does not record who the customer is.
- **Shift or cash-drawer reports**, which are out of scope in the project brief.
- **Official tax reports.** This is not a BIR-registered system.
