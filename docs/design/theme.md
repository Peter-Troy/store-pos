# Store POS design: the "Counter" theme

Applied in app version 0.5.1, with dark mode added in 0.5.2 (2026-11-15). The plans that led here are
[ui-theme-plan.md](ui-theme-plan.md) and [../backlog/ui-dark-mode.md](../backlog/ui-dark-mode.md).
Photographs of every screen are in [screenshots/](screenshots/), light at the top level and dark in
[screenshots/dark/](screenshots/dark/).

Use this file when adding or changing a screen, so new work matches the rest.

## The idea

A bright, warm, calm screen for a shop counter, with one loud element: the total.

It is for a cashier standing at arm's length, in a bright store, for a whole shift, often on a small monitor.
That is why the theme is light (dark screens wash out in daylight), the type is large, and colour is used
only where it tells the cashier something.

## Colours and what each one means

All colours are named values in the two blocks at the top of `src/styles.css`: `:root` for light and
`:root[data-theme="dark"]` for dark. **Never type a colour code anywhere else**, in the stylesheet or in a
screen. That one rule is what lets the whole app switch looks by swapping one list.

The table below names the light value. Each has a dark counterpart chosen for a dark background, not an
inverted version of the light one.

| Name in the code | Colour | Used for | Never used for |
|---|---|---|---|
| `--paper` | Warm off-white `#f6f3ec` | The app background | |
| `--panel` | White | Cards, dialogs, inputs | |
| `--ink` / `--muted` | Near-black green / grey-green | Text / secondary text | |
| `--primary` | Pine green `#0e6b4e` | The **one** main action on a screen (Checkout, Complete sale, Save), Cash, "good" | Decoration. Two green buttons side by side. |
| `--gcash` | Blue `#1d5fd1` | GCash, and only GCash | Links, info messages |
| `--warn` | Amber `#9a5200` | Warnings: offline, TEST mode, low stock, no sync for a day | |
| `--danger` | Red `#b3261e` | Void, remove, deactivate, errors, "short by" | Anything that is not a problem or a destructive action |
| `--bar` | Very dark green `#14211d` | The top bar, the login background, the till display | |

Rule of thumb: if a screen has more than one green button, one of them is wrong.

## Type

- **Atkinson Hyperlegible Next**, bundled inside the app so it works with no internet. It was designed for
  legibility at a distance. Its zero has a slash and its 1, l and I differ, so GCash reference numbers and
  barcodes are not misread.
- **Atkinson Hyperlegible Mono** for the receipt preview and GCash reference field, where characters must line up.
- Body text is 16 px. Nothing a cashier needs to read is below 13 px.
- **How heavy text is** (added 2026-11-16, after the owner said the screens read as too bold). Four named
  weights at the top of `src/styles.css`. **Never type a weight number in a rule** — use the token, the same
  way colours work. Plain text is 400 and is simply left alone.

  | Token | Weight | For |
  |---|---|---|
  | — | 400 | Body text, help text, anything being read rather than scanned |
  | `--w-label` | 500 | A name beside a value: item names, cart lines, field labels, tabs, chips, badges, stock warnings |
  | `--w-strong` | 600 | Figures, headings and buttons picked out at a glance: prices, line totals, `h1`–`h3`, the main action |
  | `--w-heavy` | 700 | The cart's own total row, a stat tile's number |
  | `--w-till` | 800 | Only the till display, the change due and the amount due. The loud things. |

  The reason there are four: with only 400 and 700 loaded, anything that needed to stand out at all had to be
  bold, so nothing stood out. If a screen still looks heavy, lower a rule by one step rather than adding a
  new weight.

  Watch for the two the browser makes bold on its own: a `<th>` and `h1`–`h3`. Both are set explicitly in
  `styles.css`; a new element of that kind needs the same treatment or it will quietly be full bold.
- All numbers use same-width digits (`tabular-nums`), so prices line up in columns and totals do not shift
  sideways as they change. Money in tables is right-aligned (`className="num"`).

## Sizes and shape

- Anything clickable is at least **44 px** tall (`--target`). Main actions are 56 px (`btn-big`).
- Corners: 8 px for buttons and inputs, 12 px for cards and panels, 16 px for dialogs.
- The layout is checked at **1366 × 768**, the smallest screen a store PC is likely to have.

## The signature: the till display

The cart's total sits in a dark panel with large light numerals (`.till`), like the display on a cash
register, readable from the customer's side of the counter. The same treatment is used once more, for the
change after a sale (`.done-change`). Do not use it anywhere else, or it stops standing out.

## Keyboard

| Key | Does | Where |
|---|---|---|
| F2 | Jump to the search box | Cashier screen |
| F8 | Hold the sale | Cashier screen |
| F9 | Resume a held sale | Cashier screen |
| F12 | Checkout | Cashier screen |
| Enter | Complete the sale / start a new sale | Payment and sale-complete dialogs |
| Esc | Close the dialog | Every dialog |

The key is printed on its button (`<kbd>`). Screen shortcuts are switched off while a dialog is open.
A visible green outline shows which control has keyboard focus.

The barcode scanner is unaffected: it listens for a fast burst of ordinary characters ending in Enter,
and takes priority over the Enter shortcut.

## Item pictures

- One picture per item, added in **Inventory → Edit → Add a picture**. Any photo works; the app shrinks it to a
  320-pixel square (about 20 KB) and keeps the whole product visible on a white background.
- Shown on the cashier screen's item cards and as a small thumbnail in the Inventory list.
- An item with no picture shows a quiet tile with its initials.
- If no item on screen has a picture, the cashier screen uses the shorter text-only cards, so a store that
  does not use pictures loses no space.
