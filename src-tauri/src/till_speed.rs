// How fast is the cashier screen once a busy shop has years of history?
//
// The Analytics speed test (commands/analytics.rs, AN-14) proved the REPORTS
// stay quick on two years of selling. This one times the part a customer
// actually waits on: scanning a barcode, typing in the search box, and
// checking out — and then fires a rush-hour burst of sales back to back to
// prove nothing slows down or goes wrong as they pile up.
//
// It calls the REAL code behind the cashier screen's commands
// (`find_item_by_barcode_on`, `list_items_on`, `checkout_on`: each command is a
// one-line hand-over to these), so what it times is what the screen runs.
//
// Ignored by default: it needs the scratch database built by
// `docs/qa/scripts/make_big_db.py`, and it measures time, which is not
// something to check during an ordinary test run on a busy machine.
//
//   cd src-tauri
//   STOREPOS_BENCH_DB="<path>" "$HOME/.cargo/bin/cargo" test --release \
//       till_speed -- --ignored --nocapture
//
// It works on a COPY of that file in the temp folder, so the scratch database
// stays the same between runs and the real shop in C:\StorePOS is never
// touched.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::commands::items::{
    find_item_by_barcode_on as find_item_by_barcode, list_items_on as list_items,
};
use crate::commands::sales::{checkout_on as checkout, CheckoutInput, CheckoutLine};
use crate::Db;
use rusqlite::{params, Connection};

/// How many sales the rush-hour burst rings up, back to back.
const BURST: usize = 1000;

/// The bar every cashier-screen action must clear: a quarter of a second is
/// about where a person starts to notice a wait after pressing a key.
const TARGET: Duration = Duration::from_millis(250);

