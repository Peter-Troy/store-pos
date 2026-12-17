// The heart of the till: checkout, voids, recent sales, and the daily
// overview. Checkout is one database transaction: the sale, its lines,
// the stock movements and the outbox notes all land together or not at all.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{
    log_action, require_active_user, require_admin, store_and_device, verify_admin_pin,
};
use crate::db::THIS_DEVICE;
use crate::sync::enqueue;
use crate::util::{new_id, now_local, now_utc, today_local};
use crate::Db;

#[derive(Deserialize)]
pub struct CheckoutLine {
    pub item_id: String,
    pub quantity: i64,
}

#[derive(Deserialize)]
pub struct CheckoutInput {
    pub cashier_id: String,
    pub lines: Vec<CheckoutLine>,
    pub discount_centavos: i64,
    pub payment_method: String, // 'cash' | 'gcash'
    pub gcash_reference: Option<String>,
    pub amount_received_centavos: i64,
}

#[derive(Serialize, Clone)]
pub struct ReceiptLine {
    pub item_name: String,
    pub quantity: i64,
    pub price_centavos: i64,
    pub line_total_centavos: i64,
}

/// Everything the receipt (and the checkout summary modal) needs.
#[derive(Serialize, Clone)]
pub struct Receipt {
    pub sale_id: String,
    pub store_name: String,
    pub receipt_number: String,
    pub created_at_local: String,
    pub cashier_name: String,
    pub lines: Vec<ReceiptLine>,
    pub subtotal_centavos: i64,
    pub discount_centavos: i64,
    pub total_centavos: i64,
    pub payment_method: String,
    pub gcash_reference: Option<String>,
    pub amount_received_centavos: i64,
    pub change_centavos: i64,
    pub voided: bool,
}

// ---- The next receipt number -------------------------------------------------
//
// THE RULE (unchanged since it was first written): this PC's stored counter,
// but never below one past the highest receipt this PC has already issued
// under its CURRENT prefix. In SQL, the rule has always been:
//
//   MAX(next_receipt_seq, COALESCE(
//     (SELECT MAX(CAST(substr(receipt_number, length(prefix) + 2) AS INTEGER)) + 1
//        FROM sales WHERE device_id = <this PC> AND receipt_number LIKE prefix || '-%'),
//     1))
//
// Written that way it reads every past sale of this PC on every checkout, which
// grows slower forever. The index from migration 008 (idx_sales_device_receipt)
// stores each receipt number split into a front -- the number with its trailing
// digits trimmed off, "PC1-000458" -> "PC1-", ignoring upper/lower case -- and a
// back, those digits as a number (458). The fast road below asks that index the
// same question and gets the same answer. Why it is the same answer, for any
// prefix P without the LIKE wildcards _ and %:
//
// * Every receipt the old rule looks at starts with P (any case), then '-'.
//   Trimming trailing digits never cuts into that '-', so its front also
//   starts with P then '-', and sits in the index between "P-" and "P." ('.'
//   is the character right after '-'), comparing without case as LIKE does.
// * Part 1, front exactly "P-": everything after the '-' is digits, so the
//   indexed number is the very same substr(...) the old rule CASTs. The
//   biggest one is the last index entry in that stretch: one jump.
// * Part 2, a longer front ("P-12-3", "P-00012a", an old prefix "P-1"
//   that starts like the new one "P"): weighed one by one with the old
//   rule's own expression. A normal shop has none of these, so this costs
//   one index jump that finds nothing.
// * The old LIKE test stays on both parts, so no receipt the old rule would
//   skip can ever count.
//
// A prefix containing _ or % (allowed: Settings only checks the length) makes
// LIKE match more loosely than "starts with", so it takes the old road as is.
// Both roads are compared against each other on awkward cases by the test
// next_receipt_seq_matches_the_old_rule_on_awkward_receipt_numbers.

/// The old rule's search, word for word, for prefixes the fast road cannot
/// take. ?1 = this PC's device id, ?2 = its prefix. NULL when nothing matches.
const RECEIPT_FLOOR_ANY_PREFIX: &str =
    "SELECT MAX(CAST(substr(receipt_number, length(?2) + 2) AS INTEGER)) + 1
       FROM sales
      WHERE device_id = ?1 AND receipt_number LIKE ?2 || '-%'";

/// The same search through idx_sales_device_receipt. ?1 = device id, ?2 =
/// prefix, ?3 = prefix || '-', ?4 = prefix || '.'. The two index expressions
/// must be written exactly as in migration 008, or SQLite will not use it.
pub(crate) const RECEIPT_FLOOR_INDEXED: &str =
    "SELECT MAX(v) + 1 FROM (
       SELECT v FROM (
         SELECT CAST(substr(receipt_number, length(rtrim(receipt_number, '0123456789')) + 1) AS INTEGER) AS v
           FROM sales
          WHERE device_id = ?1
            AND rtrim(receipt_number, '0123456789') COLLATE NOCASE = ?3
            AND receipt_number LIKE ?2 || '-%'
          ORDER BY CAST(substr(receipt_number, length(rtrim(receipt_number, '0123456789')) + 1) AS INTEGER) DESC
          LIMIT 1)
       UNION ALL
       SELECT CAST(substr(receipt_number, length(?2) + 2) AS INTEGER)
         FROM sales
        WHERE device_id = ?1
          AND rtrim(receipt_number, '0123456789') COLLATE NOCASE > ?3
          AND rtrim(receipt_number, '0123456789') COLLATE NOCASE < ?4
          AND receipt_number LIKE ?2 || '-%')";

