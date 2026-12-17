// Stock adjustments and stock health. Stock is only ever changed by
// appending a movement — restock, damage, correction — never by editing
// a total. The current level is always the sum of movements.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{require_admin, store_and_device};
use crate::sync::enqueue;
use crate::util::{new_id, now_utc};
use crate::Db;

#[derive(Deserialize)]
pub struct AdjustStockInput {
    pub item_id: String,
    /// Signed: +5 restock, -2 damage, +/- correction.
    pub quantity_change: i64,
    pub movement_type: String, // 'restock' | 'damage' | 'correction'
    pub reason: String,
    pub actor_id: String,
}

#[tauri::command]
pub fn adjust_stock(db: State<Db>, input: AdjustStockInput) -> CmdResult<i64> {
    adjust_stock_on(db.inner(), input)
}

/// The adjustment itself. The command above only hands it the database; this
/// split exists so tests can run the real adjustment directly
/// (see `stock_limit_tests`).
pub(crate) fn adjust_stock_on(db: &Db, input: AdjustStockInput) -> CmdResult<i64> {
    if input.quantity_change == 0 {
        return Err("The quantity change cannot be zero.".into());
    }
    crate::limits::check_stock_adjustment(input.quantity_change)?; // finding F7-14
    if !["restock", "damage", "correction"].contains(&input.movement_type.as_str()) {
        return Err("Unknown adjustment type.".into());
    }
    if input.reason.trim().is_empty() {
        return Err("Please give a reason for the adjustment.".into());
    }

    let conn = db.0.lock().unwrap();
    // Stock adjustments move money in the owner's eyes, so they are admin-only
    // and always carry a reason. The movement row itself records who and when.
    require_admin(&conn, &input.actor_id)?;
    let (store_id, device_id) = store_and_device(&conn)?;

    let movement_id = new_id();
    let tx = conn
        .unchecked_transaction()
        .map_err(friendly("Could not adjust stock"))?;
    tx.execute(
        "INSERT INTO stock_movements (id, store_id, item_id, device_id,
           quantity_change, movement_type, reason, created_by, created_at_utc)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            movement_id,
            store_id,
            input.item_id,
            device_id,
            input.quantity_change,
            input.movement_type,
            input.reason.trim(),
            input.actor_id,
            now_utc()
        ],
    )
    .map_err(friendly("Could not adjust stock"))?;
    enqueue(&tx, "stock_movements", &movement_id)?;
    tx.commit().map_err(friendly("Could not adjust stock"))?;

    // Return the new level so the UI can refresh instantly.
    conn.query_row(
        "SELECT COALESCE(stock, 0) FROM item_stock WHERE item_id = ?1",
        params![input.item_id],
        |r| r.get(0),
    )
    .map_err(friendly("Could not read new stock level"))
}

#[derive(Serialize)]
pub struct NegativeStockItem {
    pub item_id: String,
    pub name: String,
    pub stock: i64,
}