- Pictures live in the database (table `item_images`), so they work offline, are inside every backup file,
  and sync to the other PCs like any other record. They are not part of the nightly cloud snapshot.

## Words on screen

- Buttons say what they do: "Complete sale", "Remove picture", not "OK" or "Submit".
- States are spelled out: "Out of stock", "Low: 5 left", "Short by ₱45.00", not a bare number or a dash.
- Errors say what happened and what to do next, in the app's voice, never "Error 500".

## Checking a change by eye

`docs/qa/visual/harness.html` runs the real screens with made-up data and no database:

```
npm run dev
```

then open `http://localhost:1420/docs/qa/visual/harness.html?view=cashier` in a browser. Other views:
`login`, `pin`, `cashier-empty`, `payment`, `short`, `gcash`, `done`, `inventory`, `edit`, `staff`,
`settings`, and the Analytics views listed at the foot of this file. Add `&nopics=1` to see the cashier
screen without pictures, and `&many=1` to pad the catalogue out to 62 items for checking the pager.

## Dark mode (version 0.5.2)

Light stays the default. Dark is chosen per PC in **Settings → Appearance**, with three choices: Light, Dark
and Match Windows (which follows the PC's own Windows setting and changes with it, without a restart).

- The choice is **per PC**, kept in that PC's database (`app_settings`, key `theme`), which is never synced.
  A bright counter and a dim back room can differ.
- Only an admin can change it, checked in the engine like every other setting, and it is written to the
  activity log.
- A small script in `index.html` applies the remembered choice **before the first screen is drawn**, so a dark
  PC never flashes white while starting.

What changes, and what deliberately does not:

| Part | In dark mode |
|---|---|
| The till display | Becomes the **brightest** panel on the screen (solid green with near-white numerals) instead of the darkest. It must stay the loudest thing either way. |
| Solid buttons | Green, blue and red become lighter, and their text becomes dark (`--primary-ink`, `--gcash-ink`, `--danger-ink`). |
| Item pictures | Stay on a **white tile**, because photos are saved on white and a dark tile would look cut out. They are dimmed slightly (`--pic-filter`) so a wall of white tiles does not glare. |
| The receipt preview | **Stays paper-coloured in both modes.** It shows what the printer will produce. |
| Status chips | Keep their meanings, with darker fills and lighter text; they always sit on the dark top bar anyway. |
| Low stock | Gained an amber border on the item card, in **both** modes, so it is not only a colour of text. |
| Native scroll bars, dropdowns and checkboxes | Follow the theme, through `color-scheme` on the page. |
| Layout, sizes, wording, keyboard keys | Unchanged. Dark mode is colour only. |

To check a screen in dark, add `&theme=dark` to the visual check address (see below).

## Charts and the Analytics screen (version 0.6.x)

Charts are drawn by the app itself. No chart library: they have to work with no internet, follow the
theme in both looks, and stay small.

### Colour

Charts do **not** use the brand green `--primary`. It is too grey to read as a fill. They use their own
tokens, chosen with a palette validator and a lightness check, in both themes:

| Token | For |
|---|---|
| `--chart-cash` | cash, and the single-series colour for everything that is not a split |
| `--chart-gcash` | GCash, and only GCash |
| `--chart-cash-ink` / `--chart-gcash-ink` | text printed **on** a filled block: white or near-black by the fill, never the series colour |
| `--chart-grid` | grid lines, one step off the surface, hairline |
| `--chart-track` | the empty part of a bar |
| `--heat-0` to `--heat-5` | the busy-times grid: one hue, palest to deepest |

**Do not hand-tune these.** They were picked against the chart surface for colour-blind separation.
Amber and red stay reserved for warnings and never become a series.

### Form

| Rule | Why |
|---|---|
| Bars are capped at 24px wide; the rest of the slot is deliberate air | A bar that fills its slot reads as a block, not a measurement |
| Square at the baseline, rounded 4px at the data end | The rounded end says which end carries the value |
| One bar per day up to about a month, a line beyond that | Up to a month the owner compares individual days; past that the direction matters more |
| Horizontal bars for ranked names (categories), biggest at the top | A long name fits beside its bar instead of being turned on its side |
| Only the best column is labelled | A number on every column goes unread |
| No pie or donut charts, ever. No two scales on one chart | Both are guesses dressed as figures |
| Every chart has a **Show as table** button | No figure is ever locked behind hovering |
| Axis amounts shortened (₱12.5k), the full figure on hover | |

### Things learned the hard way, on this screen

- **A number that decides what you see is either the owner's or printed on the screen.** A three-day
  "reorder" badge was built on an invented threshold and removed at the owner's request: a warning that
  fires too late is worse than none, because it still reads as a warning. The list is sorted soonest-first
  instead, which says the same thing without claiming a line.
- **Two figures that nearly agree are worse than two that plainly do not.** Per-item sales are before a
  whole-sale discount and the headline tiles are after, so they will never match. Both are labelled.
- **Never word one figure as a share of another unless it is one.** The voided column was first headed
  "Of those, later voided" — false, because a voided sale is not in the sales count at all.
- **Explanations compete with figures.** Each review added a caveat and the stock card ended up with four
  blocks of grey text; the owner asked for one back out. Keep the caveat that changes what someone would
  *do*, and move the working to the foot of the card.

### Checking it by eye

Views for the visual check, all with `&theme=dark` for the dark look:

`analytics`, `analytics-day` (one day, hour by hour), `analytics-30`, `analytics-table`,
`analytics-items`, `analytics-profit` (sorted by profit), `analytics-stock`, `analytics-people`,
`inventory-today` (proves Inventory's link lands on Analytics set to Today).

The charts have been photographed in both looks at 1366 × 768.
