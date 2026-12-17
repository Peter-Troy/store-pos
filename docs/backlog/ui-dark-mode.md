# Dark mode

Status: **BUILT in version 0.5.2 on 2026-11-15.** Requested by the owner the same day.
What shipped is recorded in [../step-5-notes.md](../step-5-notes.md); the lasting rules are in
[../design/theme.md](../design/theme.md).
How this file is organized is explained in [README.md](README.md).

## The goal

Give each PC a choice between the current light look and a dark one.

The light "Counter" theme stays the default. It was chosen because a bright store washes out dark screens.
Dark mode is for the other cases: a dim counter, an evening shift, a back-office PC, or simply preference.

Dark mode changes colours only. Layout, sizes, wording, keyboard keys and every feature stay exactly the same,
and nothing in the engine's rules, the database or sync changes.

## Summary

| Epic | Stories | Tickets |
|---|---|---|
| A. Dark mode | 3 | UI-01 to UI-06, plus one owner decision |

Rough size: one to one and a half days of work.

## Owner decision needed first

### UI-D1 · Who chooses the look, and what is the default      [Owner · S]

| Question | Recommended | Other option |
|---|---|---|
| Who can switch it? | An admin, in Settings, per PC. A counter PC then looks the same for every cashier on every shift. | Anyone, with a button in the top bar. Quicker to reach, but the screen may change between shifts. |
| What choices are offered? | Light, Dark, and "Match Windows" (follows the PC's own Windows setting). | Light and Dark only. |
| What is the default? | Light, so nothing changes for a PC until someone chooses. | Match Windows. |

- [x] Owner confirms the three answers, or changes them. *Built to the recommended answers on 2026-11-15
  (admin, in Settings, per PC; Light / Dark / Match Windows; default Light), with the owner invited to say if
  they would rather have it another way.*

---

## Epic A: Dark mode

### Story A1. As the owner, I can choose a dark look for a PC and it stays that way.

#### UI-01 · Put every colour under a name      [Claude · M]

Dark mode works by swapping one list of named colours for another. Today most colours are named, but about
24 are still typed directly into the style rules (the status chips, some borders, a few white backgrounds).
Those would stay light in dark mode.

- [x] Give each remaining typed-in colour a name at the top of `src/styles.css`.
- [x] Replace the typed-in colours in the rules with their names.
- [x] Photograph every screen before and after with the visual check (`docs/qa/visual/harness.html`).

**Done when:** no colour code appears below the list of named values in `src/styles.css`, and the light theme
looks identical before and after.

#### UI-02 · Design the dark colours      [Claude · M]

A dark theme is not the light one inverted. Each colour is chosen again for a dark background.

- [x] Choose the dark set: background, cards, lines, text, and dark-background versions of green, GCash blue,
  amber and red that are still readable.
- [x] Keep the meanings unchanged: green is the one main action and Cash, blue is GCash only, amber is a
  warning, red is void, remove and errors.
- [x] Decide how the till display stands out when everything around it is already dark. Proposed: it becomes
  the brightest panel on the screen (pine green with near-white numerals).
- [x] Check every text and background pair for readability (at least 4.5 to 1 contrast).
- [x] Add a dark version of each screen to `docs/design/theme-preview.html` for the owner to approve.

**Done when:** the owner has seen the dark preview page and approved it.
**Needs:** UI-01, UI-D1.

#### UI-03 · The switch, and remembering the choice      [Claude · M]

- [x] Add "Appearance" to Settings with the choices from UI-D1.
- [x] Save the choice for this PC only. It is a setting of the PC, not of the store, so it does not sync.
- [x] Apply it before the first screen is drawn, so a dark PC never flashes white on startup.
- [x] The login screen and first-run screen follow the choice too.
- [x] With "Match Windows", the app changes when Windows changes, without a restart.
- [x] Only an admin can change it (checked in the engine, like every other setting), if that is the answer to UI-D1.

**Done when:** a PC set to Dark opens dark after a restart, and a second PC is unaffected.
**Needs:** UI-02.

### Story A2. As a cashier, everything is as readable in dark mode as in light.

#### UI-04 · The parts that need special care      [Claude · M]

- [x] **Item pictures.** Photos are saved on a white background. In dark mode they stay on a white tile with
  rounded corners, like a product label, so a white box does not glare and nothing looks cut out.
- [x] **Receipt preview.** Stays paper-coloured in both modes, because it shows what will print.
- [x] **Status chips, badges and the TEST strip.** Still clearly amber, red or green on a dark background.
- [x] **Low stock and out of stock** item cards stay distinguishable from each other and from normal cards.
- [x] **Keyboard focus outline** is visible on dark.
- [x] **Disabled buttons** look disabled, not invisible.
- [x] **Scroll bars and the browser's own controls** (dropdowns, checkboxes) follow the dark setting.

**Done when:** each item above has been seen in a dark screenshot and looks right.
**Needs:** UI-03.

### Story A3. As the owner, dark mode was checked as carefully as the light theme.

#### UI-05 · Check every screen in dark      [Claude · M]

- [x] Add a dark option to the visual check and photograph all screens at 1366 × 768: login, PIN, cashier with
  and without pictures, the three payment states, sale complete, inventory, edit item, activity, staff,
  settings, first-run.
- [x] Fix whatever the photographs show.
- [x] Photograph the light theme again to prove it was not disturbed.
- [x] Confirm `npm run build` and `cargo check` pass.

**Done when:** a full set of dark and light screenshots is saved in `docs/design/screenshots/`, with no
unreadable text, invisible borders or leftover light patches.
**Needs:** UI-04.

#### UI-06 · Record it and release it      [Claude + Owner · S]

- [x] Add the dark colours and rules to `docs/design/theme.md`.
- [x] Add hands-on cases to `docs/qa/test-cases.md`: switch to dark, restart, sell, pay by GCash, switch back.
- [x] Raise the version and build a new installer.
- [x] Owner tries it at the counter in the store's real lighting, day and evening.

**Done when:** the owner has used dark mode at the counter and says whether it reads well.
**Needs:** UI-05.

---

## Order of work

1. UI-D1 (owner decision), which can be answered at any time before UI-03.
2. UI-01, then UI-02, ending with the dark preview page for approval.
3. UI-03 and UI-04.
4. UI-05, then UI-06.

## Not included

- A different accent colour or a third theme.
- Changing the printed receipt.
- A per-cashier setting that follows a person from PC to PC. That would need to be saved with staff accounts
  and synced; it can be added later if the per-PC setting turns out not to be enough.
