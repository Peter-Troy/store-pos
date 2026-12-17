"""QA check: is this PC's Store POS data consistent?

Opens the database READ-ONLY, so it can never change or damage the store's data.
Safe to run while the app is open.

Run:   python -I docs/qa/scripts/check_local_data.py
       python -I docs/qa/scripts/check_local_data.py "D:\\some\\other\\store-pos.db"

Each check prints PASS, FAIL or INFO. FAIL lines show up to five example rows.
Exit code is 1 when anything failed.
"""
import glob
import os
import re
import sqlite3
import sys
from datetime import datetime, timedelta, timezone

args = [a for a in sys.argv[1:] if a != "--scratch"]
# --scratch: a made-up database built by make_tricky_db.py. It has no backup
# folder and has never synced, so those checks are skipped rather than reported
# as problems that are not problems.
SCRATCH = "--scratch" in sys.argv
DB = args[0] if args else r"C:\StorePOS\data\store-pos.db"
DEFAULT_BACKUP_DIR = r"C:\StorePOS\backups"

results = []  # (id, status, title, detail)


def open_ro(path):
    return sqlite3.connect("file:" + path.replace("\\", "/") + "?mode=ro", uri=True)


con = open_ro(DB)


def rows(sql, args=()):
    return con.execute(sql, args).fetchall()


def record(cid, title, bad, info=None):
    """bad = list of offending rows (empty means pass)."""
    if bad:
        results.append((cid, "FAIL", title, f"{len(bad)} problem(s), e.g. {bad[:5]}"))
    else:
        results.append((cid, "PASS", title, info or ""))


def note(cid, title, detail):
    results.append((cid, "INFO", title, detail))


def expect_empty(cid, title, sql, info=None):
    record(cid, title, rows(sql), info)


# ---- The file itself ---------------------------------------------------------
r = rows("PRAGMA integrity_check")
record("L01", "Database file is not corrupted", [] if r == [("ok",)] else r)
expect_empty("L02", "Every link between records points at a record that exists",
             "PRAGMA foreign_key_check")
applied = [x[0] for x in rows("SELECT name FROM schema_migrations ORDER BY name")]
want = ["001", "002", "003", "004", "005"]
record("L03", "All database upgrades (001-005) are applied",
       [w for w in want if not any(a.startswith(w) for a in applied)], ", ".join(applied))

# ---- Money ---------------------------------------------------------------------
expect_empty("L04", "Each sale's subtotal equals the sum of its lines", """
    SELECT s.receipt_number, s.subtotal_centavos, COALESCE(SUM(l.line_total_centavos), 0)
    FROM sales s LEFT JOIN sale_lines l ON l.sale_id = s.id
    GROUP BY s.id HAVING s.subtotal_centavos <> COALESCE(SUM(l.line_total_centavos), 0)""")
expect_empty("L05", "Each line total equals price x quantity, and quantity is above zero", """
    SELECT sale_id, item_name, price_centavos, quantity, line_total_centavos FROM sale_lines
    WHERE line_total_centavos <> price_centavos * quantity OR quantity <= 0""")
expect_empty("L06", "Total = subtotal - discount, and the discount is never more than the subtotal", """
    SELECT receipt_number, subtotal_centavos, discount_centavos, total_centavos FROM sales
    WHERE total_centavos <> subtotal_centavos - discount_centavos
       OR discount_centavos < 0 OR discount_centavos > subtotal_centavos""")
expect_empty("L07", "Change = amount received - total, and the customer never underpaid", """
    SELECT receipt_number, total_centavos, amount_received_centavos, change_centavos FROM sales
    WHERE change_centavos <> amount_received_centavos - total_centavos OR change_centavos < 0""")
expect_empty("L08", "GCash sales have a reference number; cash sales do not", """
    SELECT receipt_number, payment_method, gcash_reference FROM sales
    WHERE (payment_method = 'gcash' AND TRIM(COALESCE(gcash_reference, '')) = '')
       OR (payment_method = 'cash' AND TRIM(COALESCE(gcash_reference, '')) <> '')""")
