// Item management: list/search, barcode lookup, add/edit, archive,
// and the admin "quick add" for unknown barcodes at the till.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{log_action, require_admin, store_and_device};
use crate::sync::enqueue;
use crate::util::{new_id, now_utc};
use crate::Db;

#[derive(Serialize)]
pub struct ItemRow {
    pub id: String,
    pub name: String,
    pub barcode: Option<String>,
    pub sku: Option<String>,
    pub category: String,
    pub price_centavos: i64,
    pub cost_centavos: i64,
    pub low_stock_threshold: i64,
    pub archived: bool,
    pub stock: i64, // computed from stock_movements (same sum as the item_stock view)
    /// Version of this item's picture; None when it has no picture. The screen
    /// fetches the picture itself separately (get_item_image) and uses this
    /// number to know when its copy is out of date.
    pub image_version: Option<i64>,
}

fn row_to_item(r: &rusqlite::Row) -> rusqlite::Result<ItemRow> {
    Ok(ItemRow {
        id: r.get(0)?,
        name: r.get(1)?,
        barcode: r.get(2)?,
        sku: r.get(3)?,
        category: r.get(4)?,
        price_centavos: r.get(5)?,
        cost_centavos: r.get(6)?,
        low_stock_threshold: r.get(7)?,
        archived: r.get::<_, i64>(8)? != 0,
        stock: r.get(9)?,
        image_version: r.get(10)?,
    })
}

// Stock is still the sum of the item's stock movements -- the same sum the
// item_stock view gives -- but worked out only for the rows this query
// returns. Joining the view instead made SQLite add up EVERY item's movements
// first (all of history, ~60 ms on two years of selling) even to answer one
// barcode scan. This sum reads just the one item's slice of the
// idx_stock_movements_item_date index (migration 007), never the table.
pub(crate) const ITEM_SELECT: &str = "SELECT i.id, i.name, i.barcode, i.sku, i.category,
    i.price_centavos, i.cost_centavos, i.low_stock_threshold, i.archived,
    (SELECT COALESCE(SUM(m.quantity_change), 0) FROM stock_movements m WHERE m.item_id = i.id),
    (SELECT im.version FROM item_images im WHERE im.id = i.id AND im.data_base64 <> '')
  FROM items i";

/// List items, optionally filtered by a search text (name, barcode or SKU).
#[tauri::command]
pub fn list_items(
    db: State<Db>,
    search: Option<String>,
    include_archived: Option<bool>,
) -> CmdResult<Vec<ItemRow>> {
    list_items_on(db.inner(), search, include_archived)
}

