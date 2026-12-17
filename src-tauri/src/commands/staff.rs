// Staff accounts. Admin only, every change written to the activity log.
//
// There is no delete. Old receipts and the activity log must keep naming who
// made each sale, so accounts are deactivated instead — the same rule the
// brief sets for items. A deactivated account cannot log in on any PC.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{hash_pin, log_action, require_admin, validate_pin_format};
use crate::sync::enqueue;
use crate::util::{new_id, now_utc};
use crate::Db;

#[derive(Serialize)]
pub struct StaffRow {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub active: bool,
    /// False for Step 2 placeholder accounts that can never log in until an
    /// admin sets a PIN for them.
    pub has_pin: bool,
    pub last_login_at_utc: Option<String>,
}

#[derive(Serialize)]
pub struct ActiveSession {
    pub user_id: String,
    pub display_name: String,
    pub role: String,
    pub device_name: String,
    pub started_at_utc: String,
}

#[derive(Deserialize)]
pub struct SaveStaffInput {
    pub id: Option<String>, // None = create
    pub display_name: String,
    pub username: String,
    pub role: String,
    /// On create this is required. On edit, None means "leave the PIN alone".
    pub pin: Option<String>,
    pub actor_id: String,
}

#[tauri::command]
pub async fn list_staff(db: State<'_, Db>, actor_id: String) -> CmdResult<Vec<StaffRow>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, username, display_name, role, active, pin_hash IS NOT NULL,
                    last_login_at_utc
             FROM users
             ORDER BY active DESC, CASE role WHEN 'admin' THEN 0 ELSE 1 END, display_name",
        )
        .map_err(friendly("Could not load the staff list"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(StaffRow {
                id: r.get(0)?,
                username: r.get(1)?,
                display_name: r.get(2)?,
                role: r.get(3)?,
                active: r.get::<_, i64>(4)? != 0,
                has_pin: r.get::<_, i64>(5)? != 0,
                last_login_at_utc: r.get(6)?,
            })
        })
        .map_err(friendly("Could not load the staff list"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load the staff list"))?;
    Ok(rows)
}

#[tauri::command]
pub async fn save_staff(db: State<'_, Db>, input: SaveStaffInput) -> CmdResult<String> {
    let display_name = input.display_name.trim().to_string();
    let username = input.username.trim().to_lowercase();
    if display_name.is_empty() {
        return Err("Please type the person's name.".into());
    }
    if username.is_empty() || username.contains(' ') {
        return Err("The username cannot be empty or contain spaces.".into());
    }
    if !["admin", "cashier"].contains(&input.role.as_str()) {
        return Err("Role must be admin or cashier.".into());
    }
    // Hash before taking the database lock: Argon2 is deliberately slow.
    let new_hash = match &input.pin {
        Some(pin) => {
            validate_pin_format(pin)?;
            Some(hash_pin(pin)?)
        }
        None => None,
    };
    if input.id.is_none() && new_hash.is_none() {
        return Err("A new staff member needs a PIN.".into());
    }

    let mut guard = db.0.lock().unwrap();
    let tx = guard
        .transaction()
        .map_err(friendly("Could not save staff"))?;
    require_admin(&tx, &input.actor_id)?;

    // Usernames identify people in the activity log, so they must be unique.
    let clash: bool = tx
        .prepare("SELECT 1 FROM users WHERE username = ?1 AND id != COALESCE(?2, '')")
        .and_then(|mut s| s.exists(params![username, input.id]))
        .map_err(friendly("Could not save staff"))?;
    if clash {
        return Err(format!("The username \"{username}\" is already taken."));
    }

    let id = match &input.id {
        Some(id) => {
            // Never let the store end up with nobody who can administer it.
            let was_admin: bool = tx
                .query_row("SELECT role FROM users WHERE id = ?1", params![id], |r| {
                    r.get::<_, String>(0)
                })
                .map_err(|_| "That staff member no longer exists.".to_string())?
                == "admin";
            if was_admin && input.role != "admin" && usable_admin_count(&tx, Some(id))? == 0 {
                return Err(
                    "This is the only admin who can log in. Make someone else an admin first."
                        .into(),
                );
            }

            tx.execute(
                "UPDATE users SET display_name = ?1, username = ?2, role = ?3,
                   version = version + 1 WHERE id = ?4",
                params![display_name, username, input.role, id],
            )
            .map_err(friendly("Could not save staff"))?;
            if let Some(hash) = &new_hash {
                tx.execute(
                    "UPDATE users SET pin_hash = ?1 WHERE id = ?2",
                    params![hash, id],
                )
                .map_err(friendly("Could not save staff"))?;
            }
            log_action(
                &tx,
                Some(&input.actor_id),
                "user_edit",
                &json!({ "user_id": id, "username": username, "role": input.role,
                         "pin_changed": new_hash.is_some() }),
            )?;
            id.clone()
        }
        None => {
            let store_id: String = tx
                .query_row("SELECT id FROM stores LIMIT 1", [], |r| r.get(0))
                .map_err(friendly("Could not save staff"))?;
            let id = new_id();
            tx.execute(
                "INSERT INTO users (id, store_id, username, display_name, role, pin_hash, active, created_at_utc)
                 VALUES (?1,?2,?3,?4,?5,?6,1,?7)",
                params![id, store_id, username, display_name, input.role, new_hash, now_utc()],
            )
            .map_err(friendly("Could not save staff"))?;
            log_action(
                &tx,
                Some(&input.actor_id),
                "user_create",
                &json!({ "user_id": id, "username": username, "role": input.role }),
            )?;
            id
        }
    };

    enqueue(&tx, "users", &id)?;
    tx.commit().map_err(friendly("Could not save staff"))?;
    Ok(id)
}

#[tauri::command]
pub async fn set_staff_active(
    db: State<'_, Db>,
    actor_id: String,
    user_id: String,
    active: bool,
    reason: Option<String>,
) -> CmdResult<()> {
    let mut guard = db.0.lock().unwrap();
    let tx = guard
        .transaction()
        .map_err(friendly("Could not update staff"))?;
    require_admin(&tx, &actor_id)?;

    if !active {
        if actor_id == user_id {
            return Err("You cannot deactivate your own account while using it.".into());
        }
        if usable_admin_count(&tx, Some(&user_id))? == 0 {
            return Err(
                "This is the only admin who can log in. Make someone else an admin first.".into(),
            );
        }
    }

    tx.execute(
        "UPDATE users SET active = ?1, deactivated_at_utc = ?2, version = version + 1
         WHERE id = ?3",
        params![
            active as i64,
            if active { None } else { Some(now_utc()) },
            user_id
        ],
    )
    .map_err(friendly("Could not update staff"))?;
    enqueue(&tx, "users", &user_id)?;

    // Someone who can no longer log in should not stay "signed in" anywhere.
    if !active {
        let open: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM device_sessions WHERE user_id = ?1 AND ended_at_utc IS NULL",
                )
                .map_err(friendly("Could not update staff"))?;
            let ids = stmt
                .query_map(params![user_id], |r| r.get(0))
                .map_err(friendly("Could not update staff"))?
                .collect::<Result<Vec<String>, _>>()
                .map_err(friendly("Could not update staff"))?;
            ids
        };
        for session_id in open {
            tx.execute(
                "UPDATE device_sessions SET ended_at_utc = ?1, end_reason = 'logout' WHERE id = ?2",
                params![now_utc(), session_id],
            )
            .map_err(friendly("Could not update staff"))?;
            enqueue(&tx, "device_sessions", &session_id)?;
        }
    }

    log_action(
        &tx,
        Some(&actor_id),
        if active {
            "user_reactivate"
        } else {
            "user_deactivate"
        },
        &json!({ "user_id": user_id, "reason": reason.unwrap_or_default() }),
    )?;
    tx.commit().map_err(friendly("Could not update staff"))?;
    Ok(())
}