/// This PC's (device id, receipt prefix, next receipt sequence number), by the
/// rule above. The ONE place that rule lives: checkout uses it inside its own
/// transaction (pass the transaction), and backup.rs uses it to see how far a
/// database had got before a restore.
pub(crate) fn next_receipt_seq(conn: &Connection) -> rusqlite::Result<(String, String, i64)> {
    let (device_id, prefix, stored): (String, String, i64) = conn.query_row(
        &format!(
            "SELECT id, receipt_prefix, next_receipt_seq FROM devices WHERE id = {THIS_DEVICE}"
        ),
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let past_highest: Option<i64> = if prefix.contains(['_', '%']) {
        conn.query_row(RECEIPT_FLOOR_ANY_PREFIX, params![device_id, prefix], |r| {
            r.get(0)
        })?
    } else {
        conn.query_row(
            RECEIPT_FLOOR_INDEXED,
            params![
                device_id,
                prefix,
                format!("{prefix}-"),
                format!("{prefix}.")
            ],
            |r| r.get(0),
        )?
    };
    let seq = stored.max(past_highest.unwrap_or(1));
    Ok((device_id, prefix, seq))
}

#[tauri::command]
pub fn checkout(db: State<Db>, input: CheckoutInput) -> CmdResult<Receipt> {
    checkout_on(db.inner(), input)
}

/// Most pieces of one item on one sale line (finding F7-12). The screen stops
/// at the same number.
pub(crate) const MAX_LINE_QUANTITY: i64 = crate::limits::MAX_LINE_QUANTITY;
/// Most cash a sale can record as received, and most one sale can be:
/// ₱1,000,000 (finding F7-12). The same limit as one price (limits.rs).
pub(crate) const MAX_AMOUNT_RECEIVED_CENTAVOS: i64 = crate::limits::MAX_MONEY_CENTAVOS;
const TOO_LARGE: &str = "This sale is too large to add up. Check the quantities.";

/// The whole checkout. The command above only hands it the database; this
/// split exists so tests can run the real checkout directly (src/till_speed.rs).
/// Every refusal returns before the transaction commits, and dropping the
/// unfinished transaction rolls it back, so a refused sale writes nothing.
pub(crate) fn checkout_on(db: &Db, input: CheckoutInput) -> CmdResult<Receipt> {
    if input.lines.is_empty() {
        return Err("The cart is empty.".into());
    }
    if !["cash", "gcash"].contains(&input.payment_method.as_str()) {
        return Err("Unknown payment method.".into());
    }
    let gcash_ref = input
        .gcash_reference
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if input.payment_method == "gcash" && gcash_ref.is_none() {
        return Err("Please type the GCash reference number.".into());
    }
    if input.discount_centavos < 0 {
        return Err("The discount cannot be negative.".into());
    }
    // Safety limits (finding F7-12). Normal selling never comes near them; they
    // stop a mistyped or broken number from becoming a sale.
    if input.amount_received_centavos < 0 {
        return Err("The amount received cannot be negative.".into());
    }

    let mut guard = db.0.lock().unwrap();
    let tx = guard.transaction().map_err(friendly("Checkout failed"))?;

    let (store_id, store_name): (String, String) = tx
        .query_row("SELECT id, name FROM stores LIMIT 1", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(friendly("Checkout failed"))?;
    // The receipt counter, but never below the highest number this PC has
    // already used: after restoring an older backup the stored counter can
    // lag behind, and a receipt number must never repeat.
    let (device_id, prefix, seq) = next_receipt_seq(&tx).map_err(friendly("Checkout failed"))?;
    // The cashier must still be a real, active account. An account
    // deactivated mid-shift cannot keep ringing up sales.
    let cashier_name = require_active_user(&tx, &input.cashier_id)?.display_name;

    // Snapshot each item's name/price/cost NOW: later price edits must never
    // change what an old receipt says.
    let mut lines: Vec<(String, ReceiptLine, i64)> = Vec::new(); // (item_id, line, cost)
    let mut subtotal: i64 = 0;
    for l in &input.lines {
        if l.quantity <= 0 {
            return Err("Line quantities must be at least 1.".into());
        }
        if l.quantity > MAX_LINE_QUANTITY {
            return Err("One line can have at most 9,999 of an item. Check the quantity.".into());
        }
        let (name, price, cost): (String, i64, i64) = tx
            .query_row(
                "SELECT name, price_centavos, cost_centavos FROM items WHERE id = ?1",
                params![l.item_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| "An item in the cart no longer exists.".to_string())?;
        // Checked: a release build would otherwise wrap silently past the
        // largest number and charge a nonsense amount.
        let line_total = price.checked_mul(l.quantity).ok_or(TOO_LARGE)?;
        subtotal = subtotal.checked_add(line_total).ok_or(TOO_LARGE)?;
        lines.push((
            l.item_id.clone(),
            ReceiptLine {
                item_name: name,
                quantity: l.quantity,
                price_centavos: price,
                line_total_centavos: line_total,
            },
            cost,
        ));
    }

    if input.discount_centavos > subtotal {
        return Err("The discount is larger than the subtotal.".into());
    }
    let total = subtotal - input.discount_centavos;
    // The sale itself first, so a GCash sale (where the screen sends the total
    // as the amount received) gets the message that fits it.
    if total > MAX_AMOUNT_RECEIVED_CENTAVOS {
        return Err("One sale can be at most ₱1,000,000. Split it into smaller sales.".into());
    }
    if input.amount_received_centavos > MAX_AMOUNT_RECEIVED_CENTAVOS {
        return Err("The amount received is more than ₱1,000,000. Check the number typed.".into());
    }
    if input.amount_received_centavos < total {
        return Err("Amount received is less than the total.".into());
    }
    let change = input.amount_received_centavos - total;

    // Receipt number: per-PC prefix + sequence, so two offline tills can
    // never clash. "PC1-000458".
    let receipt_number = format!("{}-{:06}", prefix, seq);
    tx.execute(
        "UPDATE devices SET next_receipt_seq = ?1 WHERE id = ?2",
        params![seq + 1, device_id],
    )
    .map_err(friendly("Checkout failed"))?;

    let sale_id = new_id();
    let created_local = now_local();
    tx.execute(
        "INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number,
           created_at_utc, created_at_local, local_date, subtotal_centavos,
           discount_centavos, total_centavos, payment_method, gcash_reference,
           amount_received_centavos, change_centavos)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
        params![
            sale_id,
            store_id,
            device_id,
            input.cashier_id,
            receipt_number,
            now_utc(),
            created_local,
            today_local(),
            subtotal,
            input.discount_centavos,
            total,
            input.payment_method,
            gcash_ref,
            input.amount_received_centavos,
            change
        ],
    )
    .map_err(friendly("Checkout failed"))?;
    // Queued in the same transaction as the sale: saved together or not at all.
    enqueue(&tx, "sales", &sale_id)?;
    enqueue(&tx, "devices", &device_id)?; // the receipt counter moved

    for (item_id, line, cost) in &lines {
        let line_id = new_id();
        tx.execute(
            "INSERT INTO sale_lines (id, sale_id, item_id, item_name,
               price_centavos, cost_centavos, quantity, line_total_centavos)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                line_id,
                sale_id,
                item_id,
                line.item_name,
                line.price_centavos,
                cost,
                line.quantity,
                line.line_total_centavos
            ],
        )
        .map_err(friendly("Checkout failed"))?;
        enqueue(&tx, "sale_lines", &line_id)?;

        // The stock deduction: an append-only event tied to this sale.
        let movement_id = new_id();
        tx.execute(
            "INSERT INTO stock_movements (id, store_id, item_id, device_id,
               quantity_change, movement_type, sale_id, created_by, created_at_utc)
             VALUES (?1,?2,?3,?4,?5,'sale',?6,?7,?8)",
            params![
                movement_id,
                store_id,
                item_id,
                device_id,
                -line.quantity,
                sale_id,
                input.cashier_id,
                now_utc()
            ],
        )
        .map_err(friendly("Checkout failed"))?;
        enqueue(&tx, "stock_movements", &movement_id)?;
    }

    tx.commit().map_err(friendly("Checkout failed"))?;

    Ok(Receipt {
        sale_id,
        store_name,
        receipt_number,
        created_at_local: created_local,
        cashier_name,
        lines: lines.into_iter().map(|(_, l, _)| l).collect(),
        subtotal_centavos: subtotal,
        discount_centavos: input.discount_centavos,
        total_centavos: total,
        payment_method: input.payment_method,
        gcash_reference: gcash_ref.map(str::to_string),
        amount_received_centavos: input.amount_received_centavos,
        change_centavos: change,
        voided: false,
    })
}