/// The search itself, callable directly by tests (src/till_speed.rs).
pub(crate) fn list_items_on(
    db: &Db,
    search: Option<String>,
    include_archived: Option<bool>,
) -> CmdResult<Vec<ItemRow>> {
    let conn = db.0.lock().unwrap();
    let include_archived = include_archived.unwrap_or(false);
    let like = format!("%{}%", search.unwrap_or_default().trim());

    let sql = format!(
        "{ITEM_SELECT}
         WHERE (?1 OR i.archived = 0)
           AND (i.name LIKE ?2 OR i.barcode LIKE ?2 OR i.sku LIKE ?2 OR i.category LIKE ?2)
         ORDER BY i.name"
    );
    let mut stmt = conn
        .prepare(&sql)
        .map_err(friendly("Could not search items"))?;
    let rows = stmt
        .query_map(params![include_archived, like], row_to_item)
        .map_err(friendly("Could not search items"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not search items"))?;
    Ok(rows)
}

/// Exact barcode lookup — what a scanner gun triggers.
#[tauri::command]
pub fn find_item_by_barcode(db: State<Db>, barcode: String) -> CmdResult<Option<ItemRow>> {
    find_item_by_barcode_on(db.inner(), barcode)
}

/// The lookup itself, callable directly by tests (src/till_speed.rs).
pub(crate) fn find_item_by_barcode_on(db: &Db, barcode: String) -> CmdResult<Option<ItemRow>> {
    let conn = db.0.lock().unwrap();
    let sql = format!("{ITEM_SELECT} WHERE i.barcode = ?1 AND i.archived = 0");
    let mut stmt = conn
        .prepare(&sql)
        .map_err(friendly("Barcode lookup failed"))?;
    let mut rows = stmt
        .query_map(params![barcode.trim()], row_to_item)
        .map_err(friendly("Barcode lookup failed"))?;
    match rows.next() {
        Some(Ok(item)) => Ok(Some(item)),
        Some(Err(e)) => Err(format!("Barcode lookup failed: {e}")),
        None => Ok(None),
    }
}

#[derive(Deserialize)]
pub struct SaveItemInput {
    pub id: Option<String>, // None = create new
    pub name: String,
    pub barcode: Option<String>,
    pub sku: Option<String>,
    pub category: String,
    pub price_centavos: i64,
    pub cost_centavos: i64,
    pub low_stock_threshold: i64,
    /// Only used when creating: opening stock, recorded as an 'initial' movement.
    pub initial_stock: Option<i64>,
    /// Who is making this change. Checked against the database, not trusted.
    pub actor_id: String,
}

/// Create or update an item. Admin only. Updates bump `version` (used by
/// sync in Step 4) and price changes are written to the activity log.
#[tauri::command]
pub fn save_item(db: State<Db>, input: SaveItemInput) -> CmdResult<String> {
    save_item_on(db.inner(), input)
}

/// The save itself. The command above only hands it the database; this split
/// exists so tests can run the real save directly (see `item_limit_tests`).
pub(crate) fn save_item_on(db: &Db, input: SaveItemInput) -> CmdResult<String> {
    if input.name.trim().is_empty() {
        return Err("The item needs a name.".into());
    }
    // Safety limits (finding F7-14), checked before anything is opened.
    crate::limits::check_price_and_cost(input.price_centavos, input.cost_centavos)?;
    crate::limits::check_low_stock_level(input.low_stock_threshold)?;
    if input.id.is_none() {
        if let Some(qty) = input.initial_stock {
            crate::limits::check_opening_stock(qty)?;
        }
    }
    let mut guard = db.0.lock().unwrap();
    let tx = guard
        .transaction()
        .map_err(friendly("Could not save item"))?;
    require_admin(&tx, &input.actor_id)?;

    let barcode = input
        .barcode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let store_id: String = tx
        .query_row("SELECT id FROM stores LIMIT 1", [], |r| r.get(0))
        .map_err(friendly("Could not save item"))?;

    // A duplicate barcode would make scans ambiguous — refuse it clearly.
    if let Some(bc) = barcode {
        let clash: bool = tx
            .prepare("SELECT 1 FROM items WHERE barcode = ?1 AND id != COALESCE(?2, '')")
            .and_then(|mut s| s.exists(params![bc, input.id]))
            .map_err(friendly("Could not save item"))?;
        if clash {
            return Err(format!("Another item already uses barcode {bc}."));
        }
    }

    let id = match &input.id {
        Some(id) => {
            // Read the old price first: a price change is one of the actions
            // the owner wants on the record, and it is only visible here.
            let old_price: i64 = tx
                .query_row(
                    "SELECT price_centavos FROM items WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .map_err(|_| "That item no longer exists.".to_string())?;

            tx.execute(
                "UPDATE items SET name=?1, barcode=?2, sku=?3, category=?4,
                   price_centavos=?5, cost_centavos=?6, low_stock_threshold=?7,
                   version = version + 1
                 WHERE id=?8",
                params![
                    input.name.trim(),
                    barcode,
                    input.sku,
                    input.category.trim(),
                    input.price_centavos,
                    input.cost_centavos,
                    input.low_stock_threshold,
                    id
                ],
            )
            .map_err(friendly("Could not save item"))?;

            if old_price != input.price_centavos {
                log_action(
                    &tx,
                    Some(&input.actor_id),
                    "price_change",
                    &json!({
                        "item_id": id,
                        "item": input.name.trim(),
                        "from_centavos": old_price,
                        "to_centavos": input.price_centavos
                    }),
                )?;
            }
            id.clone()
        }
        None => {
            let id = new_id();
            tx.execute(
                "INSERT INTO items (id, store_id, name, barcode, sku, category,
                   price_centavos, cost_centavos, low_stock_threshold)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    id,
                    store_id,
                    input.name.trim(),
                    barcode,
                    input.sku,
                    input.category.trim(),
                    input.price_centavos,
                    input.cost_centavos,
                    input.low_stock_threshold
                ],
            )
            .map_err(friendly("Could not save item"))?;

            // Opening stock is itself a movement — stock is never a stored total.
            if let Some(qty) = input.initial_stock.filter(|q| *q != 0) {
                let (_, device_id) = store_and_device(&tx)?;
                let movement_id = new_id();
                tx.execute(
                    "INSERT INTO stock_movements (id, store_id, item_id, device_id,
                       quantity_change, movement_type, reason, created_by, created_at_utc)
                     VALUES (?1,?2,?3,?4,?5,'initial','Opening stock',?6,?7)",
                    params![
                        movement_id,
                        store_id,
                        id,
                        device_id,
                        qty,
                        input.actor_id,
                        now_utc()
                    ],
                )
                .map_err(friendly("Could not save item"))?;
                // The item must be queued before its stock movement (parent first).
                enqueue(&tx, "items", &id)?;
                enqueue(&tx, "stock_movements", &movement_id)?;
            }
            id
        }
    };

    enqueue(&tx, "items", &id)?;
    tx.commit().map_err(friendly("Could not save item"))?;
    Ok(id)
}