/// An admin setting someone else's PIN, for the "I forgot my PIN" case.
#[tauri::command]
pub async fn reset_pin(
    db: State<'_, Db>,
    actor_id: String,
    user_id: String,
    new_pin: String,
) -> CmdResult<()> {
    validate_pin_format(&new_pin)?;
    let hash = hash_pin(&new_pin)?;

    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let changed = conn
        .execute(
            "UPDATE users SET pin_hash = ?1, version = version + 1 WHERE id = ?2",
            params![hash, user_id],
        )
        .map_err(friendly("Could not reset the PIN"))?;
    if changed == 0 {
        return Err("That staff member no longer exists.".into());
    }
    enqueue(&conn, "users", &user_id)?;
    log_action(
        &conn,
        Some(&actor_id),
        "pin_change",
        &json!({ "user_id": user_id, "by_admin": true }),
    )?;
    Ok(())
}

/// Who is signed in right now, on every PC this one has synced with.
/// Another PC's entry is only as fresh as its last sync.
#[tauri::command]
pub async fn active_sessions(db: State<'_, Db>, actor_id: String) -> CmdResult<Vec<ActiveSession>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let mut stmt = conn
        .prepare(
            "SELECT u.id, u.display_name, u.role, d.name, s.started_at_utc
             FROM device_sessions s
             JOIN users u ON u.id = s.user_id
             JOIN devices d ON d.id = s.device_id
             WHERE s.ended_at_utc IS NULL
             ORDER BY s.started_at_utc DESC",
        )
        .map_err(friendly("Could not load sessions"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ActiveSession {
                user_id: r.get(0)?,
                display_name: r.get(1)?,
                role: r.get(2)?,
                device_name: r.get(3)?,
                started_at_utc: r.get(4)?,
            })
        })
        .map_err(friendly("Could not load sessions"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load sessions"))?;
    Ok(rows)
}

/// How many active admins with a PIN would remain if `excluding` were removed.
/// Guards against locking everyone out of administration.
fn usable_admin_count(conn: &Connection, excluding: Option<&str>) -> CmdResult<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM users
         WHERE role = 'admin' AND active = 1 AND pin_hash IS NOT NULL
           AND id != COALESCE(?1, '')",
        params![excluding],
        |r| r.get(0),
    )
    .map_err(friendly("Could not check the admin list"))
}