#[derive(Serialize)]
pub struct SaleSummary {
    pub sale_id: String,
    pub receipt_number: String,
    pub created_at_local: String,
    pub cashier_name: String,
    pub total_centavos: i64,
    pub payment_method: String,
    pub status: String,
}

#[tauri::command]
pub fn list_recent_sales(
    db: State<Db>,
    actor_id: String,
    limit: Option<i64>,
) -> CmdResult<Vec<SaleSummary>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let mut stmt = conn
        .prepare(
            "SELECT s.id, s.receipt_number, s.created_at_local, u.display_name,
                    s.total_centavos, s.payment_method, s.status
             FROM sales s JOIN users u ON u.id = s.cashier_id
             ORDER BY s.created_at_utc DESC LIMIT ?1",
        )
        .map_err(friendly("Could not load sales"))?;
    let rows = stmt
        .query_map(params![limit.unwrap_or(50)], |r| {
            Ok(SaleSummary {
                sale_id: r.get(0)?,
                receipt_number: r.get(1)?,
                created_at_local: r.get(2)?,
                cashier_name: r.get(3)?,
                total_centavos: r.get(4)?,
                payment_method: r.get(5)?,
                status: r.get(6)?,
            })
        })
        .map_err(friendly("Could not load sales"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load sales"))?;
    Ok(rows)
}

/// Void a sale: flip its status and append reversing stock movements.
/// The original sale is never edited or deleted — the history shows both.
///
/// Requires an admin to type their own PIN on this PC, as the brief sets out.
/// Works offline: the PIN is checked against this PC's own database.
/// Async because checking an Argon2 PIN is deliberately slow.
#[tauri::command]
pub async fn void_sale(
    db: State<'_, Db>,
    sale_id: String,
    admin_id: String,
    admin_pin: String,
    reason: String,
) -> CmdResult<()> {
    if reason.trim().is_empty() {
        return Err("Please give a reason for the void.".into());
    }
    let mut guard = db.0.lock().unwrap();

    // Role AND PIN: being logged in as an admin is not enough, the admin must
    // be standing here right now. Checked BEFORE the void's transaction opens,
    // because a wrong guess updates the lockout counters — and those writes
    // must survive even though the void itself never happens.
    verify_admin_pin(&guard, &admin_id, &admin_pin)?;

    let tx = guard.transaction().map_err(friendly("Void failed"))?;

    let status: String = tx
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            params![sale_id],
            |r| r.get(0),
        )
        .map_err(|_| "Sale not found.".to_string())?;
    if status == "voided" {
        return Err("This sale is already voided.".into());
    }

    tx.execute(
        "UPDATE sales SET status='voided', voided_by=?1, voided_at_utc=?2, void_reason=?3 WHERE id=?4",
        params![admin_id, now_utc(), reason.trim(), sale_id],
    )
    .map_err(friendly("Void failed"))?;

    let (store_id, device_id) = store_and_device(&tx)?;

    // Reversing movements: put back exactly what each line took out.
    {
        let mut stmt = tx
            .prepare("SELECT item_id, quantity FROM sale_lines WHERE sale_id = ?1")
            .map_err(friendly("Void failed"))?;
        let line_rows = stmt
            .query_map(params![sale_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })
            .map_err(friendly("Void failed"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(friendly("Void failed"))?;
        for (item_id, qty) in line_rows {
            let movement_id = new_id();
            tx.execute(
                "INSERT INTO stock_movements (id, store_id, item_id, device_id,
                   quantity_change, movement_type, reason, sale_id, created_by, created_at_utc)
                 VALUES (?1,?2,?3,?4,?5,'void_reversal',?6,?7,?8,?9)",
                params![
                    movement_id,
                    store_id,
                    item_id,
                    device_id,
                    qty,
                    reason.trim(),
                    sale_id,
                    admin_id,
                    now_utc()
                ],
            )
            .map_err(friendly("Void failed"))?;
            enqueue(&tx, "stock_movements", &movement_id)?;
        }
    }

    log_action(
        &tx,
        Some(&admin_id),
        "void_sale",
        &serde_json::json!({ "sale_id": sale_id, "reason": reason.trim() }),
    )?;

    enqueue(&tx, "sales", &sale_id)?;
    tx.commit().map_err(friendly("Void failed"))?;
    Ok(())
}

/// Rebuild a full Receipt for an existing sale (used by reprint/preview).
pub fn load_receipt(conn: &Connection, sale_id: &str) -> Result<Receipt, String> {
    let r = conn
        .query_row(
            "SELECT s.receipt_number, s.created_at_local, u.display_name,
                    s.subtotal_centavos, s.discount_centavos, s.total_centavos,
                    s.payment_method, s.gcash_reference, s.amount_received_centavos,
                    s.change_centavos, st.name, s.status
             FROM sales s JOIN users u ON u.id = s.cashier_id
             JOIN stores st ON st.id = s.store_id
             WHERE s.id = ?1",
            params![sale_id],
            |row| {
                Ok(Receipt {
                    sale_id: sale_id.to_string(),
                    receipt_number: row.get(0)?,
                    created_at_local: row.get(1)?,
                    cashier_name: row.get(2)?,
                    subtotal_centavos: row.get(3)?,
                    discount_centavos: row.get(4)?,
                    total_centavos: row.get(5)?,
                    payment_method: row.get(6)?,
                    gcash_reference: row.get(7)?,
                    amount_received_centavos: row.get(8)?,
                    change_centavos: row.get(9)?,
                    store_name: row.get(10)?,
                    voided: row.get::<_, String>(11)? == "voided",
                    lines: Vec::new(),
                })
            },
        )
        .map_err(|_| "Sale not found.".to_string())?;

    let mut stmt = conn
        .prepare(
            "SELECT item_name, quantity, price_centavos, line_total_centavos
             FROM sale_lines WHERE sale_id = ?1",
        )
        .map_err(|e| e.to_string())?;
    let lines = stmt
        .query_map(params![sale_id], |row| {
            Ok(ReceiptLine {
                item_name: row.get(0)?,
                quantity: row.get(1)?,
                price_centavos: row.get(2)?,
                line_total_centavos: row.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;

    Ok(Receipt { lines, ..r })
}

#[cfg(test)]
mod receipt_seq_tests {
    // next_receipt_seq must give exactly the answer the old one-query rule
    // gave, in every case, including receipt numbers no normal till prints.
    // OLD_RULE below is that query, copied word for word from before the
    // speed-up (checkout_on and backup::highest_receipt_seq both used it).

    use super::*;
    use crate::testing::TestDb;

    const OLD_RULE: &str = "SELECT MAX(d.next_receipt_seq, COALESCE((
                              SELECT MAX(CAST(substr(s.receipt_number, length(d.receipt_prefix) + 2) AS INTEGER)) + 1
                              FROM sales s
                              WHERE s.device_id = d.id AND s.receipt_number LIKE d.receipt_prefix || '-%'
                            ), 1))
                            FROM devices d WHERE d.id = (SELECT value FROM app_settings WHERE key = 'this_device_id')";

    fn old_rule(db: &TestDb) -> Option<i64> {
        db.conn.query_row(OLD_RULE, [], |r| r.get(0)).ok()
    }
    fn new_rule(db: &TestDb) -> Option<i64> {
        next_receipt_seq(&db.conn).ok().map(|(_, _, seq)| seq)
    }

    fn issue(db: &TestDb, device_id: &str, cashier_id: &str, receipt_number: &str) {
        db.conn
            .execute(
                "INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number,
                        created_at_utc, created_at_local, local_date,
                        subtotal_centavos, discount_centavos, total_centavos,
                        payment_method, amount_received_centavos, change_centavos, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '2026-11-15 12:00:00', '2026-11-15',
                         10000, 0, 10000, 'cash', 10000, 0, 'completed')",
                params![
                    new_id(),
                    db.store_id,
                    device_id,
                    cashier_id,
                    receipt_number,
                    now_utc()
                ],
            )
            .expect("insert sale");
    }

    fn set_device(db: &TestDb, prefix: &str, counter: i64) {
        db.conn
            .execute(
                "UPDATE devices SET receipt_prefix = ?1, next_receipt_seq = ?2 WHERE id = ?3",
                params![prefix, counter, db.device_id],
            )
            .expect("set prefix and counter");
    }

    fn add_other_device(db: &TestDb) -> String {
        let id = new_id();
        db.conn
            .execute(
                "INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq, registered_at_utc)
                 VALUES (?1, ?2, 'Counter 2', 'PC2', 1, ?3)",
                params![id, db.store_id, now_utc()],
            )
            .expect("insert other device");
        id
    }

    /// Small repeatable random numbers (xorshift), so a failure can be rerun.
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    /// The cases the owner's tills will actually meet, spelled out.
    #[test]
    fn next_receipt_seq_handles_the_everyday_cases() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");

        // No sales yet: the counter.
        set_device(&db, "PC1", 1);
        assert_eq!(new_rule(&db), Some(1));
        set_device(&db, "PC1", 460);
        assert_eq!(new_rule(&db), Some(460));

        // Counter behind the sales (restored backup): one past the highest.
        issue(&db, &db.device_id, &amy, "PC1-000460");
        issue(&db, &db.device_id, &amy, "PC1-000120");
        set_device(&db, "PC1", 11);
        assert_eq!(new_rule(&db), Some(461));

        // Counter ahead of the sales: the counter.
        set_device(&db, "PC1", 5_000);
        assert_eq!(new_rule(&db), Some(5_000));

        // Past 999,999 the number grows a 7th digit and must still win.
        set_device(&db, "PC1", 1);
        issue(&db, &db.device_id, &amy, "PC1-999999");
        issue(&db, &db.device_id, &amy, "PC1-1000000");
        assert_eq!(new_rule(&db), Some(1_000_001));

        // A different (old) prefix never counts, even with a bigger number.
        issue(&db, &db.device_id, &amy, "OLD-9000000");
        assert_eq!(new_rule(&db), Some(1_000_001));

        // Another PC's sales never count.
        let pc2 = add_other_device(&db);
        issue(&db, &pc2, &amy, "PC1-7000000");
        assert_eq!(new_rule(&db), Some(1_000_001));

        // LIKE ignores upper/lower case, so a lower-case copy counts, as before.
        issue(&db, &db.device_id, &amy, "pc1-2000000");
        assert_eq!(new_rule(&db), Some(2_000_001));

        // A prefix that itself contains '-' works on the fast road too.
        set_device(&db, "PC-1", 1);
        issue(&db, &db.device_id, &amy, "PC-1-000777");
        assert_eq!(new_rule(&db), Some(778));

        // Every one of these agrees with the old rule (checked again here).
        assert_eq!(new_rule(&db), old_rule(&db));
    }

    /// Hundreds of random mixes of odd receipt numbers and prefixes, each
    /// compared against the old rule. Covers: prefix changes, case, numbers
    /// past 999,999, leading zeros, junk after the number, signs and spaces,
    /// prefixes containing '-', '_' and '%', an empty prefix, non-ASCII, no
    /// sales, counters ahead and behind, and other PCs' sales.
    #[test]
    fn next_receipt_seq_matches_the_old_rule_on_awkward_receipt_numbers() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        let pc2 = add_other_device(&db);

        let prefixes = [
            "PC1", "pc1", "Pc1", "PC-1", "A", "A-B", "\u{d1}1", "\u{f1}1", "P_1", "P%", "%", "_",
            "", "PC1 ", "1", "-",
        ];
        let heads = [
            "PC1", "pc1", "pC1", "PC", "PC1X", "PC-1", "PC-1-5", "pc-1", "A", "a", "A-B", "a-b",
            "A-B-C", "A-", "\u{d1}1", "\u{f1}1", "P_1", "PX1", "p%", "P%", "PZZ", "", "-", "1",
            "PC1 ", "XPC1", "OLD",
        ];
        let tails = [
            "000001",
            "000460",
            "999999",
            "1000000",
            "0005000",
            "00012a",
            " 99999",
            "+5",
            "-5",
            "",
            "1e9",
            "12-3",
            "99999999999999",
            "abc",
            "0000000000001234567",
            "1234567890123",
            "7 ",
            "-000900",
            "00-1",
        ];
        let counters = [1i64, 5, 461, 999_999, 2_000_000];

        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut compared = 0;
        for prefix in prefixes {
            for _ in 0..60 {
                db.conn.execute("DELETE FROM sales", []).unwrap();
                set_device(&db, prefix, counters[rng.below(counters.len())]);
                for _ in 0..rng.below(14) {
                    // Mostly receipts that start with this prefix, plus a mix of
                    // everything else; a few with no '-' at all.
                    let head = if rng.below(2) == 0 {
                        prefix
                    } else {
                        heads[rng.below(heads.len())]
                    };
                    let sep = ["-", "-", "-", "-", "_", ""][rng.below(6)];
                    let rn = format!("{head}{sep}{}", tails[rng.below(tails.len())]);
                    let device = if rng.below(5) == 0 {
                        &pc2
                    } else {
                        &db.device_id
                    };
                    issue(&db, device, &amy, &rn);
                }
                let old = old_rule(&db);
                assert!(
                    old.is_some(),
                    "the old rule failed for prefix {prefix:?}; pick saner test data"
                );
                assert_eq!(
                    new_rule(&db),
                    old,
                    "prefix {prefix:?}: new rule disagrees with the old one"
                );
                compared += 1;
            }
        }
        assert_eq!(compared, prefixes.len() * 60);
    }

    /// Both roads give an error where the old rule did: a number so big that
    /// adding 1 overflows. (Nothing a till prints; this only pins that the
    /// speed-up did not turn an error into a wrong number.)
    #[test]
    fn next_receipt_seq_fails_where_the_old_rule_failed() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        issue(&db, &db.device_id, &amy, "PC1-99999999999999999999");
        assert_eq!(old_rule(&db), None);
        assert_eq!(new_rule(&db), None);
    }

    fn plan(db: &TestDb, sql: &str, args: &[&dyn rusqlite::ToSql]) -> String {
        let mut stmt = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let rows = stmt
            .query_map(args, |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows.join("\n")
    }

    /// The point of migration 008: checkout finds the highest receipt through
    /// the index, never by reading every sale. If someone edits either SQL
    /// so they no longer match, this fails instead of checkout silently
    /// slowing down again.
    #[test]
    fn next_receipt_seq_uses_the_receipt_index_and_never_scans_sales() {
        let db = TestDb::new();
        let p = plan(
            &db,
            RECEIPT_FLOOR_INDEXED,
            &[&db.device_id, &"PC1", &"PC1-", &"PC1."],
        );
        println!("EXPLAIN QUERY PLAN (next receipt number):\n{p}\n");
        assert_eq!(
            p.matches("USING INDEX idx_sales_device_receipt").count(),
            2,
            "{p}"
        );
        assert!(!p.contains("SCAN sales"), "{p}");
        assert!(
            !p.contains("TEMP B-TREE"),
            "the index should give the order for free:\n{p}"
        );
    }

    /// Fix 1: a scan's stock figure reads one item's movements through the
    /// covering index, and no longer sums every item's history first.
    #[test]
    fn item_lookup_sums_one_item_stock_through_the_covering_index() {
        let db = TestDb::new();
        let sql = format!(
            "{} WHERE i.barcode = ?1 AND i.archived = 0",
            crate::commands::items::ITEM_SELECT
        );
        let p = plan(&db, &sql, &[&"4800000000001"]);
        println!("EXPLAIN QUERY PLAN (barcode scan):\n{p}\n");
        assert!(!p.contains("MATERIALIZE"), "{p}");
        assert!(!p.contains("SCAN m"), "{p}");
        assert!(
            p.contains("COVERING INDEX idx_stock_movements_item_date"),
            "{p}"
        );
    }
}

