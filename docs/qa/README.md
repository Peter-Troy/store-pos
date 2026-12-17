# QA (quality checks) for Store POS

This folder is how the app gets checked before the store relies on it: what is tested, how, by whom, and what was found.

| File | What it is |
|---|---|
| [test-cases.md](test-cases.md) | The hands-on checklist. Each row is one thing to try in the app and what should happen. |
| [findings.md](findings.md) | The problem list. Every problem QA finds gets a number, a severity and a status here. |
| [runs/](runs/) | One report per QA round, dated. Shows what was run that day and the results. |
| [scripts/](scripts/) | Automatic checks that can be re-run at any time. |

Testing on three or more PCs at once is planned separately, in [../backlog/step-6-multi-pc-testing.md](../backlog/step-6-multi-pc-testing.md). This folder covers what can be checked on one PC plus the cloud.

## The four kinds of check

| Kind | What it proves | Who runs it | How long |
|---|---|---|---|
| **1. Build checks** | The app's code compiles with no errors, and no passwords are sitting in the project. | Claude | 1 minute |
| **2. Data checks** | The records on this PC add up: totals, change, receipt numbers, stock, PINs, backups. 39 checks. | Claude, or the owner with one command | 5 seconds |
| **3. Cloud checks** | A stranger with a copy of the app cannot read or change anything (13 checks), and the cloud's own rules cannot be broken (13 checks). | Claude for the first set. The owner pastes one file into Supabase for the second. | 1 minute |
| **4. Hands-on checks** | The screens do the right thing when a person uses them. | The owner at the PC | About 1.5 hours for the full list |

Kinds 1 to 3 look at code and data. They cannot see the screen, so they cannot tell whether a button is confusing or a receipt prints crooked. Kind 4 covers that, and only a person at the PC can do it.

## Running the automatic checks

From the project folder:

```
python -I docs/qa/scripts/check_local_data.py
python -I docs/qa/scripts/check_cloud_security.py test
python -I docs/qa/scripts/check_cloud_security.py live
```

- `check_local_data.py` opens the database read-only. It cannot change the store's data and is safe to run while the app is open.
- `check_cloud_security.py` acts as someone with no cloud account. On the live project it only asks read-only questions.
- `check_cloud_rules.sql` is run by the owner: Supabase dashboard, **test** project, **SQL Editor**, paste the whole file, **Run**. It shows a table of PASS, FAIL or SKIP and undoes every attempt it makes.

Each prints one line per check. Any line starting with `FAIL` is a problem and goes into [findings.md](findings.md).

## When to run QA

| When | What to run |
|---|---|
| After every build step, before the owner signs it off | All four kinds |
| Before every release to the pilot PC (Step 5 onwards) | Kinds 1 to 3, plus the hands-on cases marked **Core** |
| After restoring a backup, or after anything odd happens at the store | Kind 2 on that PC |
| Once a week in the first month of live use | Kinds 2 and 3 |

## How a hands-on result is recorded

In [test-cases.md](test-cases.md), fill the **Result** column:

- **Pass**: it did what the row says.
- **Fail**: it did something else. Write what happened, and it becomes a finding.
- **Blocked**: it could not be tried yet (for example, no printer).

## Severity of a finding

| Severity | Meaning | What happens |
|---|---|---|
| **Critical** | A sale can be lost, money can be wrong, or data can leak. | Fixed before anything else. Blocks sign-off. |
| **High** | A feature is broken or unsafe in a situation the store will meet. | Fixed before the step is signed off, or the owner accepts it in writing. |
| **Medium** | Wrong or risky, with a workaround. | Fixed before going live. |
| **Low** | Cosmetic, or only matters in rare cases. | Fixed when convenient. |

## Rules

1. A check counts as passed only when it was seen passing. "It should work" is not a pass.
2. A failed check is never deleted from a report. It is fixed, then run again, and both results stay in the record.
3. Cloud tests that write anything are run against the **test** project only.
4. QA never uses or stores the owner's passwords. Checks that need a signed-in account are done through the app or by the owner in the dashboard.