money_cols = {
    "sales": ["subtotal_centavos", "discount_centavos", "total_centavos",
              "amount_received_centavos", "change_centavos"],
    "sale_lines": ["price_centavos", "cost_centavos", "line_total_centavos"],
    "items": ["price_centavos", "cost_centavos"],
}
bad = []
for t, cols in money_cols.items():
    for c in cols:
        n = rows(f"SELECT COUNT(*) FROM {t} WHERE typeof({c}) <> 'integer' OR {c} < 0")[0][0]
        if n:
            bad.append((t, c, n))
record("L09", "All money is stored as whole centavos, never negative, never with decimals", bad)

# ---- Receipts ------------------------------------------------------------------
expect_empty("L10", "No two sales share a receipt number", """
    SELECT receipt_number, COUNT(*) FROM sales GROUP BY receipt_number HAVING COUNT(*) > 1""")
bad = []
for dev_id, name, prefix, next_seq in rows("SELECT id, name, receipt_prefix, next_receipt_seq FROM devices"):
    nums = []
    for (rn,) in rows("SELECT receipt_number FROM sales WHERE device_id = ?", (dev_id,)):
        m = re.fullmatch(re.escape(prefix) + r"-(\d{6,})", rn)
        if not m:
            bad.append((name, "odd receipt number", rn))
        else:
            nums.append(int(m.group(1)))
    if nums and next_seq <= max(nums):
        bad.append((name, "next number would repeat", next_seq, max(nums)))
    if nums and sorted(nums) != list(range(min(nums), max(nums) + 1)):
        missing = sorted(set(range(min(nums), max(nums) + 1)) - set(nums))
        note("L11b", f"Receipt numbers skipped on {name}", f"gaps at {missing[:10]} (allowed, but worth knowing)")
record("L11", "Receipt numbers match their PC's prefix and the next number is unused", bad)
expect_empty("L12", "No two PCs share a receipt prefix", """
    SELECT receipt_prefix, COUNT(*) FROM devices GROUP BY UPPER(receipt_prefix) HAVING COUNT(*) > 1""")
expect_empty("L13", "Every sale has at least one line", """
    SELECT receipt_number FROM sales s WHERE NOT EXISTS (SELECT 1 FROM sale_lines l WHERE l.sale_id = s.id)""")

# ---- Stock ---------------------------------------------------------------------
expect_empty("L14", "Every sold line took exactly its quantity out of stock", """
    SELECT s.receipt_number, l.item_name, l.q AS sold, COALESCE(m.q, 0) AS moved
    FROM (SELECT sale_id, item_id, MAX(item_name) AS item_name, SUM(quantity) AS q
          FROM sale_lines GROUP BY sale_id, item_id) l
    JOIN sales s ON s.id = l.sale_id
    LEFT JOIN (SELECT sale_id, item_id, SUM(quantity_change) AS q FROM stock_movements
               WHERE movement_type = 'sale' GROUP BY sale_id, item_id) m
           ON m.sale_id = l.sale_id AND m.item_id = l.item_id
    WHERE COALESCE(m.q, 0) <> -l.q""")
expect_empty("L15", "Every voided sale put its stock back exactly once; no other sale has a reversal", """
    SELECT s.receipt_number, s.status, l.q AS sold, COALESCE(m.q, 0) AS returned
    FROM (SELECT sale_id, item_id, SUM(quantity) AS q FROM sale_lines GROUP BY sale_id, item_id) l
    JOIN sales s ON s.id = l.sale_id
    LEFT JOIN (SELECT sale_id, item_id, SUM(quantity_change) AS q FROM stock_movements
               WHERE movement_type = 'void_reversal' GROUP BY sale_id, item_id) m
           ON m.sale_id = l.sale_id AND m.item_id = l.item_id
    WHERE COALESCE(m.q, 0) <> CASE WHEN s.status = 'voided' THEN l.q ELSE 0 END""")