#[cfg(test)]
mod checkout_limit_tests {
    // The checkout safety limits from finding F7-12: at most 9,999 of an item
    // on one line, at most ₱1,000,000 received, never a negative amount
    // received, and a "too large" refusal instead of a silent wrap-around when
    // the sums no longer fit in an i64. Every refusal must leave the database
    // exactly as it was: no sale, no lines, no stock movement, no receipt
    // number used up, nothing queued for the cloud.
    //
    // These run the REAL checkout (`checkout_on`) against an in-memory copy
    // of the shop built from the real migrations.

    use std::sync::Mutex;

    use super::*;
    use crate::testing::TestDb;

    const LIMIT_QTY_MSG: &str = "One line can have at most 9,999 of an item. Check the quantity.";
    const NEGATIVE_MSG: &str = "The amount received cannot be negative.";
    const TOO_MUCH_MSG: &str =
        "The amount received is more than ₱1,000,000. Check the number typed.";

    /// A shop with one cashier and the given items (name, price in centavos),
    /// wrapped exactly as lib.rs wraps the real connection.
    struct Shop {
        db: Db,
        cashier: String,
        items: Vec<String>,
    }

    fn shop(items: &[(&str, i64)]) -> Shop {
        let t = TestDb::new();
        let cashier = t.add_user("amy", "Amy Cruz", "cashier");
        let items = items
            .iter()
            .map(|(name, price)| t.add_item(name, *price, 0))
            .collect();
        Shop {
            db: Db(Mutex::new(t.conn)),
            cashier,
            items,
        }
    }