/// Archive (or un-archive) an item. Admin only. Never a delete, per the brief.
#[tauri::command]
pub fn set_item_archived(
    db: State<Db>,
    item_id: String,
    archived: bool,
    actor_id: String,
) -> CmdResult<()> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;

    let name: String = conn
        .query_row(
            "SELECT name FROM items WHERE id = ?1",
            params![item_id],
            |r| r.get(0),
        )
        .map_err(|_| "That item no longer exists.".to_string())?;
    conn.execute(
        "UPDATE items SET archived = ?1, version = version + 1 WHERE id = ?2",
        params![archived as i64, item_id],
    )
    .map_err(friendly("Could not archive item"))?;
    enqueue(&conn, "items", &item_id)?;
    log_action(
        &conn,
        Some(&actor_id),
        "item_archive",
        &json!({ "item_id": item_id, "item": name, "archived": archived }),
    )?;
    Ok(())
}

#[derive(Deserialize)]
pub struct QuickAddInput {
    pub barcode: String,
    pub name: String,
    pub price_centavos: i64,
    pub actor_id: String,
}

/// Admin quick-add at the till for an unknown barcode: minimal fields now,
/// details can be completed later in Inventory. Logged in the audit trail.
/// save_item below enforces that the actor really is an admin.
#[tauri::command]
pub fn quick_add_item(db: State<Db>, input: QuickAddInput) -> CmdResult<ItemRow> {
    let id = save_item(
        db.clone(),
        SaveItemInput {
            id: None,
            name: input.name.clone(),
            barcode: Some(input.barcode.clone()),
            sku: None,
            category: String::new(),
            price_centavos: input.price_centavos,
            cost_centavos: 0,
            low_stock_threshold: 0,
            initial_stock: None,
            actor_id: input.actor_id.clone(),
        },
    )?;

    let conn = db.0.lock().unwrap();
    log_action(
        &conn,
        Some(&input.actor_id),
        "quick_add_item",
        &json!({ "item_id": id, "barcode": input.barcode, "item": input.name }),
    )?;

    let sql = format!("{ITEM_SELECT} WHERE i.id = ?1");
    conn.query_row(&sql, params![id], row_to_item)
        .map_err(friendly("Could not reload item"))
}

