"""Prove the data checks can actually fail (QA ticket AN-13).

A check that cannot fail is worse than no check, because it reads as
reassurance. This takes the scratch database from make_tricky_db.py, copies it,
breaks ONE thing in the copy, runs check_local_data.py, and expects a failure.

Run:   python -I docs/qa/scripts/make_tricky_db.py
       python -I docs/qa/scripts/prove_checks_bite.py

What this can and cannot do
---------------------------
The checks compare two records of the same fact and complain when they
disagree. So they catch anything that leaves the data contradicting itself.

They CANNOT catch a single value being quietly wrong when nothing else in the
database records it — an item's cost, a cost snapshot on a sale line, an
opening stock figure. There is nothing to compare those against. No amount of
checking inside the database will find them; only someone comparing the screen
with real receipts and a real shelf will. That is why those cases are listed
below as known blind spots rather than quietly left out.
"""
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile

SRC = os.path.join(tempfile.gettempdir(), "store-pos-tricky.db")
CHECKER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "check_local_data.py")

# Each of these leaves the data contradicting itself, so a check must notice.
MUST_CATCH = [
    ("a sale's total quietly changed",
     "UPDATE sales SET total_centavos = total_centavos + 100 WHERE rowid = "
     "(SELECT MIN(rowid) FROM sales WHERE status = 'completed')"),
    ("a voided sale marked completed",
     "UPDATE sales SET status = 'completed' WHERE rowid = "
     "(SELECT MIN(rowid) FROM sales WHERE status = 'voided')"),
    ("a sale moved to the wrong day",
     "UPDATE sales SET local_date = date(local_date, '-1 day') WHERE rowid = "
     "(SELECT MIN(rowid) FROM sales WHERE status = 'completed')"),
    ("a sale line deleted but the sale left alone",
     "DELETE FROM sale_lines WHERE rowid = (SELECT MIN(rowid) FROM sale_lines)"),
    ("a line's quantity changed without the stock moving",
     "UPDATE sale_lines SET quantity = quantity + 1, "
     "line_total_centavos = price_centavos * (quantity + 1) WHERE rowid = "
     "(SELECT MIN(rowid) FROM sale_lines)"),
    ("the stock movement for a sale deleted",
     "DELETE FROM stock_movements WHERE movement_type = 'sale' AND rowid = "
     "(SELECT MIN(rowid) FROM stock_movements WHERE movement_type = 'sale')"),
    ("a voided sale's stock never put back",
     "DELETE FROM stock_movements WHERE movement_type = 'void_reversal'"),
    ("a discount larger than the sale itself",
     "UPDATE sales SET discount_centavos = subtotal_centavos + 1 WHERE rowid = "
     "(SELECT MIN(rowid) FROM sales WHERE status = 'completed')"),
    ("a sale credited to a staff member who does not exist",
     "UPDATE sales SET cashier_id = 'nobody' WHERE rowid = "
     "(SELECT MIN(rowid) FROM sales WHERE status = 'completed')"),
    ("two sales given the same receipt number",
     "UPDATE sales SET receipt_number = (SELECT receipt_number FROM sales ORDER BY rowid LIMIT 1) "
     "WHERE rowid = (SELECT MAX(rowid) FROM sales)"),
]

# These leave the data perfectly self-consistent and simply wrong. Listed so
# nobody mistakes a clean run for proof that every figure is true.
CANNOT_CATCH = [
    "an item's cost typed in wrongly (nothing else records what it cost)",
    "a cost snapshot on an old sale line altered (the same, for history)",
    "an opening stock figure that was never right (no delivery note in the app)",
    "stock taken off the shelf without being rung up (shrinkage)",
    "a sale made on another PC that has not synced to this one yet",
]

if not os.path.exists(SRC):
    sys.exit("Build the scratch database first: python -I docs/qa/scripts/make_tricky_db.py")

caught, missed = [], []
for label, sql in MUST_CATCH:
    copy = os.path.join(tempfile.gettempdir(), "store-pos-broken.db")
    shutil.copy(SRC, copy)
    con = sqlite3.connect(copy)
    con.execute("PRAGMA foreign_keys = OFF")  # the point is to force a bad state
    con.execute(sql)
    con.commit()
    con.close()
    out = subprocess.run([sys.executable, "-I", CHECKER, "--scratch", copy],
                         capture_output=True, text=True)
    fails = [line.split()[1] for line in out.stdout.splitlines() if line.startswith("FAIL")]
    (caught if fails else missed).append((label, ", ".join(fails) or "NOTHING FAILED"))
    os.remove(copy)

for label, which in caught:
    print(f"caught   {label}\n           by {which}")
for label, which in missed:
    print(f"MISSED   {label}  ->  {which}")
print()
print("Known blind spots - no check inside the database can find these:")
for label in CANNOT_CATCH:
    print(f"  - {label}")
print()
print(f"{len(caught)} of {len(MUST_CATCH)} breakages caught, {len(missed)} missed")
sys.exit(1 if missed else 0)