    fn cart(
        cashier: &str,
        lines: &[(&str, i64)],
        discount: i64,
        method: &str,
        gcash_ref: Option<&str>,
        received: i64,
    ) -> CheckoutInput {
        CheckoutInput {
            cashier_id: cashier.to_string(),
            lines: lines
                .iter()
                .map(|(id, q)| CheckoutLine {
                    item_id: id.to_string(),
                    quantity: *q,
                })
                .collect(),
            discount_centavos: discount,
            payment_method: method.to_string(),
            gcash_reference: gcash_ref.map(str::to_string),
            amount_received_centavos: received,
        }
    }

    /// Everything a checkout could write, counted. Two equal snapshots taken
    /// around a refused checkout prove it wrote nothing.
    #[derive(Debug, PartialEq)]
    struct Footprint {
        sales: i64,
        sale_lines: i64,
        stock_movements: i64,
        outbox: i64,
        next_receipt_seq: i64,
    }

    fn footprint(db: &Db) -> Footprint {
        let c = db.0.lock().unwrap();
        let n = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        Footprint {
            sales: n("SELECT COUNT(*) FROM sales"),
            sale_lines: n("SELECT COUNT(*) FROM sale_lines"),
            stock_movements: n("SELECT COUNT(*) FROM stock_movements"),
            outbox: n("SELECT COUNT(*) FROM outbox"),
            next_receipt_seq: n(&format!(
                "SELECT next_receipt_seq FROM devices WHERE id = {THIS_DEVICE}"
            )),
        }
    }