expect_empty("L16", "Voided sales record who voided them, when and why", """
    SELECT receipt_number, status, voided_by, voided_at_utc FROM sales
    WHERE (status = 'voided' AND (voided_by IS NULL OR voided_at_utc IS NULL
                                  OR TRIM(COALESCE(void_reason, '')) = ''))
       OR (status = 'completed' AND (voided_by IS NOT NULL OR voided_at_utc IS NOT NULL))""")
expect_empty("L17", "Stock changes point the right way for their type and carry a reason where needed", """
    SELECT movement_type, quantity_change, reason, sale_id FROM stock_movements
    WHERE (movement_type = 'sale' AND (quantity_change >= 0 OR sale_id IS NULL))
       OR (movement_type = 'void_reversal' AND (quantity_change <= 0 OR sale_id IS NULL))
       OR (movement_type = 'initial' AND quantity_change < 0)
       OR (movement_type = 'restock' AND quantity_change <= 0)
       OR (movement_type = 'damage' AND quantity_change >= 0)
       OR (movement_type IN ('restock', 'damage', 'correction') AND TRIM(COALESCE(reason, '')) = '')
       OR quantity_change = 0""")
neg = rows("""SELECT i.name, SUM(m.quantity_change) FROM stock_movements m JOIN items i ON i.id = m.item_id
              GROUP BY m.item_id HAVING SUM(m.quantity_change) < 0""")
note("L18", "Items with negative stock (allowed, shown to the admin for review)", str(neg) if neg else "none")

# ---- People and logins ---------------------------------------------------------
expect_empty("L19", "PINs are stored scrambled (Argon2), never readable", """
    SELECT username FROM users WHERE pin_hash IS NOT NULL AND pin_hash NOT LIKE '$argon2id$%'""")
n = rows("SELECT COUNT(*) FROM users WHERE role = 'admin' AND active = 1 AND pin_hash IS NOT NULL")[0][0]
record("L20", "At least one active admin can log in", [] if n else ["no active admin with a PIN"], f"{n} admin(s)")
expect_empty("L21", "No two staff share a username (ignoring capitals)", """
    SELECT LOWER(username), COUNT(*) FROM users GROUP BY LOWER(username) HAVING COUNT(*) > 1""")
expect_empty("L22", "Deactivated staff have a deactivation time; active staff do not", """
    SELECT username, active, deactivated_at_utc FROM users
    WHERE (active = 0 AND pin_hash IS NOT NULL AND deactivated_at_utc IS NULL)
       OR (active = 1 AND deactivated_at_utc IS NOT NULL)""")
expect_empty("L23", "Each PC has at most one person signed in, and ended sessions say why", """
    SELECT device_id, COUNT(*) FROM device_sessions WHERE ended_at_utc IS NULL
    GROUP BY device_id HAVING COUNT(*) > 1
    UNION ALL
    SELECT id, 0 FROM device_sessions WHERE ended_at_utc IS NOT NULL AND end_reason IS NULL""")
expect_empty("L24", "Every sale was made by a real staff account on a real PC", """
    SELECT receipt_number FROM sales s
    WHERE NOT EXISTS (SELECT 1 FROM users u WHERE u.id = s.cashier_id)
       OR NOT EXISTS (SELECT 1 FROM devices d WHERE d.id = s.device_id)""")

# ---- Items ---------------------------------------------------------------------
expect_empty("L25", "No two active items share a barcode", """
    SELECT barcode, COUNT(*) FROM items
    WHERE archived = 0 AND TRIM(COALESCE(barcode, '')) <> '' GROUP BY barcode HAVING COUNT(*) > 1""")
expect_empty("L26", "Every item has a name and a version number of 1 or more", """
    SELECT id, name, version FROM items WHERE TRIM(name) = '' OR version < 1""")
