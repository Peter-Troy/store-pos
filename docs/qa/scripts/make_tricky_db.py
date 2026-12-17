"""Build a scratch Store POS database full of awkward cases (QA ticket AN-13).

Why this exists
---------------
The engine tests prove the analytics arithmetic against data the tests made up.
This builds a whole database instead, using the REAL migration files, and fills
it with every case that has a chance of being counted wrongly:

  * a voided sale                      (must never count as takings)
  * a discounted sale                  (item totals are before it, tiles after)
  * a sale at 11:59 pm                 (must land on that day, not the next)
  * a sale at 12:01 am                 (must land on the new day)
  * an item sold with no cost          (profit looks too high; must be flagged)
  * an item renamed after it sold      (one row, under the new name)
  * an item archived after it sold     (still in the figures for that period)
  * a period with no sales at all      (zeroes, not an error)
  * a deactivated cashier              (still shown for days they sold)
  * a cashier with ONLY a voided sale  (0 completed, not "sold nothing")
  * an item with negative stock        (counting problem, not a reorder)
  * an item that arrived mid-month     (rate over days it existed, not 30)
  * a second PC                        (per-PC figures, sync blind spot)

It never touches C:\\StorePOS. It writes one file and prints where it is.

Run:   python -I docs/qa/scripts/make_tricky_db.py
       python -I docs/qa/scripts/make_tricky_db.py "D:\\somewhere\\tricky.db"

Then:  python -I docs/qa/scripts/check_local_data.py --scratch "<that file>"

The check script works the figures out twice, by two different routes, and
fails if they disagree. This file is what makes that worth running.
"""
import os
import sqlite3
import sys
import tempfile
import uuid
from datetime import datetime, timedelta

HERE = os.path.dirname(os.path.abspath(__file__))
MIGRATIONS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "src-tauri", "migrations"))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(tempfile.gettempdir(), "store-pos-tricky.db")

# Every date is worked out from today, so the file is always "recent" and the
# last-30-days window really covers the sales in it.
TODAY = datetime.now()


def day(n):
    """n days ago, as the shop writes a date."""
    return (TODAY - timedelta(days=n)).strftime("%Y-%m-%d")


def utc(n, hhmmss="12:00:00"):
    """Roughly n days ago in UTC. Only the ordering matters here."""
    return (TODAY - timedelta(days=n)).strftime("%Y-%m-%dT") + hhmmss + "Z"


def nid():
    return str(uuid.uuid4())


# ---- Build an empty database from the real migrations ------------------------
if os.path.exists(OUT):
    os.remove(OUT)
con = sqlite3.connect(OUT)
con.execute("PRAGMA foreign_keys = ON")
# The app creates this itself before running any migration; the .sql files do
# not, so the scratch build has to do the same thing the app does.
con.execute("""CREATE TABLE IF NOT EXISTS schema_migrations (
                 name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL)""")
applied = []
for name in sorted(os.listdir(MIGRATIONS)):
    if not name.endswith(".sql"):
        continue
    with open(os.path.join(MIGRATIONS, name), encoding="utf-8") as f:
        con.executescript(f.read())
    applied.append(name)
if not applied:
    sys.exit(f"No migration files found in {MIGRATIONS}")

# `schema_migrations` is written by the app, not by the migration files.
have = {r[0] for r in con.execute("SELECT name FROM schema_migrations")}
for name in applied:
    if name not in have:
        con.execute("INSERT INTO schema_migrations (name, applied_at_utc) VALUES (?, ?)",
                    (name, utc(60)))

store = nid()
con.execute("INSERT INTO stores (id, name) VALUES (?, 'Tricky Test Store')", (store,))

pc1, pc2 = nid(), nid()
con.execute("""INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq,
                                    registered_at_utc) VALUES (?, ?, 'Counter 1', 'PC1', 500, ?)""",
            (pc1, store, utc(60)))
con.execute("""INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq,
                                    registered_at_utc) VALUES (?, ?, 'Counter 2', 'PC2', 500, ?)""",
            (pc2, store, utc(60)))
con.execute("INSERT OR REPLACE INTO app_settings (key, value) VALUES ('this_device_id', ?)", (pc1,))
con.execute("INSERT OR REPLACE INTO app_settings (key, value) VALUES ('store_name', 'Tricky Test Store')")