    fn stock(db: &Db, item_id: &str) -> i64 {
        db.0.lock()
            .unwrap()
            .query_row(
                "SELECT stock FROM item_stock WHERE item_id = ?1",
                params![item_id],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// Run a checkout that must be refused with exactly `msg`, and prove the
    /// database did not change at all.
    fn assert_refused_and_nothing_written(shop: &Shop, input: CheckoutInput, msg: &str) {
        let before = footprint(&shop.db);
        let err = checkout_on(&shop.db, input)
            .err()
            .expect("checkout should be refused");
        assert_eq!(err, msg);
        assert_eq!(
            footprint(&shop.db),
            before,
            "a refused checkout must write nothing"
        );
    }

    // ---- 1. Line quantity cap ----------------------------------------------

    #[test]
    fn checkout_accepts_exactly_9999_of_one_item() {
        let s = shop(&[("Candy", 150)]); // 1.50 pesos
        let candy = s.items[0].clone();
        let before = footprint(&s.db);

        let r = checkout_on(
            &s.db,
            cart(&s.cashier, &[(&candy, 9_999)], 0, "cash", None, 1_500_000),
        )
        .expect("9,999 is the limit and must be allowed");

        assert_eq!(r.lines.len(), 1);
        assert_eq!(r.lines[0].quantity, 9_999);
        assert_eq!(r.lines[0].line_total_centavos, 1_499_850);
        assert_eq!(r.subtotal_centavos, 1_499_850);
        assert_eq!(r.total_centavos, 1_499_850);
        assert_eq!(r.change_centavos, 150);
        assert_eq!(r.receipt_number, "PC1-000001");
        assert_eq!(stock(&s.db, &candy), -9_999);

        let after = footprint(&s.db);
        assert_eq!(after.sales, before.sales + 1);
        assert_eq!(after.sale_lines, before.sale_lines + 1);
        assert_eq!(after.stock_movements, before.stock_movements + 1);
        assert_eq!(after.next_receipt_seq, before.next_receipt_seq + 1);
        // sale + device counter + line + movement
        assert_eq!(after.outbox, before.outbox + 4);

        let (qty_change, kind): (i64, String) =
            s.db.0
                .lock()
                .unwrap()
                .query_row(
                    "SELECT quantity_change, movement_type FROM stock_movements WHERE sale_id = ?1",
                    params![r.sale_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
        assert_eq!((qty_change, kind.as_str()), (-9_999, "sale"));
    }

    #[test]
    fn checkout_refuses_10000_of_one_item_and_writes_nothing() {
        let s = shop(&[("Candy", 150)]);
        let candy = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&candy, 10_000)], 0, "cash", None, 1_500_000),
            LIMIT_QTY_MSG,
        );
        assert_eq!(stock(&s.db, &candy), 0);
    }

