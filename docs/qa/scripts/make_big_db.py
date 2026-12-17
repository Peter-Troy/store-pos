"""Build a scratch database with two years of sales, to time the reports (AN-14).

The point is to find out whether Analytics stays quick once a busy shop has
years of history behind it — before the owner finds out the hard way.

It writes about 150,000 sales across two years on three PCs, with roughly three
lines each, and the stock movements every one of those sales would have made.
That is a far busier shop than this one, on purpose.

It never touches C:\\StorePOS. It writes one file and prints where it is.

Run:   python -I docs/qa/scripts/make_big_db.py
       python -I docs/qa/scripts/make_big_db.py "D:\\scratch\\big.db" 50000

Then time the reports against it:
       cd src-tauri
       STOREPOS_BENCH_DB="<that file>" "$HOME/.cargo/bin/cargo" test --release \\
           analytics_speed -- --ignored --nocapture
"""
import os
import random
import sqlite3
import sys
import tempfile
import uuid
from datetime import datetime, timedelta

HERE = os.path.dirname(os.path.abspath(__file__))
MIGRATIONS = os.path.normpath(os.path.join(HERE, "..", "..", "..", "src-tauri", "migrations"))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(tempfile.gettempdir(), "store-pos-big.db")
TARGET_SALES = int(sys.argv[2]) if len(sys.argv) > 2 else 150_000
DAYS = 730
ITEMS = 400          # a catalogue bigger than this shop's, to stretch the item report
STAFF = 8

random.seed(20261117)  # the same database every time, so timings compare
TODAY = datetime.now()


def nid():
    return str(uuid.uuid4())


if os.path.exists(OUT):
    os.remove(OUT)
con = sqlite3.connect(OUT)
# Bulk loading only. The app never runs with these.
con.execute("PRAGMA journal_mode = OFF")
con.execute("PRAGMA synchronous = OFF")
con.execute("""CREATE TABLE IF NOT EXISTS schema_migrations (
                 name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL)""")
for name in sorted(n for n in os.listdir(MIGRATIONS) if n.endswith(".sql")):
    with open(os.path.join(MIGRATIONS, name), encoding="utf-8") as f:
        con.executescript(f.read())
    con.execute("INSERT OR IGNORE INTO schema_migrations (name, applied_at_utc) VALUES (?, ?)",
                (name, TODAY.strftime("%Y-%m-%dT00:00:00Z")))

store = nid()
con.execute("INSERT INTO stores (id, name) VALUES (?, 'Busy Test Store')", (store,))

devices = []
for n in range(1, 4):
    did = nid()
    con.execute("""INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq,
                                        registered_at_utc) VALUES (?, ?, ?, ?, 1, ?)""",
                (did, store, f"Counter {n}", f"PC{n}", TODAY.strftime("%Y-%m-%dT00:00:00Z")))
    devices.append(did)
con.execute("INSERT OR REPLACE INTO app_settings (key, value) VALUES ('this_device_id', ?)",
            (devices[0],))

FAKE_HASH = "$argon2id$v=19$m=19456,t=2,p=1$QUJDREVGR0hJSktMTU5PUA$" + "x" * 43
users = []
for n in range(STAFF):
    uid = nid()
    con.execute("""INSERT INTO users (id, store_id, username, display_name, role, pin_hash,
                                      active, created_at_utc)
                   VALUES (?, ?, ?, ?, ?, ?, 1, ?)""",
                (uid, store, f"staff{n}", f"Staff {n}", "admin" if n == 0 else "cashier",
                 FAKE_HASH, TODAY.strftime("%Y-%m-%dT00:00:00Z")))
    users.append(uid)

CATEGORIES = ["Drinks", "Noodles", "Snacks", "Canned", "Household", "Toiletries", "Tobacco", ""]
items = []
for n in range(ITEMS):
    iid = nid()
    cost = random.randrange(300, 6_000)
    price = int(cost * random.uniform(1.15, 1.6))
    items.append((iid, price, cost))
    con.execute("""INSERT INTO items (id, store_id, name, barcode, sku, category,
                                      price_centavos, cost_centavos, low_stock_threshold,
                                      archived, version)
                   VALUES (?, ?, ?, ?, NULL, ?, ?, ?, 5, 0, 1)""",
                (iid, store, f"Test item {n:04d}", f"48000{n:08d}",
                 random.choice(CATEGORIES), price, cost))
con.commit()