# A hash shaped like the real thing, so the "PINs are scrambled" check passes.
FAKE_HASH = "$argon2id$v=19$m=19456,t=2,p=1$QUJDREVGR0hJSktMTU5PUA$" + "x" * 43


def add_user(username, name, role, active=1):
    uid = nid()
    con.execute("""INSERT INTO users (id, store_id, username, display_name, role, pin_hash,
                                      active, created_at_utc, deactivated_at_utc)
                   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)""",
                (uid, store, username, name, role, FAKE_HASH, active, utc(60),
                 utc(3) if not active else None))
    return uid


owner = add_user("owner", "Owner", "admin")
ana = add_user("ana", "Ana Reyes", "cashier")
ben = add_user("ben", "Ben Cruz", "cashier")
gone = add_user("jun", "Jun Dela Cruz", "cashier", active=0)   # deactivated, still sold
onlyvoid = add_user("tess", "Tess Lim", "cashier")             # only a voided sale


def add_item(name, price, cost, category="", barcode=None, archived=0):
    iid = nid()
    con.execute("""INSERT INTO items (id, store_id, name, barcode, sku, category,
                                      price_centavos, cost_centavos, low_stock_threshold,
                                      archived, version)
                   VALUES (?, ?, ?, ?, NULL, ?, ?, ?, 5, ?, 1)""",
                (iid, store, name, barcode, category, price, cost, archived))
    return iid


def stock(item, qty, days_ago, kind="initial", reason=None, sale=None, who=None):
    con.execute("""INSERT INTO stock_movements (id, store_id, item_id, device_id, quantity_change,
                                                movement_type, reason, sale_id, created_by,
                                                created_at_utc)
                   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)""",
                (nid(), store, item, pc1, qty, kind, reason, sale, who or owner, utc(days_ago)))


seq = {pc1: 500, pc2: 500}


def add_sale(cashier, lines, days_ago, time="12:00:00", payment="cash", discount=0,
             voided=False, device=None):
    """lines = [(item_id, qty, price_each, cost_each)]. Money in centavos."""
    device = device or pc1
    sid = nid()
    seq[device] += 1
    prefix = "PC1" if device == pc1 else "PC2"
    subtotal = sum(q * p for _, q, p, _ in lines)
    total = subtotal - discount
    con.execute("""INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number,
                        created_at_utc, created_at_local, local_date,
                        subtotal_centavos, discount_centavos, total_centavos,
                        payment_method, gcash_reference,
                        amount_received_centavos, change_centavos, status,
                        voided_by, voided_at_utc, void_reason)
                   VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?)""",
                (sid, store, device, cashier, f"{prefix}-{seq[device]:06d}",
                 utc(days_ago, time), f"{day(days_ago)} {time}", day(days_ago),
                 subtotal, discount, total, payment,
                 "REF" + sid[:9] if payment == "gcash" else None,
                 total, "voided" if voided else "completed",
                 owner if voided else None,
                 utc(days_ago - 1 if days_ago > 0 else 0) if voided else None,
                 "customer changed their mind" if voided else None))
    for item, qty, price, cost in lines:
        name = con.execute("SELECT name FROM items WHERE id = ?", (item,)).fetchone()[0]
        con.execute("""INSERT INTO sale_lines (id, sale_id, item_id, item_name, price_centavos,
                                               cost_centavos, quantity, line_total_centavos)
                       VALUES (?, ?, ?, ?, ?, ?, ?, ?)""",
                    (nid(), sid, item, name, price, cost, qty, price * qty))
        stock(item, -qty, days_ago, "sale", None, sid, cashier)
        if voided:
            stock(item, qty, days_ago, "void_reversal", None, sid, owner)
    return sid


# ---- The items ---------------------------------------------------------------
coke = add_item("Coke Sakto 200ml", 2_000, 1_200, "Drinks", "4801234567890")
noodles = add_item("Lucky Me Pancit Canton", 1_500, 1_100, "Noodles", "4801234567891")
nocost = add_item("Nescafe 3-in-1", 1_200, 0, "Drinks", "4801234567892")      # no cost entered
uncat = add_item("Plastic bag", 100, 50, "", "4801234567893")                 # no category
renamed = add_item("Coke 1.5L (new name)", 7_500, 5_800, "Drinks", "4801234567894")
archived = add_item("Old stock biscuit", 2_500, 1_900, "Snacks", None, archived=1)
dusty = add_item("Alaska Evap 370ml", 5_200, 3_800, "Canned", "4801234567895")  # never sells
fresh = add_item("Zesto Orange 200ml", 1_000, 800, "Drinks", "4801234567896")   # arrived recently
oversold = add_item("Chippy 27g", 1_400, 1_100, "Snacks", "4801234567897")      # goes negative