    #[test]
    fn checkout_refuses_an_over_limit_line_even_after_good_lines() {
        // The cap is checked per line inside the loop, after earlier lines
        // were already looked up: the refusal must still roll back cleanly.
        let s = shop(&[("Candy", 150), ("Soda", 2_500)]);
        let (candy, soda) = (s.items[0].clone(), s.items[1].clone());
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&candy, 2), (&soda, 10_000)],
                0,
                "cash",
                None,
                100_000,
            ),
            LIMIT_QTY_MSG,
        );
        // And the till still works afterwards, starting at receipt 1.
        let r = checkout_on(
            &s.db,
            cart(&s.cashier, &[(&candy, 2)], 0, "cash", None, 300),
        )
        .unwrap();
        assert_eq!(r.receipt_number, "PC1-000001");
    }

    // ---- 2. Amount received limits -----------------------------------------

    #[test]
    fn checkout_accepts_exactly_one_million_pesos_received() {
        let s = shop(&[("Rice sack", 250_000)]); // 2,500.00 pesos
        let rice = s.items[0].clone();
        let r = checkout_on(
            &s.db,
            cart(&s.cashier, &[(&rice, 1)], 0, "cash", None, 100_000_000),
        )
        .expect("1,000,000 pesos exactly is the limit and must be allowed");
        assert_eq!(r.total_centavos, 250_000);
        assert_eq!(r.amount_received_centavos, 100_000_000);
        assert_eq!(r.change_centavos, 99_750_000);
        assert_eq!(MAX_AMOUNT_RECEIVED_CENTAVOS, 100_000_000);
    }

    #[test]
    fn checkout_refuses_one_centavo_over_one_million_and_writes_nothing() {
        let s = shop(&[("Rice sack", 250_000)]);
        let rice = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&rice, 1)], 0, "cash", None, 100_000_001),
            TOO_MUCH_MSG,
        );
        // Same limit for GCash.
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&rice, 1)],
                0,
                "gcash",
                Some("1234567890"),
                100_000_001,
            ),
            TOO_MUCH_MSG,
        );
    }

    #[test]
    fn checkout_refuses_negative_amount_received_and_writes_nothing() {
        let s = shop(&[("Candy", 150)]);
        let candy = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&candy, 1)], 0, "cash", None, -1),
            NEGATIVE_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&candy, 1)], 0, "cash", None, i64::MIN),
            NEGATIVE_MSG,
        );
    }

    // ---- 3. Overflow -------------------------------------------------------

    #[test]
    fn checkout_refuses_a_line_whose_total_overflows_instead_of_wrapping() {
        // price x 9,999 is far past i64::MAX. Without checked_mul a debug
        // build panics and a release build charges a wrapped nonsense amount.
        let s = shop(&[("Broken price", i64::MAX / 2)]);
        let item = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&item, 9_999)], 0, "cash", None, 100_000_000),
            TOO_LARGE,
        );
        // Just 3 is already enough to overflow.
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&item, 3)], 0, "cash", None, 100_000_000),
            TOO_LARGE,
        );
        assert_eq!(stock(&s.db, &item), 0);
    }

    #[test]
    fn checkout_refuses_a_subtotal_that_overflows_across_two_lines() {
        // Each line fits on its own (2^62 x 1); the two together are 2^63,
        // one past i64::MAX, so it is the checked_add that must catch it.
        let big = 1_i64 << 62;
        let s = shop(&[("Big A", big), ("Big B", big)]);
        let (a, b) = (s.items[0].clone(), s.items[1].clone());
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&a, 1), (&b, 1)],
                0,
                "cash",
                None,
                100_000_000,
            ),
            TOO_LARGE,
        );
        assert_eq!(stock(&s.db, &a), 0);
        assert_eq!(stock(&s.db, &b), 0);
    }

    // ---- 4. Normal selling is unchanged ------------------------------------

    #[test]
    fn checkout_normal_cash_sale_with_discount_is_unchanged() {
        let s = shop(&[("Coffee", 1_250), ("Bread", 4_500), ("Eggs", 899)]);
        let (coffee, bread, eggs) = (s.items[0].clone(), s.items[1].clone(), s.items[2].clone());

        let r = checkout_on(
            &s.db,
            cart(
                &s.cashier,
                &[(&coffee, 3), (&bread, 1), (&eggs, 12)],
                500,
                "cash",
                Some("ignored"),
                20_000,
            ),
        )
        .unwrap();

        let totals: Vec<i64> = r.lines.iter().map(|l| l.line_total_centavos).collect();
        assert_eq!(totals, vec![3_750, 4_500, 10_788]);
        assert_eq!(r.subtotal_centavos, 19_038);
        assert_eq!(r.discount_centavos, 500);
        assert_eq!(r.total_centavos, 18_538);
        assert_eq!(r.change_centavos, 1_462);
        assert_eq!(r.payment_method, "cash");
        assert_eq!(r.receipt_number, "PC1-000001");
        assert_eq!(stock(&s.db, &coffee), -3);
        assert_eq!(stock(&s.db, &bread), -1);
        assert_eq!(stock(&s.db, &eggs), -12);
    }

    #[test]
    fn checkout_normal_gcash_sale_is_unchanged() {
        let s = shop(&[("Coffee", 1_250), ("Bread", 4_500)]);
        let (coffee, bread) = (s.items[0].clone(), s.items[1].clone());

        let r = checkout_on(
            &s.db,
            cart(
                &s.cashier,
                &[(&coffee, 2), (&bread, 2)],
                1_000,
                "gcash",
                Some("  9876543210  "),
                10_500,
            ),
        )
        .unwrap();

        assert_eq!(r.subtotal_centavos, 11_500);
        assert_eq!(r.total_centavos, 10_500);
        assert_eq!(r.change_centavos, 0);
        assert_eq!(r.payment_method, "gcash");
        assert_eq!(r.gcash_reference.as_deref(), Some("9876543210"));
        assert_eq!(r.receipt_number, "PC1-000001");

        // The next sale takes the next receipt number.
        let r2 = checkout_on(
            &s.db,
            cart(&s.cashier, &[(&coffee, 1)], 0, "cash", None, 2_000),
        )
        .unwrap();
        assert_eq!(r2.receipt_number, "PC1-000002");
        assert_eq!(r2.change_centavos, 750);
    }

    // ---- 5. Zero total -----------------------------------------------------

    #[test]
    fn checkout_full_discount_with_zero_received_still_works() {
        let s = shop(&[("Sample", 2_000)]);
        let item = s.items[0].clone();
        let r = checkout_on(
            &s.db,
            cart(&s.cashier, &[(&item, 2)], 4_000, "cash", None, 0),
        )
        .expect("a 100% discount paid with 0 must still go through");
        assert_eq!(r.subtotal_centavos, 4_000);
        assert_eq!(r.total_centavos, 0);
        assert_eq!(r.amount_received_centavos, 0);
        assert_eq!(r.change_centavos, 0);
        assert_eq!(stock(&s.db, &item), -2);
    }

    #[test]
    fn checkout_refuses_negative_received_even_when_total_is_zero() {
        // Before F7-12, -1 received against a 0 total failed only the
        // "less than the total" test by luck of ordering; now it is refused
        // up front, before anything is read or written.
        let s = shop(&[("Sample", 2_000)]);
        let item = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&item, 2)], 4_000, "cash", None, -1),
            NEGATIVE_MSG,
        );
    }

    // ---- 6. Sale total limit (checked on the total, before received) -------

    const SALE_TOO_BIG_MSG: &str =
        "One sale can be at most ₱1,000,000. Split it into smaller sales.";

    #[test]
    fn checkout_refuses_gcash_sale_one_centavo_over_one_million_with_sale_message() {
        // GCash: the screen sends the total as the amount received, so the
        // received cap would also trip. The sale message must win.
        let s = shop(&[("Generator", 100_000_001)]); // 1,000,000.01 pesos
        let item = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&item, 1)],
                0,
                "gcash",
                Some("1234567890"),
                100_000_001,
            ),
            SALE_TOO_BIG_MSG,
        );
        assert_eq!(stock(&s.db, &item), 0);
    }

    #[test]
    fn checkout_refuses_cash_sale_over_one_million_with_sale_message() {
        // Total over the limit across two lines; received is under the cap
        // (and under the total), but the sale message comes first.
        let s = shop(&[("Big A", 60_000_000), ("Big B", 40_000_001)]);
        let (a, b) = (s.items[0].clone(), s.items[1].clone());
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&a, 1), (&b, 1)],
                0,
                "cash",
                None,
                100_000_000,
            ),
            SALE_TOO_BIG_MSG,
        );
        // Received also over the cap: still the sale message, not the received one.
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&a, 1), (&b, 1)],
                0,
                "cash",
                None,
                100_000_001,
            ),
            SALE_TOO_BIG_MSG,
        );
        assert_eq!(stock(&s.db, &a), 0);
        assert_eq!(stock(&s.db, &b), 0);
    }

    #[test]
    fn checkout_accepts_total_and_received_of_exactly_one_million_cash_and_gcash() {
        let s = shop(&[("Half", 50_000_000)]); // 500,000.00 pesos
        let item = s.items[0].clone();

        let r = checkout_on(
            &s.db,
            cart(&s.cashier, &[(&item, 2)], 0, "cash", None, 100_000_000),
        )
        .expect("a 1,000,000 peso cash sale is at the limit and must be allowed");
        assert_eq!(r.subtotal_centavos, 100_000_000);
        assert_eq!(r.total_centavos, 100_000_000);
        assert_eq!(r.amount_received_centavos, 100_000_000);
        assert_eq!(r.change_centavos, 0);
        assert_eq!(r.receipt_number, "PC1-000001");

        let r2 = checkout_on(
            &s.db,
            cart(
                &s.cashier,
                &[(&item, 2)],
                0,
                "gcash",
                Some("5551234567"),
                100_000_000,
            ),
        )
        .expect("a 1,000,000 peso GCash sale is at the limit and must be allowed");
        assert_eq!(r2.total_centavos, 100_000_000);
        assert_eq!(r2.amount_received_centavos, 100_000_000);
        assert_eq!(r2.change_centavos, 0);
        assert_eq!(r2.gcash_reference.as_deref(), Some("5551234567"));
        assert_eq!(r2.receipt_number, "PC1-000002");

        assert_eq!(stock(&s.db, &item), -4);
    }

    #[test]
    fn checkout_small_total_with_received_over_one_million_gets_received_message() {
        let s = shop(&[("Candy", 150)]);
        let candy = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&candy, 1)], 0, "cash", None, 100_000_001),
            TOO_MUCH_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&candy, 1)],
                0,
                "gcash",
                Some("1234567890"),
                100_000_001,
            ),
            TOO_MUCH_MSG,
        );
        assert_eq!(stock(&s.db, &candy), 0);
    }

    #[test]
    fn checkout_limit_applies_to_total_after_discount() {
        // Subtotal 1,200,000.00 pesos, discount 200,000.00 -> total exactly
        // 1,000,000.00: allowed, because the cap is on the total.
        let s = shop(&[("Big", 60_000_000)]);
        let item = s.items[0].clone();
        let r = checkout_on(
            &s.db,
            cart(
                &s.cashier,
                &[(&item, 2)],
                20_000_000,
                "cash",
                None,
                100_000_000,
            ),
        )
        .expect("a discount that brings the total to the limit must be allowed");
        assert_eq!(r.subtotal_centavos, 120_000_000);
        assert_eq!(r.discount_centavos, 20_000_000);
        assert_eq!(r.total_centavos, 100_000_000);
        assert_eq!(r.change_centavos, 0);

        // Well under after discount, GCash with received = total.
        let r2 = checkout_on(
            &s.db,
            cart(
                &s.cashier,
                &[(&item, 2)],
                70_000_000,
                "gcash",
                Some("1112223334"),
                50_000_000,
            ),
        )
        .unwrap();
        assert_eq!(r2.total_centavos, 50_000_000);
        assert_eq!(r2.change_centavos, 0);

        // One centavo short of enough discount: refused with the sale message.
        assert_refused_and_nothing_written(
            &s,
            cart(
                &s.cashier,
                &[(&item, 2)],
                19_999_999,
                "cash",
                None,
                100_000_000,
            ),
            SALE_TOO_BIG_MSG,
        );
        assert_eq!(stock(&s.db, &item), -4);
    }

    #[test]
    fn checkout_negative_received_is_refused_before_the_sale_total_check() {
        // Negative received is still refused up front, even on an over-limit sale.
        let s = shop(&[("Generator", 100_000_001)]);
        let item = s.items[0].clone();
        assert_refused_and_nothing_written(
            &s,
            cart(&s.cashier, &[(&item, 1)], 0, "cash", None, -1),
            NEGATIVE_MSG,
        );
    }
}