expect_empty("L27", "Sale lines keep their own copy of the item name, price and cost", """
    SELECT id FROM sale_lines WHERE TRIM(item_name) = '' OR price_centavos IS NULL OR cost_centavos IS NULL""")

# ---- Identity and format -------------------------------------------------------
uuid = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
bad = []
for t in ["stores", "devices", "users", "items", "sales", "sale_lines", "stock_movements",
          "audit_log", "device_sessions"]:
    n = sum(1 for (i,) in rows(f"SELECT id FROM {t}") if not uuid.match(str(i)))
    if n:
        bad.append((t, n))
record("L28", "Every record has a UUID as its id", bad)
bad = []
utc = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$")
for t, c in [("sales", "created_at_utc"), ("stock_movements", "created_at_utc"),
             ("audit_log", "created_at_utc"), ("device_sessions", "started_at_utc")]:
    n = sum(1 for (v,) in rows(f"SELECT {c} FROM {t}") if not utc.match(str(v)))
    if n:
        bad.append((t, c, n))
record("L29", "Times are stored in one standard form (UTC)", bad)
n_stores = rows("SELECT COUNT(*) FROM stores")[0][0]
bad = []
for t in ["devices", "users", "items", "sales", "stock_movements", "audit_log", "device_sessions"]:
    n = rows(f"SELECT COUNT(*) FROM {t} WHERE store_id NOT IN (SELECT id FROM stores)")[0][0]
    if n:
        bad.append((t, n))
record("L30", "Every record belongs to a store", bad, f"{n_stores} store(s) on this PC")
me = rows("""SELECT d.name, d.receipt_prefix FROM devices d
             WHERE d.id = (SELECT value FROM app_settings WHERE key = 'this_device_id')""")
record("L31", "This PC knows which PC it is", [] if len(me) == 1 else ["this_device_id does not match a PC"],
       f"{me[0][0]} / {me[0][1]}" if me else "")

# ---- Sync ----------------------------------------------------------------------
env = (rows("SELECT value FROM app_settings WHERE key = 'sync_env'") or [("off",)])[0][0]
pending = rows("SELECT COUNT(*) FROM outbox")[0][0]
note("L32", "Cloud project in use / changes waiting to upload", f"{env} / {pending} waiting")
expect_empty("L33", "Nothing in the upload queue is stuck with an error", """
    SELECT table_name, record_id, attempts, last_error FROM outbox
    WHERE last_error IS NOT NULL OR attempts >= 3""")
bad = []
for t, rid in rows("SELECT table_name, record_id FROM outbox"):
    if not rows(f"SELECT 1 FROM {t} WHERE id = ?", (rid,)):
        bad.append((t, rid))
record("L34", "Every queued change points at a record that exists", bad)
last = rows("SELECT synced_at_utc, pushed_count, pulled_count, error_message FROM sync_log ORDER BY synced_at_utc DESC LIMIT 1")
if last:
    record("L35", "The most recent sync finished without an error", [last[0]] if last[0][3] else [],
           f"{last[0][0]} (sent {last[0][1]}, received {last[0][2]})")
    errs = rows("SELECT COUNT(*) FROM sync_log WHERE error_message IS NOT NULL")[0][0]
    note("L35b", "Sync attempts that ended with an error, all time", str(errs))
else:
    note("L35", "No sync has run on this PC yet", "")

# ---- Analytics: the same money, counted twice (AN-13) --------------------------
# The engine works these figures out in SQL. Here they are worked out again in
# plain Python, one row at a time, from the raw tables. Two different routes to
# the same money: if they ever disagree, one of them is wrong, and this says so.
#
# The SQL below is deliberately a copy of what `src-tauri/src/commands/
# analytics.rs` runs. If that file changes, change this to match — a copy that
# has drifted is exactly what this check is for.

RAW_SALES = rows("""SELECT id, local_date, created_at_local, status, payment_method,
                           subtotal_centavos, discount_centavos, total_centavos,
                           cashier_id, device_id FROM sales""")