print(f"Building about {TARGET_SALES:,} sales across {DAYS} days. This takes a minute or two...")

SALES_INSERT = "INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number, created_at_utc, created_at_local, local_date, subtotal_centavos, discount_centavos, total_centavos, payment_method, gcash_reference, amount_received_centavos, change_centavos, status, voided_by, voided_at_utc, void_reason) VALUES (" + ",".join("?" * 19) + ")"

per_day = max(1, TARGET_SALES // DAYS)
sales, lines, moves = [], [], []
seq = [0, 0, 0]
made = 0

for d in range(DAYS, 0, -1):
    when = TODAY - timedelta(days=d)
    date = when.strftime("%Y-%m-%d")
    # Busier at weekends, like a real shop.
    count = int(per_day * (1.4 if when.weekday() >= 5 else 0.9) * random.uniform(0.8, 1.2))
    for _ in range(count):
        sid = nid()
        dev_i = random.randrange(3)
        seq[dev_i] += 1
        hour = random.choices(range(7, 22), weights=[2, 4, 6, 7, 9, 8, 6, 7, 9, 10, 8, 5, 3, 2, 1])[0]
        local = f"{date} {hour:02d}:{random.randrange(60):02d}:00"
        utc = when.strftime("%Y-%m-%dT") + f"{hour:02d}:00:00Z"
        cashier = random.choice(users)
        voided = random.random() < 0.01
        subtotal = 0
        picked = random.sample(items, random.randrange(1, 5))
        for item_id, price, cost in picked:
            qty = random.randrange(1, 4)
            subtotal += price * qty
            lines.append((nid(), sid, item_id, f"Test item", price, cost, qty, price * qty))
            moves.append((nid(), store, item_id, devices[dev_i], -qty, "sale", None, sid,
                          cashier, utc))
            if voided:
                moves.append((nid(), store, item_id, devices[dev_i], qty, "void_reversal", None,
                              sid, cashier, utc))
        discount = random.choice([0, 0, 0, 0, 500, 1_000])
        discount = min(discount, subtotal)
        total = subtotal - discount
        pay = random.choice(["cash", "cash", "cash", "gcash"])
        sales.append((sid, store, devices[dev_i], cashier, f"PC{dev_i + 1}-{seq[dev_i]:06d}",
                      utc, local, date, subtotal, discount, total,
                      pay, ("REF" + sid[:9]) if pay == "gcash" else None,
                      total, 0, "voided" if voided else "completed",
                      users[0] if voided else None, utc if voided else None,
                      "test void" if voided else None))
        made += 1

    if len(sales) > 20_000:
        con.executemany(SALES_INSERT, sales)
        con.executemany("INSERT INTO sale_lines VALUES (?,?,?,?,?,?,?,?)", lines)
        con.executemany("INSERT INTO stock_movements VALUES (?,?,?,?,?,?,?,?,?,?)", moves)
        sales, lines, moves = [], [], []

con.executemany(SALES_INSERT, sales)
con.executemany("INSERT INTO sale_lines VALUES (?,?,?,?,?,?,?,?)", lines)
con.executemany("INSERT INTO stock_movements VALUES (?,?,?,?,?,?,?,?,?,?)", moves)

# Opening stock, big enough that most items stay above zero.
con.executemany("INSERT INTO stock_movements VALUES (?,?,?,?,?,?,?,?,?,?)",
                [(nid(), store, i[0], devices[0], 5_000, "initial", None, None, users[0],
                  (TODAY - timedelta(days=DAYS + 5)).strftime("%Y-%m-%dT00:00:00Z"))
                 for i in items])
for dev_i, did in enumerate(devices):
    con.execute("UPDATE devices SET next_receipt_seq = ? WHERE id = ?", (seq[dev_i] + 1, did))
con.commit()
con.execute("ANALYZE")
con.commit()

counts = {t: con.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
          for t in ["items", "sales", "sale_lines", "stock_movements"]}
con.close()

size_mb = os.path.getsize(OUT) / (1024 * 1024)
print(f"Wrote {OUT}  ({size_mb:.0f} MB)")
print("Records: " + ", ".join(f"{k} {v:,}" for k, v in counts.items()))
print()
print("Now time the reports against it, in a release build:")
print("  cd src-tauri")
print(f'  STOREPOS_BENCH_DB="{OUT}" "$HOME/.cargo/bin/cargo" test --release analytics_speed '
      "-- --ignored --nocapture")