// ---- Item pictures -----------------------------------------------------------

/// Largest picture accepted, as base64 text (about 150 KB of image). The screen
/// shrinks pictures to roughly 20 KB before sending, so this is only a ceiling.
const MAX_IMAGE_BASE64: usize = 200_000;

#[derive(Serialize)]
pub struct ItemImage {
    pub mime: String,
    pub data_base64: String,
    pub version: i64,
}

/// One item's picture, or None. Anyone signed in may read it: the cashier
/// screen shows pictures.
#[tauri::command]
pub fn get_item_image(db: State<Db>, item_id: String) -> CmdResult<Option<ItemImage>> {
    let conn = db.0.lock().unwrap();
    let mut stmt = conn
        .prepare("SELECT mime, data_base64, version FROM item_images WHERE id = ?1 AND data_base64 <> ''")
        .map_err(friendly("Could not load the picture"))?;
    let mut rows = stmt
        .query_map(params![item_id], |r| {
            Ok(ItemImage {
                mime: r.get(0)?,
                data_base64: r.get(1)?,
                version: r.get(2)?,
            })
        })
        .map_err(friendly("Could not load the picture"))?;
    match rows.next() {
        Some(Ok(img)) => Ok(Some(img)),
        Some(Err(e)) => Err(format!("Could not load the picture: {e}")),
        None => Ok(None),
    }
}

/// Set or replace an item's picture. Admin only. Returns the new version.
#[tauri::command]
pub fn set_item_image(
    db: State<Db>,
    actor_id: String,
    item_id: String,
    mime: String,
    data_base64: String,
) -> CmdResult<i64> {
    if !["image/jpeg", "image/webp", "image/png"].contains(&mime.as_str()) {
        return Err("The picture must be a JPEG, PNG or WebP image.".into());
    }
    if data_base64.is_empty() {
        return Err("That picture is empty.".into());
    }
    if data_base64.len() > MAX_IMAGE_BASE64 {
        return Err("That picture is too large. Try a smaller photo.".into());
    }
    // Only real base64 text is stored, since it is later shown on screen.
    if !data_base64
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    {
        return Err("That picture could not be read.".into());
    }
    write_item_image(&db, &actor_id, &item_id, &mime, &data_base64)
}

/// Take an item's picture away. Admin only. The row is kept, emptied, so the
/// removal reaches the other PCs through sync (rows are never deleted).
#[tauri::command]
pub fn remove_item_image(db: State<Db>, actor_id: String, item_id: String) -> CmdResult<()> {
    let has_picture: bool = {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
        conn.prepare("SELECT 1 FROM item_images WHERE id = ?1 AND data_base64 <> ''")
            .and_then(|mut s| s.exists(params![item_id]))
            .map_err(friendly("Could not remove the picture"))?
    };
    if has_picture {
        write_item_image(&db, &actor_id, &item_id, "image/jpeg", "")?;
    }
    Ok(())
}