/// A tiny repeatable random-number source (xorshift64*), so every run rings up
/// the same sales and two runs can be compared fairly.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Middle, 95th-percentile and worst of a set of timings.
struct Spread {
    median: Duration,
    p95: Duration,
    worst: Duration,
}
fn spread(times: &[Duration]) -> Spread {
    let mut t = times.to_vec();
    t.sort();
    Spread {
        median: t[t.len() / 2],
        p95: t[(t.len() * 95 / 100).min(t.len() - 1)],
        worst: t[t.len() - 1],
    }
}
fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}
fn show(name: &str, times: &[Duration]) -> Spread {
    let s = spread(times);
    println!(
        "  {name:<34} middle {:>9}   95% under {:>9}   worst {:>9}   ({} tries)",
        ms(s.median),
        ms(s.p95),
        ms(s.worst),
        times.len()
    );
    s
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Current stock of every item, from the same `item_stock` view the app uses.
fn stock_by_item(conn: &Connection) -> HashMap<String, i64> {
    let mut stmt = conn
        .prepare("SELECT item_id, stock FROM item_stock")
        .unwrap();
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .unwrap()
        .collect::<Result<HashMap<_, _>, _>>()
        .unwrap();
    rows
}

#[test]
#[ignore]
fn till_speed_on_two_years_of_sales() {
    let Ok(source) = std::env::var("STOREPOS_BENCH_DB") else {
        panic!("Set STOREPOS_BENCH_DB to a database built by make_big_db.py");
    };

    // ---- Work on a copy, never the scratch file itself ----------------------
    // Only ever a scratch database: a real or test shop's file would copy
    // its sales and PIN hashes into the temp folder (and maybe without its
    // latest changes, which sit in a separate -wal file while the app runs).
    let src = std::path::Path::new(&source);
    assert!(
        !src.starts_with(crate::mode::root_for(false)) && !src.starts_with(crate::mode::root_for(true)),
        "point STOREPOS_BENCH_DB at a scratch database from make_big_db.py, never a shop's own file"
    );
    let dir = std::env::temp_dir().join("store-pos-till-speed");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store-pos.db");
    std::fs::copy(&source, &path).expect("copy the scratch database");
    assert!(
        !path.starts_with(crate::mode::root_for(false))
            && !path.starts_with(crate::mode::root_for(true)),
        "the speed test must never run inside a shop folder"
    );

    // Opened with the same settings the app opens the shop with
    // (db::open_and_migrate): WAL, foreign keys on, the same read tuning.
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    crate::db::tune_reads(&conn).unwrap();

    // Bring the copy up to this build's schema, as the app would on startup,
    // so newer indexes (e.g. 008's receipt-number index) are there to be
    // timed. Only migrations not yet recorded are run. make_big_db.py has
    // recorded names both with and without ".sql" ("001_init.sql", but
    // "007_analytics_indexes"), so either spelling counts as done.
    for (name, sql) in crate::db::MIGRATIONS {
        let done = conn
            .prepare("SELECT 1 FROM schema_migrations WHERE name IN (?1, ?1 || '.sql')")
            .unwrap()
            .exists([name])
            .unwrap();
        if !done {
            let t = Instant::now();
            conn.execute_batch(sql)
                .unwrap_or_else(|e| panic!("migration {name} failed on the copy: {e}"));
            conn.execute(
                "INSERT INTO schema_migrations (name, applied_at_utc) VALUES (?1, ?2)",
                params![name, crate::util::now_utc()],
            )
            .unwrap();
            println!(
                "Applied migration {name} to the copy in {}",
                ms(t.elapsed())
            );
        }
    }

    // How SQLite plans the two lookups the cashier waits on, on this data.
    let plan = |sql: &str, args: &[&dyn rusqlite::ToSql]| -> String {
        let mut s = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let v = s
            .query_map(args, |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        v.join("\n    ")
    };
    let scan_sql = format!(
        "{} WHERE i.barcode = ?1 AND i.archived = 0",
        crate::commands::items::ITEM_SELECT
    );
    println!("\nPlan, barcode scan:\n    {}", plan(&scan_sql, &[&"x"]));
    println!(
        "Plan, next receipt number:\n    {}",
        plan(
            crate::commands::sales::RECEIPT_FLOOR_INDEXED,
            &[&"x", &"PC1", &"PC1-", &"PC1."]
        )
    );

    // ---- What is in the shop -------------------------------------------------
    let sales_before = count(&conn, "SELECT COUNT(*) FROM sales");
    let lines_before = count(&conn, "SELECT COUNT(*) FROM sale_lines");
    let moves_before = count(&conn, "SELECT COUNT(*) FROM stock_movements");
    let outbox_before = count(&conn, "SELECT COUNT(*) FROM outbox");
    assert_eq!(
        outbox_before, 0,
        "the scratch shop should start with nothing queued"
    );
    let active_items = count(&conn, "SELECT COUNT(*) FROM items WHERE archived = 0") as usize;
    println!(
        "\nScratch shop: {sales_before} sales, {lines_before} sale lines, {moves_before} stock movements\n"
    );

    // Items as (id, barcode, name, price), and the active cashiers.
    let items: Vec<(String, String, String, i64)> = {
        let mut s = conn
            .prepare("SELECT id, barcode, name, price_centavos FROM items WHERE archived = 0 AND barcode IS NOT NULL ORDER BY id")
            .unwrap();
        let v = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        v
    };
    let cashiers: Vec<String> = {
        let mut s = conn
            .prepare("SELECT id FROM users WHERE active = 1 AND role = 'cashier' ORDER BY username")
            .unwrap();
        let v = s
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        v
    };
    assert!(
        items.len() >= 50 && !cashiers.is_empty(),
        "the scratch shop needs items and cashiers"
    );
    let stock_before = stock_by_item(&conn);

    // Wrapped exactly as lib.rs wraps the real connection.
    let db_owned = Db(Mutex::new(conn));
    let db = &db_owned;
    let mut rng = Rng(0x5EED_CAFE_F00D_1234);

    // ---- 1. Scanning a barcode -----------------------------------------------
    println!("Before the burst:");
    let mut scan_times = Vec::new();
    for _ in 0..300 {
        let (id, code, _, _) = &items[rng.below(items.len())];
        let t = Instant::now();
        let found = find_item_by_barcode(db, code.clone()).unwrap();
        scan_times.push(t.elapsed());
        assert_eq!(
            found.map(|i| i.id).as_deref(),
            Some(id.as_str()),
            "a scan must find its item"
        );
    }
    let scan = show("Scan a known barcode", &scan_times);

    let mut unknown_times = Vec::new();
    for n in 0..50 {
        let t = Instant::now();
        let found = find_item_by_barcode(db, format!("NO-SUCH-CODE-{n}")).unwrap();
        unknown_times.push(t.elapsed());
        assert!(found.is_none());
    }
    let unknown = show("Scan an unknown barcode", &unknown_times);

    // ---- 2. Typing in the search box -----------------------------------------
    // One search per keystroke, as the screen does: "", then a growing prefix
    // of real item names, plus a part-word from the middle of a name.
    let mut search_terms: Vec<String> = vec![String::new()];
    for (_, _, name, _) in items.iter().step_by(items.len() / 10) {
        let chars: Vec<char> = name.chars().collect();
        for len in 1..=chars.len().min(6) {
            search_terms.push(chars[..len].iter().collect());
        }
        if chars.len() > 4 {
            search_terms.push(chars[2..5].iter().collect());
        }
    }
    let mut search_times = Vec::new();
    for term in &search_terms {
        let t = Instant::now();
        let rows = list_items(db, Some(term.clone()), None).unwrap();
        search_times.push(t.elapsed());
        if term.is_empty() {
            assert_eq!(
                rows.len(),
                active_items,
                "an empty search lists every active item"
            );
        }
    }
    let search = show("Search box (one keystroke)", &search_times);

    // ---- 3. The rush-hour burst ----------------------------------------------
    let price: HashMap<&str, i64> = items
        .iter()
        .map(|(id, _, _, p)| (id.as_str(), *p))
        .collect();
    let mut sold: HashMap<String, i64> = HashMap::new();
    let mut checkout_times = Vec::new();
    let mut refresh_times = Vec::new();
    let mut receipts = Vec::new();
    let mut lines_rung = 0i64;
    let mut expected_takings = 0i64;

    for n in 0..BURST {
        // 1 to 6 different items, 1 to 3 of each.
        let mut cart: Vec<(String, i64)> = Vec::new();
        for _ in 0..1 + rng.below(6) {
            let id = items[rng.below(items.len())].0.clone();
            if !cart.iter().any(|(c, _)| *c == id) {
                cart.push((id, 1 + rng.below(3) as i64));
            }
        }
        let subtotal: i64 = cart.iter().map(|(id, q)| price[id.as_str()] * q).sum();
        let discount = if rng.below(100) < 7 {
            (1000).min(subtotal)
        } else {
            0
        };
        let total = subtotal - discount;
        let gcash = rng.below(100) < 30;
        let received = if gcash {
            total
        } else {
            (total + 9_999) / 10_000 * 10_000
        }; // next ₱100 up

        let input = CheckoutInput {
            cashier_id: cashiers[n % cashiers.len()].clone(),
            lines: cart
                .iter()
                .map(|(id, q)| CheckoutLine {
                    item_id: id.clone(),
                    quantity: *q,
                })
                .collect(),
            discount_centavos: discount,
            payment_method: if gcash { "gcash" } else { "cash" }.into(),
            gcash_reference: gcash.then(|| format!("{:013}", rng.next() % 10_000_000_000_000)),
            amount_received_centavos: received,
        };

        let t = Instant::now();
        let receipt = checkout(db, input).unwrap_or_else(|e| panic!("sale {n} refused: {e}"));
        checkout_times.push(t.elapsed());

        // What the screen does next: reload the item list (stock changed).
        let t = Instant::now();
        list_items(db, Some(String::new()), None).unwrap();
        refresh_times.push(t.elapsed());

        assert_eq!(
            receipt.total_centavos, total,
            "sale {n}: the total must match the cart"
        );
        assert_eq!(
            receipt.change_centavos,
            received - total,
            "sale {n}: wrong change"
        );
        for (id, q) in &cart {
            *sold.entry(id.clone()).or_default() += q;
        }
        lines_rung += cart.len() as i64;
        expected_takings += total;
        receipts.push(receipt);
    }

    println!("\nThe burst ({BURST} sales back to back):");
    let co = show("Checkout (save the sale)", &checkout_times);
    let rf = show("Reload items after the sale", &refresh_times);
    let wait: Vec<Duration> = checkout_times
        .iter()
        .zip(&refresh_times)
        .map(|(a, b)| *a + *b)
        .collect();
    let total_wait = show("What the cashier waits (both)", &wait);

    let avg = |t: &[Duration]| t.iter().sum::<Duration>() / t.len() as u32;
    let first = avg(&checkout_times[..100]);
    let last = avg(&checkout_times[BURST - 100..]);
    println!(
        "  First 100 checkouts average {}, last 100 average {}",
        ms(first),
        ms(last)
    );

    // Scanning again after the burst, to show it did not slow down.
    let mut scan_after = Vec::new();
    for _ in 0..300 {
        let code = items[rng.below(items.len())].1.clone();
        let t = Instant::now();
        find_item_by_barcode(db, code).unwrap().expect("found");
        scan_after.push(t.elapsed());
    }
    println!("\nAfter the burst:");
    let scan2 = show("Scan a known barcode", &scan_after);

    // ---- 4. Nothing went wrong -----------------------------------------------
    let conn = db.0.lock().unwrap();

    // Every receipt number is new, and they run on without a gap.
    let numbers: HashSet<&str> = receipts.iter().map(|r| r.receipt_number.as_str()).collect();
    assert_eq!(
        numbers.len(),
        BURST,
        "two sales got the same receipt number"
    );
    let seq = |r: &str| r.rsplit('-').next().unwrap().parse::<i64>().unwrap();
    for pair in receipts.windows(2) {
        assert_eq!(
            seq(&pair[1].receipt_number),
            seq(&pair[0].receipt_number) + 1,
            "receipt numbers must run on without a gap"
        );
    }
    let clashes = count(
        &conn,
        "SELECT COUNT(*) FROM (SELECT receipt_number FROM sales GROUP BY device_id, receipt_number HAVING COUNT(*) > 1)",
    );
    assert_eq!(clashes, 0, "a receipt number repeats in the shop");

    // Exactly the rows we rang up, no more and no less.
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM sales"),
        sales_before + BURST as i64
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM sale_lines"),
        lines_before + lines_rung
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM stock_movements"),
        moves_before + lines_rung
    );

    // Every new sale adds up: its lines make the subtotal, minus the discount
    // makes the total, and the takings match what the carts came to.
    let ids: Vec<&str> = receipts.iter().map(|r| r.sale_id.as_str()).collect();
    let mut takings = 0i64;
    for id in &ids {
        let (subtotal, discount, total, lines_sum): (i64, i64, i64, i64) = conn
            .query_row(
                "SELECT s.subtotal_centavos, s.discount_centavos, s.total_centavos,
                        (SELECT SUM(line_total_centavos) FROM sale_lines WHERE sale_id = s.id)
                 FROM sales s WHERE s.id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            lines_sum, subtotal,
            "sale {id}: lines do not add up to the subtotal"
        );
        assert_eq!(
            subtotal - discount,
            total,
            "sale {id}: total is not subtotal minus discount"
        );
        takings += total;
    }
    assert_eq!(takings, expected_takings, "the burst's takings are off");

    // Stock went down by exactly what was sold, item by item.
    let stock_after = stock_by_item(&conn);
    for (id, before) in &stock_before {
        let want = before - sold.get(id).copied().unwrap_or(0);
        assert_eq!(
            stock_after.get(id).copied().unwrap_or(0),
            want,
            "stock of item {id} is off"
        );
    }

    // Every new row is queued for the cloud: each sale, each line, each stock
    // movement, plus this PC's receipt counter (one queue entry, updated).
    let queued = |table: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE table_name = ?1",
            [table],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        queued("sales"),
        BURST as i64,
        "a sale was not queued for the cloud"
    );
    assert_eq!(
        queued("sale_lines"),
        lines_rung,
        "a sale line was not queued"
    );
    assert_eq!(
        queued("stock_movements"),
        lines_rung,
        "a stock movement was not queued"
    );
    assert_eq!(
        queued("devices"),
        1,
        "the receipt counter should be queued once"
    );
    let unqueued = count(
        &conn,
        "SELECT COUNT(*) FROM sales s WHERE s.created_at_utc >= (SELECT MIN(queued_at_utc) FROM outbox)
           AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.table_name = 'sales' AND o.record_id = s.id)",
    );
    assert_eq!(unqueued, 0, "a new sale is missing from the queue");
    drop(conn);

    println!("\nChecks: {BURST} unique receipt numbers with no gaps, every sale adds up,");
    println!("stock fell by exactly what was sold, and every new row is queued for the cloud.");

    // ---- 5. Fast enough? -----------------------------------------------------
    let verdict = |name: &str, s: &Spread| {
        let ok = s.p95 <= TARGET;
        println!(
            "  {:<34} {}  (95% under {}, target {})",
            name,
            if ok { "PASS" } else { "SLOW" },
            ms(s.p95),
            ms(TARGET)
        );
        ok
    };
    println!("\nTarget: 95% of tries under {}:", ms(TARGET));
    let all_ok = [
        verdict("Scan a known barcode", &scan),
        verdict("Scan an unknown barcode", &unknown),
        verdict("Search box", &search),
        verdict("Checkout", &co),
        verdict("Reload items after the sale", &rf),
        verdict("Checkout + reload", &total_wait),
        verdict("Scan after the burst", &scan2),
    ]
    .iter()
    .all(|ok| *ok);

    drop(db_owned);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        all_ok,
        "a cashier-screen action is slower than the target; see the table above"
    );
}
