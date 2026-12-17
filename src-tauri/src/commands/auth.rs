// Logging in and out, and the one-time setup of a new PC.
//
// Everything here works with no internet: accounts and their scrambled PINs
// live in this PC's own database. Cloud sync (Step 4) only copies them
// between tills; it is never consulted to let someone in.
//
// These commands are `async` on purpose. Argon2 deliberately takes ~100ms to
// check a PIN (that slowness is what protects the PINs if the database file
// is ever copied), and a plain command would run that on the app's main
// thread and freeze the window.

use rusqlite::params;
use serde::Serialize;
use serde_json::json;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{
    hash_pin, log_action, require_active_user, store_and_device, validate_pin_format, verify_pin,
};
use crate::db::THIS_DEVICE;
use crate::sync::{enqueue, set_setting, SyncShared};
use crate::util::{new_id, now_utc};
use crate::Db;

#[derive(Serialize)]
pub struct SetupStatus {
    /// True when no active admin has a PIN yet, i.e. nobody can log in.
    pub needs_setup: bool,
    pub store_name: String,
    pub device_name: String,
    pub receipt_prefix: String,
    /// True when the app was started as the TEST shop (see mode.rs). The
    /// screen shows its banner and test-only buttons from this.
    pub test_mode: bool,
    /// True when the REAL shop is running on a test shop's data (a file
    /// copied over by hand). Cloud sync is locked; the screen says so loudly.
    pub test_data_in_real_shop: bool,
}

#[derive(Serialize)]
pub struct Session {
    pub session_id: String,
    pub user_id: String,
    pub username: String,
    pub display_name: String,
    pub role: String,
}

#[derive(Serialize)]
pub struct LoginUser {
    pub id: String,
    pub display_name: String,
    pub role: String,
}