/// Items whose movements sum below zero — flagged for admin review,
/// never blocking a sale, per the brief.
///
/// Admin only. It carries no costs or money, so the risk was small, but it is
/// a stock-keeping list for the owner, not something the till needs, and every
/// other command of that kind is checked.
#[tauri::command]
pub fn negative_stock_items(db: State<Db>, actor_id: String) -> CmdResult<Vec<NegativeStockItem>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.name, s.stock FROM items i
             JOIN item_stock s ON s.item_id = i.id
             WHERE s.stock < 0 AND i.archived = 0 ORDER BY s.stock",
        )
        .map_err(friendly("Could not check stock"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(NegativeStockItem {
                item_id: r.get(0)?,
                name: r.get(1)?,
                stock: r.get(2)?,
            })
        })
        .map_err(friendly("Could not check stock"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not check stock"))?;
    Ok(rows)
}

#[cfg(test)]
mod stock_limit_tests {
    // The stock adjustment limit from finding F7-14, run through the REAL
    // adjustment (`adjust_stock_on`) against an in-memory copy of the shop
    // built from the real migrations: one adjustment can move stock by at
    // most 99,999 either way, and the most negative i64 is refused cleanly
    // (no overflow panic). Every refusal must write nothing: no movement,
    // nothing queued for the cloud, no activity-log entry.

    use std::sync::Mutex;

    use super::*;
    use crate::testing::TestDb;

    const ADJUST_MSG: &str = "One adjustment can change stock by at most 99,999.";

    struct Shop {
        db: Db,
        admin: String,
        item: String,
    }

    /// A shop with one admin and one item holding 10 pieces.
    fn shop() -> Shop {
        let t = TestDb::new();
        let admin = t.add_user("boss", "Boss Admin", "admin");
        let item = t.add_item("Bottled water", 2_000, 1_200);
        t.add_stock(&item, 10);
        Shop {
            db: Db(Mutex::new(t.conn)),
            admin,
            item,
        }
    }

    fn adjust(s: &Shop, change: i64, kind: &str) -> AdjustStockInput {
        AdjustStockInput {
            item_id: s.item.clone(),
            quantity_change: change,
            movement_type: kind.into(),
            reason: "Delivery count".into(),
            actor_id: s.admin.clone(),
        }
    }

    #[derive(Debug, PartialEq)]
    struct Footprint {
        stock_movements: i64,
        outbox: i64,
        audit_log: i64,
        stock: i64,
    }

    fn footprint(s: &Shop) -> Footprint {
        let c = s.db.0.lock().unwrap();
        let n = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        Footprint {
            stock_movements: n("SELECT COUNT(*) FROM stock_movements"),
            outbox: n("SELECT COUNT(*) FROM outbox"),
            audit_log: n("SELECT COUNT(*) FROM audit_log"),
            stock: c
                .query_row(
                    "SELECT stock FROM item_stock WHERE item_id = ?1",
                    params![s.item],
                    |r| r.get(0),
                )
                .unwrap(),
        }
    }

    fn assert_refused_and_nothing_written(s: &Shop, input: AdjustStockInput, msg: &str) {
        let before = footprint(s);
        let err = adjust_stock_on(&s.db, input)
            .err()
            .expect("adjustment should be refused");
        assert_eq!(err, msg);
        assert_eq!(
            footprint(s),
            before,
            "a refused adjustment must write nothing"
        );
    }

    #[test]
    fn adjust_stock_accepts_a_restock_of_99999() {
        let s = shop();
        let before = footprint(&s);
        let level =
            adjust_stock_on(&s.db, adjust(&s, 99_999, "restock")).expect("+99,999 is allowed");
        assert_eq!(level, 10 + 99_999);
        let after = footprint(&s);
        assert_eq!(after.stock, 100_009);
        assert_eq!(after.stock_movements, before.stock_movements + 1);
        assert_eq!(
            after.outbox,
            before.outbox + 1,
            "the movement is queued for sync"
        );
    }

    #[test]
    fn adjust_stock_accepts_a_correction_of_minus_99999_even_below_zero() {
        // Stock may go negative (allowed and flagged, never blocked).
        let s = shop();
        let level =
            adjust_stock_on(&s.db, adjust(&s, -99_999, "correction")).expect("-99,999 is allowed");
        assert_eq!(level, 10 - 99_999);
        assert_eq!(footprint(&s).stock, -99_989);
    }

    #[test]
    fn adjust_stock_refuses_plus_and_minus_100000_and_writes_nothing() {
        let s = shop();
        assert_refused_and_nothing_written(&s, adjust(&s, 100_000, "restock"), ADJUST_MSG);
        assert_refused_and_nothing_written(&s, adjust(&s, -100_000, "damage"), ADJUST_MSG);
    }

    #[test]
    fn adjust_stock_refuses_the_extreme_numbers_without_panicking() {
        let s = shop();
        assert_refused_and_nothing_written(&s, adjust(&s, i64::MIN, "correction"), ADJUST_MSG);
        assert_refused_and_nothing_written(&s, adjust(&s, i64::MAX, "correction"), ADJUST_MSG);
    }

    #[test]
    fn adjust_stock_still_refuses_zero_with_its_own_message() {
        let s = shop();
        assert_refused_and_nothing_written(
            &s,
            adjust(&s, 0, "correction"),
            "The quantity change cannot be zero.",
        );
    }
}