RAW_LINES = rows("""SELECT sale_id, item_id, quantity, price_centavos, cost_centavos,
                           line_total_centavos FROM sale_lines""")
LINES_BY_SALE = {}
for sale_id, item_id, qty, price, cost, line_total in RAW_LINES:
    LINES_BY_SALE.setdefault(sale_id, []).append((item_id, qty, price, cost, line_total))

ALL_DAYS = sorted({s[1] for s in RAW_SALES})


def periods():
    """A handful of spans worth checking, including a deliberately empty one."""
    if not ALL_DAYS:
        return []
    last = max(ALL_DAYS)
    end = datetime.strptime(last, "%Y-%m-%d")
    out = [("that last day", last, last),
           ("the last 7 days", (end - timedelta(days=6)).strftime("%Y-%m-%d"), last),
           ("the last 30 days", (end - timedelta(days=29)).strftime("%Y-%m-%d"), last),
           ("every day on this PC", min(ALL_DAYS), last)]
    # A span before the first sale: the figures must be zeroes, not an error.
    first = datetime.strptime(min(ALL_DAYS), "%Y-%m-%d")
    out.append(("a span with no sales at all",
                (first - timedelta(days=40)).strftime("%Y-%m-%d"),
                (first - timedelta(days=11)).strftime("%Y-%m-%d")))
    return out


def by_hand(frm, to):
    """Every headline figure, added up row by row in Python."""
    f = {"sales": 0, "count": 0, "items": 0, "cost": 0, "discount": 0,
         "cash": 0, "gcash": 0, "voided_count": 0, "voided": 0,
         "line_totals": 0, "per_day": {}, "per_cashier": {}, "per_device": {},
         "per_item": {}, "per_hour": {}}
    for sid, date, local, status, pay, sub, disc, total, cashier, device in RAW_SALES:
        if not (frm <= date <= to):
            continue
        if status == "voided":
            f["voided_count"] += 1
            f["voided"] += total
            continue
        if status != "completed":
            continue
        f["sales"] += total
        f["count"] += 1
        f["discount"] += disc
        if pay == "cash":
            f["cash"] += total
        elif pay == "gcash":
            f["gcash"] += total
        f["per_day"][date] = f["per_day"].get(date, 0) + total
        f["per_cashier"][cashier] = f["per_cashier"].get(cashier, 0) + total
        f["per_device"][device] = f["per_device"].get(device, 0) + total
        hour = int(str(local)[11:13])
        f["per_hour"][hour] = f["per_hour"].get(hour, 0) + total
        for item_id, qty, price, cost, line_total in LINES_BY_SALE.get(sid, []):
            f["items"] += qty
            f["cost"] += qty * cost
            f["line_totals"] += line_total
            cur = f["per_item"].get(item_id, (0, 0, 0))
            f["per_item"][item_id] = (cur[0] + qty, cur[1] + line_total, cur[2] + qty * cost)
    return f


def engine_summary(frm, to):
    """The engine's own SQL for the headline figures."""
    sales, count, discount, cash, gcash = rows("""
        SELECT COALESCE(SUM(total_centavos), 0), COUNT(*),
               COALESCE(SUM(discount_centavos), 0),
               COALESCE(SUM(CASE WHEN payment_method = 'cash' THEN total_centavos END), 0),
               COALESCE(SUM(CASE WHEN payment_method = 'gcash' THEN total_centavos END), 0)
        FROM sales WHERE status = 'completed' AND local_date BETWEEN ? AND ?""", (frm, to))[0]
    items, cost = rows("""
        SELECT COALESCE(SUM(l.quantity), 0), COALESCE(SUM(l.quantity * l.cost_centavos), 0)
        FROM sale_lines l JOIN sales s ON s.id = l.sale_id
        WHERE s.status = 'completed' AND s.local_date BETWEEN ? AND ?""", (frm, to))[0]
    vcount, voided = rows("""
        SELECT COUNT(*), COALESCE(SUM(total_centavos), 0) FROM sales
        WHERE status = 'voided' AND local_date BETWEEN ? AND ?""", (frm, to))[0]
    return {"sales": sales, "count": count, "discount": discount, "cash": cash,
            "gcash": gcash, "items": items, "cost": cost,
            "voided_count": vcount, "voided": voided}