/// Does this PC still need its one-time setup?
#[tauri::command]
pub async fn setup_status(db: State<'_, Db>) -> CmdResult<SetupStatus> {
    let conn = db.0.lock().unwrap();
    let has_admin: bool = conn
        .prepare("SELECT 1 FROM users WHERE role = 'admin' AND active = 1 AND pin_hash IS NOT NULL")
        .and_then(|mut s| s.exists([]))
        .map_err(friendly("Could not check the setup state"))?;
    let store_name: String = conn
        .query_row("SELECT name FROM stores LIMIT 1", [], |r| r.get(0))
        .map_err(friendly("Could not read the store"))?;
    let (device_name, receipt_prefix): (String, String) = conn
        .query_row(
            &format!("SELECT name, receipt_prefix FROM devices WHERE id = {THIS_DEVICE}"),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(friendly("Could not read this PC's details"))?;
    Ok(SetupStatus {
        needs_setup: !has_admin,
        store_name,
        device_name,
        receipt_prefix,
        test_mode: crate::mode::is_test(),
        test_data_in_real_shop: crate::mode::test_data_in_real_shop(),
    })
}

/// One-time setup: name the store, name this PC, and create the first admin.
///
/// If a user with that username already exists but has no PIN (the Step 2
/// placeholder accounts), that row is adopted rather than refused — the
/// username is unique, and keeping the row means any sales already attached
/// to it stay intact.
#[tauri::command]
pub async fn first_run_setup(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    store_name: String,
    device_name: String,
    receipt_prefix: String,
    display_name: String,
    username: String,
    pin: String,
) -> CmdResult<Session> {
    let store_name = store_name.trim().to_string();
    let device_name = device_name.trim().to_string();
    let receipt_prefix = receipt_prefix.trim().to_uppercase();
    let display_name = display_name.trim().to_string();
    let username = username.trim().to_lowercase();

    if store_name.is_empty() {
        return Err("Please type the store name.".into());
    }
    if display_name.is_empty() {
        return Err("Please type the admin's name.".into());
    }
    if username.is_empty() || username.contains(' ') {
        return Err("The username cannot be empty or contain spaces.".into());
    }
    if receipt_prefix.is_empty() || receipt_prefix.len() > 6 {
        return Err("The receipt prefix should be 1 to 6 letters or numbers, e.g. PC1.".into());
    }
    validate_pin_format(&pin)?;

    let hash = hash_pin(&pin)?;
    let mut guard = db.0.lock().unwrap();

    // Setup is a one-time thing. The same test setup_status uses: once an
    // active admin has a PIN, this PC is set up, and this command must no
    // longer be able to add another admin or rename the store. Without this
    // it is an unguarded way in, because it needs no actor and no PIN.
    let has_admin: bool = guard
        .prepare("SELECT 1 FROM users WHERE role = 'admin' AND active = 1 AND pin_hash IS NOT NULL")
        .and_then(|mut s| s.exists([]))
        .unwrap_or(true);
    if has_admin {
        return Err(
            "This PC is already set up. Log in as an admin to add staff or change the store name."
                .into(),
        );
    }

    let tx = guard.transaction().map_err(friendly("Setup failed"))?;

    let (store_id, device_id) = store_and_device(&tx)?;
    tx.execute(
        "UPDATE stores SET name = ?1 WHERE id = ?2",
        params![store_name, store_id],
    )
    .map_err(friendly("Setup failed"))?;
    tx.execute(
        "UPDATE devices SET name = ?1, receipt_prefix = ?2 WHERE id = ?3",
        params![device_name, receipt_prefix, device_id],
    )
    .map_err(friendly("Setup failed"))?;
    enqueue(&tx, "stores", &store_id)?;
    enqueue(&tx, "devices", &device_id)?;
    reset_cloud_for_new_store(&tx, cfg!(target_os = "android"))
        .map_err(friendly("Setup failed"))?;

    // Adopt an existing PIN-less row with this username, or create a new one.
    let existing: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT id, pin_hash FROM users WHERE username = ?1",
            params![username],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    let user_id = match existing {
        Some((_, Some(_))) => {
            return Err(format!("The username \"{username}\" is already taken."));
        }
        Some((id, None)) => {
            tx.execute(
                "UPDATE users SET display_name = ?1, role = 'admin', pin_hash = ?2,
                   active = 1, created_at_utc = COALESCE(created_at_utc, ?3),
                   version = version + 1
                 WHERE id = ?4",
                params![display_name, hash, now_utc(), id],
            )
            .map_err(friendly("Setup failed"))?;
            id
        }
        None => {
            let id = new_id();
            tx.execute(
                "INSERT INTO users (id, store_id, username, display_name, role, pin_hash, active, created_at_utc)
                 VALUES (?1,?2,?3,?4,'admin',?5,1,?6)",
                params![id, store_id, username, display_name, hash, now_utc()],
            )
            .map_err(friendly("Setup failed"))?;
            id
        }
    };
    enqueue(&tx, "users", &user_id)?;

    let session = open_session(&tx, &user_id)?;
    log_action(
        &tx,
        Some(&user_id),
        "first_run_setup",
        &json!({ "device": device_name }),
    )?;
    tx.commit().map_err(friendly("Setup failed"))?;
    // The short-lived cloud pass held in memory goes with the saved sign-in.
    // The database lock is still held here, so the background sync cannot start
    // a round on the new store before the pass is gone. (This does not stop a
    // sign-in request that is still waiting for the cloud's reply.)
    shared.forget_token();
    Ok(session)
}

/// A NEW store starts with no cloud sign-in. One can be left behind when
/// someone signs in under "Join a store", backs out, and sets up a new store
/// instead. Kept, it would make this device look signed in without ever having
/// linked this store to that account. An admin signs in again under Settings →
/// Cloud sync, which does the linking and its checks.
///
/// The cloud is also optional on a tablet: a new store made there starts with
/// cloud sync off, until an admin turns it on (which queues everything already
/// on the tablet for upload). A PC keeps the database's own starting choice.
///
/// A successful join or restore does not need this setup. (A join whose first
/// download failed still shows the setup screen, so it can end up here.)
fn reset_cloud_for_new_store(conn: &rusqlite::Connection, tablet: bool) -> rusqlite::Result<()> {
    conn.execute(crate::db::STRIP_CLOUD_SIGN_IN, [])?;
    if tablet {
        set_setting(conn, "sync_env", "off")?;
    }
    Ok(())
}

/// The people who can be picked on the login screen: active, and with a PIN.
#[tauri::command]
pub async fn list_login_users(db: State<'_, Db>) -> CmdResult<Vec<LoginUser>> {
    let conn = db.0.lock().unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, display_name, role FROM users
             WHERE active = 1 AND pin_hash IS NOT NULL
             ORDER BY CASE role WHEN 'admin' THEN 0 ELSE 1 END, display_name",
        )
        .map_err(friendly("Could not load the staff list"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(LoginUser {
                id: r.get(0)?,
                display_name: r.get(1)?,
                role: r.get(2)?,
            })
        })
        .map_err(friendly("Could not load the staff list"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load the staff list"))?;
    Ok(rows)
}

/// Check a PIN and, if it is right, start a session on this PC.
#[tauri::command]
pub async fn login(db: State<'_, Db>, user_id: String, pin: String) -> CmdResult<Session> {
    let mut guard = db.0.lock().unwrap();
    let tx = guard.transaction().map_err(friendly("Login failed"))?;

    let (active, stored): (i64, Option<String>) = tx
        .query_row(
            "SELECT active, pin_hash FROM users WHERE id = ?1",
            params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| "That account no longer exists.".to_string())?;

    if active == 0 {
        return Err("That account has been deactivated. Ask an admin.".into());
    }
    let stored =
        stored.ok_or("That account has no PIN yet. Ask an admin to set one.".to_string())?;

    // No limit on retries (the owner's choice). Each wrong PIN is still
    // logged, and committed before returning so the record survives.
    if !verify_pin(&pin, &stored) {
        log_action(&tx, Some(&user_id), "failed_login", &json!({}))?;
        tx.commit().map_err(friendly("Login failed"))?;
        return Err("Wrong PIN. Please try again.".into());
    }

    tx.execute(
        "UPDATE users SET last_login_at_utc = ?1 WHERE id = ?2",
        params![now_utc(), user_id],
    )
    .map_err(friendly("Login failed"))?;
    enqueue(&tx, "users", &user_id)?;

    let session = open_session(&tx, &user_id)?;
    log_action(&tx, Some(&user_id), "login", &json!({}))?;
    tx.commit().map_err(friendly("Login failed"))?;
    Ok(session)
}

/// End a session. `reason` is 'logout', 'idle_lock', 'manual_lock' or 'app_closed'.
/// 'manual_lock' is a deliberate "lock the screen" by the cashier, kept apart
/// from 'idle_lock' so the activity log shows who stepped away on purpose.
#[tauri::command]
pub async fn logout(db: State<'_, Db>, session_id: String, reason: String) -> CmdResult<()> {
    let reason = if ["logout", "idle_lock", "manual_lock", "app_closed"].contains(&reason.as_str())
    {
        reason
    } else {
        "logout".to_string()
    };
    let conn = db.0.lock().unwrap();
    let user_id: Option<String> = conn
        .query_row(
            "SELECT user_id FROM device_sessions WHERE id = ?1",
            params![session_id],
            |r| r.get(0),
        )
        .ok();
    conn.execute(
        "UPDATE device_sessions SET ended_at_utc = ?1, end_reason = ?2
         WHERE id = ?3 AND ended_at_utc IS NULL",
        params![now_utc(), reason, session_id],
    )
    .map_err(friendly("Could not log out cleanly"))?;
    enqueue(&conn, "device_sessions", &session_id)?;
    log_action(
        &conn,
        user_id.as_deref(),
        "logout",
        &json!({ "reason": reason }),
    )?;
    Ok(())
}

/// Someone changing their own PIN. Needs the current PIN, so a till left
/// unattended cannot be hijacked.
#[tauri::command]
pub async fn change_pin(
    db: State<'_, Db>,
    user_id: String,
    current_pin: String,
    new_pin: String,
) -> CmdResult<()> {
    validate_pin_format(&new_pin)?;
    let new_hash = hash_pin(&new_pin)?;

    let conn = db.0.lock().unwrap();
    require_active_user(&conn, &user_id)?;
    let stored: Option<String> = conn
        .query_row(
            "SELECT pin_hash FROM users WHERE id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .map_err(friendly("Could not change the PIN"))?;
    let stored = stored.ok_or("You have no PIN set yet. Ask an admin.".to_string())?;
    if !verify_pin(&current_pin, &stored) {
        // Every failed PIN check is recorded, the same as a failed login.
        // Written outside any transaction, so the record always survives.
        let _ = log_action(&conn, Some(&user_id), "failed_pin_change", &json!({}));
        return Err("Your current PIN is wrong.".into());
    }

    conn.execute(
        "UPDATE users SET pin_hash = ?1, version = version + 1 WHERE id = ?2",
        params![new_hash, user_id],
    )
    .map_err(friendly("Could not change the PIN"))?;
    enqueue(&conn, "users", &user_id)?;
    log_action(
        &conn,
        Some(&user_id),
        "pin_change",
        &json!({ "self": true }),
    )?;
    Ok(())
}

/// Record that this person is now signed in on this PC.
fn open_session(conn: &rusqlite::Connection, user_id: &str) -> CmdResult<Session> {
    let (store_id, device_id) = store_and_device(conn)?;
    let session_id = new_id();
    conn.execute(
        "INSERT INTO device_sessions (id, store_id, device_id, user_id, started_at_utc)
         VALUES (?1,?2,?3,?4,?5)",
        params![session_id, store_id, device_id, user_id, now_utc()],
    )
    .map_err(friendly("Could not start the session"))?;
    enqueue(conn, "device_sessions", &session_id)?;

    let (username, display_name, role): (String, String, String) = conn
        .query_row(
            "SELECT username, display_name, role FROM users WHERE id = ?1",
            params![user_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(friendly("Could not start the session"))?;

    Ok(Session {
        session_id,
        user_id: user_id.to_string(),
        username,
        display_name,
        role,
    })
}

#[cfg(test)]
mod new_store_cloud_tests {
    use super::*;
    use crate::sync::{current_env, get_setting};
    use crate::testing::TestDb;

    #[test]
    fn a_new_tablet_store_starts_with_the_cloud_off() {
        let db = TestDb::new();
        reset_cloud_for_new_store(&db.conn, true).unwrap();
        assert_eq!(current_env(&db.conn), "off");
    }

    #[test]
    fn a_new_pc_store_keeps_the_starting_choice() {
        let db = TestDb::new();
        let before = current_env(&db.conn);
        reset_cloud_for_new_store(&db.conn, false).unwrap();
        assert_eq!(current_env(&db.conn), before);
        assert_eq!(before, "test", "migration 003's starting choice");
    }

    #[test]
    fn a_new_store_drops_a_sign_in_left_over_from_join_a_store() {
        for tablet in [true, false] {
            let db = TestDb::new();
            let keys = [
                "cloud_refresh_test",
                "cloud_email_test",
                "cloud_refresh_live",
                "cloud_email_live",
            ];
            for key in keys {
                set_setting(&db.conn, key, "left over").unwrap();
            }
            reset_cloud_for_new_store(&db.conn, tablet).unwrap();
            for key in keys {
                assert_eq!(get_setting(&db.conn, key), None, "{key}, tablet: {tablet}");
            }
            // Only the sign-in goes: other settings stay.
            assert_eq!(
                get_setting(&db.conn, "this_device_id"),
                Some(db.device_id.clone())
            );
        }
    }
}
