// Hold & resume: park a cart (customer forgot their wallet, queue moves on)
// and bring it back later. Held carts are local to this PC and are not sales
// yet — nothing is deducted from stock until checkout.

use rusqlite::params;
use serde::Serialize;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::require_active_user;
use crate::util::{new_id, now_utc};
use crate::Db;

#[derive(Serialize)]
pub struct HeldSale {
    pub id: String,
    pub label: String,
    pub cart_json: String,
    pub created_at_utc: String,
}

#[tauri::command]
pub fn hold_sale(
    db: State<Db>,
    actor_id: String,
    label: String,
    cart_json: String,
) -> CmdResult<String> {
    let label = if label.trim().is_empty() {
        "Held sale".to_string()
    } else {
        label.trim().to_string()
    };
    let conn = db.0.lock().unwrap();
    require_active_user(&conn, &actor_id)?;
    let id = new_id();
    conn.execute(
        "INSERT INTO held_sales (id, label, cart_json, created_at_utc) VALUES (?1,?2,?3,?4)",
        params![id, label, cart_json, now_utc()],
    )
    .map_err(friendly("Could not hold the sale"))?;
    Ok(id)
}

#[tauri::command]
pub fn list_held_sales(db: State<Db>, actor_id: String) -> CmdResult<Vec<HeldSale>> {
    let conn = db.0.lock().unwrap();
    require_active_user(&conn, &actor_id)?;
    let mut stmt = conn
        .prepare("SELECT id, label, cart_json, created_at_utc FROM held_sales ORDER BY created_at_utc DESC")
        .map_err(friendly("Could not load held sales"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(HeldSale {
                id: r.get(0)?,
                label: r.get(1)?,
                cart_json: r.get(2)?,
                created_at_utc: r.get(3)?,
            })
        })
        .map_err(friendly("Could not load held sales"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load held sales"))?;
    Ok(rows)
}

/// Called after a held cart is resumed into the till (or discarded).
#[tauri::command]
pub fn delete_held_sale(db: State<Db>, actor_id: String, id: String) -> CmdResult<()> {
    let conn = db.0.lock().unwrap();
    require_active_user(&conn, &actor_id)?;
    conn.execute("DELETE FROM held_sales WHERE id = ?1", params![id])
        .map_err(friendly("Could not remove held sale"))?;
    Ok(())
}