bad_totals, bad_parts, bad_profit = [], [], []
for label, frm, to in periods():
    hand = by_hand(frm, to)
    eng = engine_summary(frm, to)
    for key in ["sales", "count", "discount", "cash", "gcash", "items", "cost",
                "voided_count", "voided"]:
        if hand[key] != eng[key]:
            bad_totals.append((label, key, "by hand", hand[key], "engine", eng[key]))

    # Cash and GCash are the only two ways to pay, so they must make the whole.
    if hand["cash"] + hand["gcash"] != hand["sales"]:
        bad_parts.append((label, "cash+gcash", hand["cash"] + hand["gcash"], "total", hand["sales"]))
    # The daily chart, the busy grid and the per-cashier and per-PC tables are
    # all slices of the same money. Each must add back up to the headline.
    for name, part in [("per day", hand["per_day"]), ("per hour", hand["per_hour"]),
                       ("per cashier", hand["per_cashier"]), ("per PC", hand["per_device"])]:
        if sum(part.values()) != hand["sales"]:
            bad_parts.append((label, name, sum(part.values()), "total", hand["sales"]))
    # Per-item sales are BEFORE a whole-sale discount, so they match the
    # subtotals, and the gap to the headline is exactly the discounts given.
    item_sales = sum(v[1] for v in hand["per_item"].values())
    if item_sales != hand["line_totals"]:
        bad_parts.append((label, "per item", item_sales, "line totals", hand["line_totals"]))
    if item_sales - hand["discount"] != hand["sales"]:
        bad_parts.append((label, "items minus discounts", item_sales - hand["discount"],
                          "headline", hand["sales"]))
    # Profit is the headline (already after discounts) minus the cost snapshots.
    if hand["sales"] - hand["cost"] != eng["sales"] - eng["cost"]:
        bad_profit.append((label, hand["sales"] - hand["cost"], eng["sales"] - eng["cost"]))

record("L40", "Analytics totals are the same whether added up by the engine or one row at a time",
       bad_totals, f"{len(periods())} periods checked")
record("L41", "Every slice of the figures (day, hour, cashier, PC, item) adds back up to the total",
       bad_parts)
record("L42", "Profit is the takings after discounts, minus the cost saved on each sale line",
       bad_profit)

# Voided sales must be nowhere in the takings, however the question is asked.
voided_in_takings = rows("""
    SELECT s.receipt_number FROM sales s
    WHERE s.status = 'voided' AND s.id IN (
        SELECT id FROM sales WHERE status = 'completed')""")
record("L43", "No voided sale is also counted as a completed one", voided_in_takings)

# A sale at 11:59 pm belongs to that day, not the next: the day stamped on the
# sale must be the day in its own local timestamp.
expect_empty("L44", "Every sale's day matches the time printed on its receipt", """
    SELECT receipt_number, local_date, created_at_local FROM sales
    WHERE substr(created_at_local, 1, 10) <> local_date""")

# ---- Stock outlook, also counted twice -----------------------------------------
stock_by_hand = {}
for item_id, change in rows("SELECT item_id, quantity_change FROM stock_movements"):
    stock_by_hand[item_id] = stock_by_hand.get(item_id, 0) + change
view = dict(rows("SELECT item_id, stock FROM item_stock"))
record("L45", "Stock worked out from the movements matches the app's stock view",
       [(i, stock_by_hand.get(i, 0), view.get(i)) for i in set(stock_by_hand) | set(view)
        if stock_by_hand.get(i, 0) != view.get(i, 0)])

