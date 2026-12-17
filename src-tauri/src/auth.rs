// PIN hashing and the permission guards.
//
// The important idea here: until Step 3 the screens merely *hid* admin
// buttons while the engine believed whatever user id it was handed. Now
// every sensitive command calls one of the require_* guards below, which
// check the acting user's role in the database. Hiding a button is a
// convenience; this is the actual rule.

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use rusqlite::{params, Connection};

use crate::db::THIS_DEVICE;
use crate::sync::enqueue;
use crate::util::{new_id, now_utc};

/// Who is acting, once the engine has confirmed they really are that person.
/// (Callers already hold the id they asked about, so it is not repeated here.)
#[derive(Clone)]
pub struct UserCtx {
    pub display_name: String,
    pub role: String,
}

impl UserCtx {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

// ---- PIN handling ----------------------------------------------------------

/// Rules for a NEW PIN, in plain terms for the person typing it.
///
/// Exactly 6 digits (owner's decision, 2026-11-14). No other strength rules:
/// 123456 is accepted, and wrong PINs can be retried without limit, both
/// traded deliberately for speed at the counter. Every wrong PIN is still
/// written to the activity log.
///
/// Only called when a PIN is created or changed — never at login or approval.
/// PINs set before the 6-digit rule (4 or 5 digits) must keep working, or the
/// only admin could be locked out of the till.
pub fn validate_pin_format(pin: &str) -> Result<(), String> {
    if pin.len() != 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err("The PIN must be exactly 6 numbers.".into());
    }
    Ok(())
}

/// Scramble a PIN for storage. The result can be checked against a typed PIN
/// but can never be turned back into the PIN itself.
pub fn hash_pin(pin: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(pin.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| "Could not save the PIN securely.".to_string())
}

/// Check a typed PIN against a stored hash. Any malformed hash fails closed.
pub fn verify_pin(pin: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(pin.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

// ---- Guards ----------------------------------------------------------------

/// The acting user must exist and still be active.
pub fn require_active_user(conn: &Connection, user_id: &str) -> Result<UserCtx, String> {
    conn.query_row(
        "SELECT display_name, role FROM users WHERE id = ?1 AND active = 1",
        params![user_id],
        |r| {
            Ok(UserCtx {
                display_name: r.get(0)?,
                role: r.get(1)?,
            })
        },
    )
    .map_err(|_| "Your account is no longer active. Please log in again.".to_string())
}

/// The acting user must be an active admin.
pub fn require_admin(conn: &Connection, user_id: &str) -> Result<UserCtx, String> {
    let user = require_active_user(conn, user_id)?;
    if !user.is_admin() {
        return Err("Only an admin can do this.".into());
    }
    Ok(user)
}

/// On-the-spot approval: an active admin must type their own PIN, here, now.
/// Used by voids, per the brief's "admin PIN entered on the same PC".
///
/// A wrong PIN is written to the activity log, so CALL THIS OUTSIDE any
/// transaction that might roll back: the record of a failed attempt must stay
/// even though the action it was guarding never happens.
pub fn verify_admin_pin(conn: &Connection, admin_id: &str, pin: &str) -> Result<UserCtx, String> {
    let admin = require_admin(conn, admin_id)?;
    let stored: Option<String> = conn
        .query_row(
            "SELECT pin_hash FROM users WHERE id = ?1",
            params![admin_id],
            |r| r.get(0),
        )
        .map_err(|_| "Could not check the admin PIN.".to_string())?;
    let stored = stored.ok_or("That admin has no PIN set yet.".to_string())?;

    if !verify_pin(pin, &stored) {
        let _ = log_action(
            conn,
            Some(admin_id),
            "failed_admin_pin",
            &serde_json::json!({}),
        );
        return Err("Wrong admin PIN. Please try again.".into());
    }
    Ok(admin)
}

// ---- Shared lookups and the audit trail ------------------------------------

/// This store and this PC. Every log entry records both.
pub fn store_and_device(conn: &Connection) -> Result<(String, String), String> {
    conn.query_row(
        &format!("SELECT d.store_id, d.id FROM devices d WHERE d.id = {THIS_DEVICE}"),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .map_err(|e| format!("Could not identify this PC: {e}"))
}

/// Record an action that has no other home of its own.
///
/// Sales, voids and stock movements are NOT logged here: they are already
/// first-class rows carrying who, which PC and when. Writing them twice would
/// create two sources of truth that can disagree. The Activity screen merges
/// this table with those instead.
pub fn log_action(
    conn: &Connection,
    actor_id: Option<&str>,
    action: &str,
    details: &serde_json::Value,
) -> Result<(), String> {
    let (store_id, device_id) = store_and_device(conn)?;
    let id = new_id();
    conn.execute(
        "INSERT INTO audit_log (id, store_id, device_id, actor_id, action, details, created_at_utc)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            id,
            store_id,
            device_id,
            actor_id,
            action,
            details.to_string(),
            now_utc()
        ],
    )
    .map_err(|e| format!("Could not write to the activity log: {e}"))?;
    enqueue(conn, "audit_log", &id)
}