fn write_item_image(
    db: &State<Db>,
    actor_id: &str,
    item_id: &str,
    mime: &str,
    data: &str,
) -> CmdResult<i64> {
    let mut guard = db.0.lock().unwrap();
    let tx = guard
        .transaction()
        .map_err(friendly("Could not save the picture"))?;
    require_admin(&tx, actor_id)?;

    let (name, store_id): (String, String) = tx
        .query_row(
            "SELECT name, store_id FROM items WHERE id = ?1",
            params![item_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| "That item no longer exists.".to_string())?;

    tx.execute(
        "INSERT INTO item_images (id, store_id, mime, data_base64, version, updated_at_utc)
         VALUES (?1, ?2, ?3, ?4, 1, ?5)
         ON CONFLICT(id) DO UPDATE SET
           mime = excluded.mime, data_base64 = excluded.data_base64,
           version = item_images.version + 1, updated_at_utc = excluded.updated_at_utc",
        params![item_id, store_id, mime, data, now_utc()],
    )
    .map_err(friendly("Could not save the picture"))?;
    let version: i64 = tx
        .query_row(
            "SELECT version FROM item_images WHERE id = ?1",
            params![item_id],
            |r| r.get(0),
        )
        .map_err(friendly("Could not save the picture"))?;

    enqueue(&tx, "item_images", item_id)?;
    log_action(
        &tx,
        Some(actor_id),
        "item_picture_change",
        &json!({ "item_id": item_id, "item": name, "removed": data.is_empty() }),
    )?;
    tx.commit()
        .map_err(friendly("Could not save the picture"))?;
    Ok(version)
}

#[cfg(test)]
mod item_limit_tests {
    // The item safety limits from finding F7-14, run through the REAL save
    // (`save_item_on`) against an in-memory copy of the shop built from the
    // real migrations: price and cost 0..=₱1,000,000, a low-stock level
    // 0..=99,999, and an opening stock 0..=99,999 on a NEW item only. Every
    // refusal must write nothing: no item row, no stock movement, nothing
    // queued for the cloud, no activity-log entry.

    use std::sync::Mutex;

    use super::*;
    use crate::testing::TestDb;

    const PRICE_MSG: &str = "A price can be at most ₱1,000,000.";
    const COST_MSG: &str = "A cost can be at most ₱1,000,000.";
    const NEGATIVE_MSG: &str = "Price and cost cannot be negative.";
    const LOW_MSG: &str = "The low-stock level must be between 0 and 99,999.";
    const OPENING_MSG: &str = "Opening stock must be between 0 and 99,999.";

    struct Shop {
        db: Db,
        admin: String,
    }

    /// A shop with one admin, wrapped exactly as lib.rs wraps the real connection.
    fn shop() -> Shop {
        let t = TestDb::new();
        let admin = t.add_user("boss", "Boss Admin", "admin");
        Shop {
            db: Db(Mutex::new(t.conn)),
            admin,
        }
    }

    /// A valid new item; tests change one field at a time.
    fn new_item(admin: &str) -> SaveItemInput {
        SaveItemInput {
            id: None,
            name: "Rice 25kg".into(),
            barcode: None,
            sku: None,
            category: "Grocery".into(),
            price_centavos: 135_000,
            cost_centavos: 120_000,
            low_stock_threshold: 5,
            initial_stock: None,
            actor_id: admin.to_string(),
        }
    }

    /// Everything a save could write, counted, plus every item's stored
    /// numbers (so a refused EDIT is caught too, not only a refused create).
    #[derive(Debug, PartialEq)]
    struct Footprint {
        items: i64,
        stock_movements: i64,
        outbox: i64,
        audit_log: i64,
        item_rows: String,
    }

    fn footprint(db: &Db) -> Footprint {
        let c = db.0.lock().unwrap();
        let n = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        Footprint {
            items: n("SELECT COUNT(*) FROM items"),
            stock_movements: n("SELECT COUNT(*) FROM stock_movements"),
            outbox: n("SELECT COUNT(*) FROM outbox"),
            audit_log: n("SELECT COUNT(*) FROM audit_log"),
            item_rows: c
                .query_row(
                    "SELECT COALESCE(group_concat(id || ':' || name || ':' || price_centavos || ':'
                        || cost_centavos || ':' || low_stock_threshold || ':' || version, '|'), '')
                     FROM (SELECT * FROM items ORDER BY id)",
                    [],
                    |r| r.get(0),
                )
                .unwrap(),
        }
    }

    fn assert_refused_and_nothing_written(shop: &Shop, input: SaveItemInput, msg: &str) {
        let before = footprint(&shop.db);
        let err = save_item_on(&shop.db, input)
            .err()
            .expect("save should be refused");
        assert_eq!(err, msg);
        assert_eq!(
            footprint(&shop.db),
            before,
            "a refused save must write nothing"
        );
    }

    /// (price, cost, low-stock level, version) as stored.
    fn item_numbers(db: &Db, id: &str) -> (i64, i64, i64, i64) {
        db.0.lock()
            .unwrap()
            .query_row(
                "SELECT price_centavos, cost_centavos, low_stock_threshold, version
                 FROM items WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
    }

    fn stock(db: &Db, id: &str) -> i64 {
        db.0.lock()
            .unwrap()
            .query_row(
                "SELECT COALESCE((SELECT stock FROM item_stock WHERE item_id = ?1), 0)",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn movements(db: &Db, id: &str) -> i64 {
        db.0.lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM stock_movements WHERE item_id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap()
    }

    // ---- Price and cost ------------------------------------------------------

    #[test]
    fn save_item_accepts_price_and_cost_of_exactly_one_million_pesos() {
        let s = shop();
        let id = save_item_on(
            &s.db,
            SaveItemInput {
                price_centavos: 100_000_000,
                cost_centavos: 100_000_000,
                ..new_item(&s.admin)
            },
        )
        .expect("₱1,000,000 exactly is allowed");
        let (price, cost, _, _) = item_numbers(&s.db, &id);
        assert_eq!((price, cost), (100_000_000, 100_000_000));
    }

    #[test]
    fn save_item_refuses_price_one_centavo_over_and_writes_nothing() {
        let s = shop();
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                price_centavos: 100_000_001,
                ..new_item(&s.admin)
            },
            PRICE_MSG,
        );
    }

    #[test]
    fn save_item_refuses_cost_one_centavo_over_and_writes_nothing() {
        let s = shop();
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                cost_centavos: 100_000_001,
                ..new_item(&s.admin)
            },
            COST_MSG,
        );
    }

    #[test]
    fn save_item_refuses_negative_price_or_cost_and_writes_nothing() {
        let s = shop();
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                price_centavos: -1,
                ..new_item(&s.admin)
            },
            NEGATIVE_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                cost_centavos: -1,
                ..new_item(&s.admin)
            },
            NEGATIVE_MSG,
        );
    }

    #[test]
    fn editing_an_item_to_a_price_or_cost_over_the_limit_is_refused_and_leaves_it_untouched() {
        // The edit path is where a price_change entry would be written; a
        // refused edit must not log one, bump the version or queue the item.
        let s = shop();
        let id = save_item_on(&s.db, new_item(&s.admin)).unwrap();
        let before = item_numbers(&s.db, &id);
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                id: Some(id.clone()),
                price_centavos: 100_000_001,
                ..new_item(&s.admin)
            },
            PRICE_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                id: Some(id.clone()),
                cost_centavos: 100_000_001,
                ..new_item(&s.admin)
            },
            COST_MSG,
        );
        assert_eq!(item_numbers(&s.db, &id), before);
    }

    #[test]
    fn quick_add_shaped_save_refuses_a_price_over_the_limit() {
        // quick_add_item builds exactly this input and goes through save_item,
        // so the till's "Item not found, add it" path has the same ceiling.
        let s = shop();
        let quick = SaveItemInput {
            id: None,
            name: "Mystery item".into(),
            barcode: Some("4800000000099".into()),
            sku: None,
            category: String::new(),
            price_centavos: 100_000_001,
            cost_centavos: 0,
            low_stock_threshold: 0,
            initial_stock: None,
            actor_id: s.admin.clone(),
        };
        assert_refused_and_nothing_written(&s, quick, PRICE_MSG);
    }

    // ---- Low-stock level -----------------------------------------------------

    #[test]
    fn save_item_accepts_low_stock_level_0_and_99999() {
        let s = shop();
        let a = save_item_on(
            &s.db,
            SaveItemInput {
                low_stock_threshold: 0,
                ..new_item(&s.admin)
            },
        )
        .unwrap();
        let b = save_item_on(
            &s.db,
            SaveItemInput {
                name: "Sugar".into(),
                low_stock_threshold: 99_999,
                ..new_item(&s.admin)
            },
        )
        .unwrap();
        assert_eq!(item_numbers(&s.db, &a).2, 0);
        assert_eq!(item_numbers(&s.db, &b).2, 99_999);
    }

    #[test]
    fn save_item_refuses_low_stock_level_minus_1_and_100000_and_writes_nothing() {
        let s = shop();
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                low_stock_threshold: -1,
                ..new_item(&s.admin)
            },
            LOW_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                low_stock_threshold: 100_000,
                ..new_item(&s.admin)
            },
            LOW_MSG,
        );
        // And on an edit.
        let id = save_item_on(&s.db, new_item(&s.admin)).unwrap();
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                id: Some(id),
                low_stock_threshold: 100_000,
                ..new_item(&s.admin)
            },
            LOW_MSG,
        );
    }

    // ---- Opening stock (new items only) -------------------------------------

    #[test]
    fn new_item_with_opening_stock_0_writes_no_movement() {
        let s = shop();
        let id = save_item_on(
            &s.db,
            SaveItemInput {
                initial_stock: Some(0),
                ..new_item(&s.admin)
            },
        )
        .unwrap();
        assert_eq!(movements(&s.db, &id), 0);
        assert_eq!(stock(&s.db, &id), 0);
    }

    #[test]
    fn new_item_with_opening_stock_99999_is_accepted_as_one_movement() {
        let s = shop();
        let id = save_item_on(
            &s.db,
            SaveItemInput {
                initial_stock: Some(99_999),
                ..new_item(&s.admin)
            },
        )
        .unwrap();
        assert_eq!(movements(&s.db, &id), 1);
        assert_eq!(stock(&s.db, &id), 99_999);
    }

    #[test]
    fn new_item_with_opening_stock_minus_1_or_100000_is_refused_and_writes_nothing() {
        let s = shop();
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                initial_stock: Some(-1),
                ..new_item(&s.admin)
            },
            OPENING_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                initial_stock: Some(100_000),
                ..new_item(&s.admin)
            },
            OPENING_MSG,
        );
        assert_refused_and_nothing_written(
            &s,
            SaveItemInput {
                initial_stock: Some(i64::MIN),
                ..new_item(&s.admin)
            },
            OPENING_MSG,
        );
    }

    #[test]
    fn editing_an_item_ignores_initial_stock_even_out_of_range() {
        // Opening stock only means something on a NEW item. An edit that
        // happens to carry an initial_stock (in range or not) must neither be
        // refused for it nor add a movement.
        let s = shop();
        let id = save_item_on(
            &s.db,
            SaveItemInput {
                initial_stock: Some(10),
                ..new_item(&s.admin)
            },
        )
        .unwrap();
        assert_eq!(stock(&s.db, &id), 10);

        for qty in [100_000, -1, 50, i64::MIN] {
            let saved = save_item_on(
                &s.db,
                SaveItemInput {
                    id: Some(id.clone()),
                    initial_stock: Some(qty),
                    ..new_item(&s.admin)
                },
            )
            .unwrap_or_else(|e| panic!("edit with initial_stock {qty} should save: {e}"));
            assert_eq!(saved, id);
        }
        assert_eq!(
            movements(&s.db, &id),
            1,
            "edits must not add stock movements"
        );
        assert_eq!(stock(&s.db, &id), 10);
        assert_eq!(
            item_numbers(&s.db, &id).3,
            5,
            "four edits bump the version from 1 to 5"
        );
    }
}
