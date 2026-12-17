# Work plan (backlog)

This folder breaks the remaining build steps into pieces small enough to build, check and tick off one at a time.

| File | Covers | Status |
|---|---|---|
| [step-5-installer-and-updates.md](step-5-installer-and-updates.md) | Step 5: an installer for each store PC, and safe, controlled app updates | In progress. Epic A (the installer) is built; Epics B to E are not started. |
| [step-6-multi-pc-testing.md](step-6-multi-pc-testing.md) | Step 6: testing on 3 or more PCs, the written test matrix, and going live | Not started. Waits for Step 5 sign-off. |
| [ui-dark-mode.md](ui-dark-mode.md) | Dark mode: a choice between the light look and a dark one, per PC | Built in version 0.5.2 (2026-11-15). Awaiting the owner's hands-on test. |
| [analytics.md](analytics.md) | Analytics: sales, profit, best sellers, busy times and stock outlook for any period | Planned. Waits for the owner's go-ahead and three decisions. |

Steps 1 to 4 were built before this folder existed. Their records are the `step-N-notes.md` files one folder up.

## How the work is organized

There are four levels, from biggest to smallest.

| Level | What it is | Example |
|---|---|---|
| **Epic** | A big goal. A step has three to five of them. | "The app updates itself safely" |
| **Story** | One thing a person at the store can do, or rely on, when it is finished. Written from their side. | "As a cashier, I am never interrupted by an update in the middle of a sale." |
| **Ticket** | One piece of work that delivers part of a story. It can be built and checked on its own. | "S5-09: Hold the update prompt while a sale is in progress" |
| **Task** | A single action inside a ticket. Shown as a checkbox. | "Add the check for an empty cart" |

## How to read a ticket

```
### S5-09 · Hold the update prompt while a sale is in progress      [Claude · M]
```

- **S5-09** is the ticket number. `S5` means Step 5, `S6` Step 6, `UI` is look-and-feel work and `AN` is analytics, both outside the numbered steps. Numbers are never reused.
- **Claude** or **Owner** says who does it. "Owner" tickets are decisions or hands-on actions only the owner can do.
- **S / M / L** is the size: small (under an hour), medium (a few hours), large (most of a day or more).
- **Tasks** are the checkboxes. A ticket is finished when every box is ticked.
- **Done when** is the check that proves it works. A ticket is not done until this has been seen working, not just written.
- **Needs** lists tickets that must be finished first.

## Rules for working through it

1. One step at a time. A step is not started until the owner signs off the one before it.
2. Owner decisions come first. Each step file starts with the decisions needed, because some tickets cannot start without them.
3. Every change is tried against the **test** Supabase project before it goes near the live one.
4. When a ticket is finished, its boxes are ticked in the file and its status line is updated. The file is the record.
5. If building a ticket shows the plan was wrong, the ticket is rewritten and the reason is noted under it. Tickets are not silently dropped.