# Opening stock, long before the 30-day window, except where the point is that
# the item is new.
for item, qty in [(coke, 300), (noodles, 300), (nocost, 200), (uncat, 500),
                  (renamed, 60), (archived, 40), (dusty, 36), (oversold, 10)]:
    stock(item, qty, 45)
stock(fresh, 60, 5)          # arrived 5 days ago: rate must divide by 5, not 30
stock(coke, 100, 12, "restock", "weekly delivery")
stock(oversold, -2, 20, "damage", "crushed box")

# ---- The sales ---------------------------------------------------------------
# A normal spread over the last 30 days, on both PCs, with both payment methods.
for n in range(1, 29):
    add_sale(ana, [(coke, 2, 2_000, 1_200), (noodles, 1, 1_500, 1_100)], n, "10:15:00")
    add_sale(ben, [(nocost, 1, 1_200, 0)], n, "16:40:00", payment="gcash")
    if n % 3 == 0:
        add_sale(ana, [(uncat, 3, 100, 50)], n, "09:05:00", device=pc2)
    if n % 7 == 0:
        add_sale(gone, [(renamed, 1, 7_500, 5_800)], n, "14:00:00")

# The awkward ones.
add_sale(ana, [(coke, 5, 2_000, 1_200)], 4, "23:59:00")              # last minute of the day
add_sale(ben, [(noodles, 2, 1_500, 1_100)], 3, "00:01:00")           # first minute of the day
add_sale(ana, [(coke, 10, 2_000, 1_200)], 6, "11:00:00", discount=3_000)   # whole-sale discount
add_sale(ben, [(coke, 3, 2_000, 1_200)], 5, "13:00:00", voided=True)       # voided
add_sale(onlyvoid, [(noodles, 1, 1_500, 1_100)], 2, "15:00:00", voided=True)  # ONLY a void
add_sale(ana, [(archived, 2, 2_500, 1_900)], 9, "10:00:00")          # item later archived
add_sale(ana, [(fresh, 10, 1_000, 800)], 4, "17:00:00")              # new item, selling fast
add_sale(ana, [(fresh, 10, 1_000, 800)], 3, "17:00:00")
add_sale(ana, [(fresh, 10, 1_000, 800)], 2, "17:00:00")
add_sale(ben, [(oversold, 9, 1_400, 1_100)], 8, "12:30:00")          # drives stock below zero
add_sale(ben, [(oversold, 4, 1_400, 1_100)], 7, "12:30:00")

# An item renamed AFTER it sold: the sale lines keep the old name, the item row
# has the new one, and the figures must show one row under the new name.
con.execute("UPDATE sale_lines SET item_name = 'Coke 1.5L (old name)' WHERE item_id = ?", (renamed,))

# A quiet stretch: nothing at all between 35 and 60 days ago, so "last month"
# on an old period has to come back as zeroes rather than an error.

# Leave each PC's next receipt number past the ones already used, exactly as
# the app would: otherwise the file describes a PC that is about to repeat a
# receipt number, and the checker is right to complain about it.
for dev, n in seq.items():
    con.execute("UPDATE devices SET next_receipt_seq = ? WHERE id = ?", (n + 1, dev))

con.commit()

counts = {t: con.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
          for t in ["items", "users", "devices", "sales", "sale_lines", "stock_movements"]}
neg = con.execute("""SELECT i.name, SUM(m.quantity_change) FROM items i
                     JOIN stock_movements m ON m.item_id = i.id
                     GROUP BY i.id HAVING SUM(m.quantity_change) < 0""").fetchall()
con.close()

print(f"Wrote {OUT}")
print("Records: " + ", ".join(f"{k} {v}" for k, v in counts.items()))
print("Items below zero on purpose: " + (", ".join(f"{n} ({q})" for n, q in neg) or "none"))
print()
print("Now check it, two ways, and compare:")
print(f'  python -I docs/qa/scripts/check_local_data.py --scratch "{OUT}"')