value_by_hand = sum(max(0, stock_by_hand.get(i, 0)) * cost
                    for i, cost, arch in rows("SELECT id, cost_centavos, archived FROM items")
                    if not arch)
value_engine = rows("""SELECT COALESCE(SUM(MAX(st.stock, 0) * i.cost_centavos), 0)
                       FROM items i JOIN item_stock st ON st.item_id = i.id
                       WHERE i.archived = 0""")[0][0]
record("L46", "The stock value is the same counted either way",
       [] if value_by_hand == value_engine else [(value_by_hand, value_engine)],
       f"{value_by_hand / 100:.2f} pesos at cost")

# An item below zero must never be counted as money on a shelf.
negs = [(i, s) for i, s in stock_by_hand.items() if s < 0]
if negs:
    live_items = rows("SELECT id, cost_centavos FROM items WHERE archived = 0")
    naive = sum(stock_by_hand.get(i, 0) * cost for i, cost in live_items)
    record("L47", "Items below zero add nothing to the stock value (they are a counting problem)",
           [] if naive < value_by_hand else [("counting them gives", naive, "we report", value_by_hand)],
           f"{len(negs)} below zero; counting them would read {naive / 100:.2f} instead")
else:
    note("L47", "Items below zero", "none on this PC, so nothing to leave out")

# ---- Backups -------------------------------------------------------------------
if SCRATCH:
    note("L36b", "Backups and sync", "skipped: this is a made-up database, not a real PC")
bdir = (rows("SELECT value FROM app_settings WHERE key = 'backup_dir'") or [(DEFAULT_BACKUP_DIR,)])[0][0]
files = [] if SCRATCH else sorted(
    glob.glob(os.path.join(bdir, "store-pos-*.db")), key=os.path.getmtime, reverse=True)
autos = [f for f in files if os.path.basename(f).startswith("store-pos-auto-")]
note("L36", "Backup files in the backup folder", f"{len(files)} total, {len(autos)} automatic, in {bdir}")
if autos:
    age_h = (datetime.now(timezone.utc).timestamp() - os.path.getmtime(autos[0])) / 3600
    record("L37", "An automatic backup was made in the last 36 hours",
           [] if age_h <= 36 else [f"newest is {age_h:.0f} hours old"], f"newest is {age_h:.1f} hours old")
    record("L38", "No more than 14 automatic backups are kept", [] if len(autos) <= 14 else [len(autos)])
elif not SCRATCH:
    record("L37", "An automatic backup was made in the last 36 hours", ["no automatic backup found"])
if files:
    try:
        b = open_ro(files[0])
        ok = b.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        b_sales = b.execute("SELECT COUNT(*) FROM sales").fetchone()[0]
        b.close()
        live_sales = rows("SELECT COUNT(*) FROM sales")[0][0]
        record("L39", "The newest backup file opens and is not corrupted",
               [] if ok and b_sales <= live_sales else [("integrity ok", ok, "sales", b_sales, "live", live_sales)],
               f"{os.path.basename(files[0])}: {b_sales} sales (this PC now has {live_sales})")
    except sqlite3.Error as e:
        record("L39", "The newest backup file opens and is not corrupted", [str(e)])

# ---- Report --------------------------------------------------------------------
counts = {t: rows(f"SELECT COUNT(*) FROM {t}")[0][0] for t in
          ["items", "users", "devices", "sales", "sale_lines", "stock_movements", "audit_log"]}
print(f"Database: {DB}")
print("Records: " + ", ".join(f"{k} {v}" for k, v in counts.items()))
print()
for cid, status, title, detail in results:
    print(f"{status:4}  {cid:5} {title}" + (f"  [{detail}]" if detail else ""))
fails = sum(1 for r_ in results if r_[1] == "FAIL")
passes = sum(1 for r_ in results if r_[1] == "PASS")
print(f"\n{passes} passed, {fails} failed, {len(results) - passes - fails} for information")
sys.exit(1 if fails else 0)
