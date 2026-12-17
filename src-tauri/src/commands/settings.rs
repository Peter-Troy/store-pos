// This PC's settings, and the printing commands.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{log_action, require_active_user, require_admin, store_and_device};
use crate::commands::sales::load_receipt;
use crate::db::THIS_DEVICE;
use crate::sync::enqueue;
use crate::{backup, printer, receipt, Db};

#[derive(Serialize)]
pub struct Settings {
    pub store_name: String,
    pub device_name: String,
    pub receipt_prefix: String,
    pub paper_width: String, // "58" | "80"
    pub printer_name: String,
    /// Minutes the till may sit untouched before it locks. "0" = never.
    pub idle_lock_minutes: String,
    /// How often to check the cloud / retry while offline: "1" to "5".
    pub sync_interval_minutes: String,
    /// Where backup files go.
    pub backup_dir: String,
}

/// Readable by anyone signed in: the cashier screen needs the store name and
/// the idle-lock setting. Changing them is admin-only (see save_settings).
#[tauri::command]
pub fn get_settings(db: State<Db>) -> CmdResult<Settings> {
    let conn = db.0.lock().unwrap();
    let store_name: String = conn
        .query_row("SELECT name FROM stores LIMIT 1", [], |r| r.get(0))
        .map_err(friendly("Could not load settings"))?;
    let (device_name, receipt_prefix): (String, String) = conn
        .query_row(
            &format!("SELECT name, receipt_prefix FROM devices WHERE id = {THIS_DEVICE}"),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(friendly("Could not load settings"))?;

    let mut kv: HashMap<String, String> = HashMap::new();
    let mut stmt = conn
        .prepare("SELECT key, value FROM app_settings")
        .map_err(friendly("Could not load settings"))?;
    let pairs = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(friendly("Could not load settings"))?;
    for p in pairs {
        let (k, v) = p.map_err(friendly("Could not load settings"))?;
        kv.insert(k, v);
    }

    Ok(Settings {
        store_name,
        device_name,
        receipt_prefix,
        paper_width: kv
            .get("paper_width")
            .cloned()
            .unwrap_or_else(|| "58".into()),
        printer_name: kv.get("printer_name").cloned().unwrap_or_default(),
        idle_lock_minutes: kv
            .get("idle_lock_minutes")
            .cloned()
            .unwrap_or_else(|| "15".into()),
        sync_interval_minutes: kv
            .get("sync_interval_minutes")
            .cloned()
            .unwrap_or_else(|| "2".into()),
        backup_dir: backup::backup_dir(&conn).to_string_lossy().into_owned(),
    })
}

#[derive(Deserialize)]
pub struct SaveSettingsInput {
    pub store_name: String,
    pub device_name: String,
    pub receipt_prefix: String,
    pub paper_width: String,
    pub printer_name: String,
    pub idle_lock_minutes: String,
    pub sync_interval_minutes: String,
    pub backup_dir: String,
    pub actor_id: String,
}

#[tauri::command]
pub fn save_settings(db: State<Db>, input: SaveSettingsInput) -> CmdResult<()> {
    if input.store_name.trim().is_empty() {
        return Err("The store name cannot be empty.".into());
    }
    if !["58", "80"].contains(&input.paper_width.as_str()) {
        return Err("Paper width must be 58 or 80.".into());
    }
    let prefix = input.receipt_prefix.trim().to_uppercase();
    if prefix.is_empty() || prefix.len() > 6 {
        return Err("The receipt prefix should be 1 to 6 letters/numbers, e.g. PC1.".into());
    }
    let idle: i64 = input
        .idle_lock_minutes
        .trim()
        .parse()
        .map_err(|_| "Idle lock must be a number of minutes (0 for never).".to_string())?;
    if !(0..=240).contains(&idle) {
        return Err("Idle lock must be between 0 and 240 minutes.".into());
    }
    let interval: i64 = input.sync_interval_minutes.trim().parse().unwrap_or(0);
    if !(1..=5).contains(&interval) {
        return Err("The cloud check interval must be 1 to 5 minutes.".into());
    }
    let backup_dir = input.backup_dir.trim().to_string();
    if backup_dir.is_empty() {
        return Err("Please choose a folder for backup files.".into());
    }
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &input.actor_id)?;

    // Only after the admin check: this creates a folder on the PC's disk, so
    // it must not be reachable by someone who is not allowed to save settings.
    // Not in the test shop: it ignores this setting and always uses its own
    // backups folder, so a folder made here would never be used.
    if !crate::mode::is_test() {
        std::fs::create_dir_all(&backup_dir)
            .map_err(|e| format!("Cannot use {backup_dir} as the backup folder: {e}"))?;
    }

    // Two PCs with the same prefix would print the same receipt numbers.
    // Other PCs' prefixes are known here once they have synced.
    let clash: Option<String> = conn
        .query_row(
            &format!("SELECT name FROM devices WHERE receipt_prefix = ?1 AND id != {THIS_DEVICE}"),
            params![prefix],
            |r| r.get(0),
        )
        .ok();
    if let Some(other) = clash {
        return Err(format!(
            "The PC \"{other}\" already uses receipt prefix {prefix}. Pick another, e.g. PC2."
        ));
    }

    let tx = conn
        .unchecked_transaction()
        .map_err(friendly("Could not save settings"))?;
    let (store_id, device_id) = store_and_device(&tx)?;
    tx.execute(
        "UPDATE stores SET name = ?1 WHERE id = ?2",
        params![input.store_name.trim(), store_id],
    )
    .map_err(friendly("Could not save settings"))?;
    tx.execute(
        "UPDATE devices SET name = ?1, receipt_prefix = ?2 WHERE id = ?3",
        params![input.device_name.trim(), prefix, device_id],
    )
    .map_err(friendly("Could not save settings"))?;
    enqueue(&tx, "stores", &store_id)?;
    enqueue(&tx, "devices", &device_id)?;
    tx.commit().map_err(friendly("Could not save settings"))?;

    for (k, v) in [
        ("paper_width", input.paper_width.clone()),
        ("printer_name", input.printer_name.clone()),
        ("idle_lock_minutes", idle.to_string()),
        ("sync_interval_minutes", interval.to_string()),
        ("backup_dir", backup_dir.clone()),
    ] {
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v],
        )
        .map_err(friendly("Could not save settings"))?;
    }
    log_action(
        &conn,
        Some(&input.actor_id),
        "settings_change",
        &json!({ "store": input.store_name.trim(), "paper_width": input.paper_width }),
    )?;
    Ok(())
}

/// The version of Store POS running on this PC, for the login and Settings screens.
#[tauri::command]
pub fn app_version(app: tauri::AppHandle) -> String {
    // The installed version; the same as db::APP_VERSION (Cargo.toml).
    app.package_info().version.to_string()
}

// ---- Appearance: light or dark ------------------------------------------------
//
// Kept in app_settings, which is never synced, so each PC has its own look.
// "match" means follow this PC's own Windows setting.

const THEMES: [&str; 3] = ["light", "dark", "match"];

/// Open to everyone, with no session: the login screen is drawn before
/// anybody has signed in and must already be the right colour.
#[tauri::command]
pub fn get_theme(db: State<Db>) -> CmdResult<String> {
    let conn = db.0.lock().unwrap();
    Ok(crate::sync::get_setting(&conn, "theme")
        .filter(|t| THEMES.contains(&t.as_str()))
        .unwrap_or_else(|| "light".into()))
}

/// Change this PC's look. Admin only, like every other setting.
#[tauri::command]
pub fn set_theme(db: State<Db>, actor_id: String, theme: String) -> CmdResult<()> {
    if !THEMES.contains(&theme.as_str()) {
        return Err("Choose Light, Dark or Match Windows.".into());
    }
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    crate::sync::set_setting(&conn, "theme", &theme)
        .map_err(friendly("Could not save the appearance"))?;
    log_action(
        &conn,
        Some(&actor_id),
        "settings_change",
        &json!({ "theme": theme }),
    )?;
    Ok(())
}

/// Whether Store POS opens by itself when this Windows user signs in.
/// Stored by Windows (per user), not in the database, so it is per PC.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub fn get_start_with_windows(app: tauri::AppHandle) -> CmdResult<bool> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch()
        .is_enabled()
        .map_err(|e| format!("Could not check the start-with-Windows setting: {e}"))
}

/// Android (Step 7): there is no "start with Windows". The tablet uses
/// Android's screen pinning instead, so the switch always reads "off".
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub fn get_start_with_windows(_app: tauri::AppHandle) -> CmdResult<bool> {
    Ok(false)
}

/// Android (Step 7): refused, with the reason. Nothing is changed.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[tauri::command]
pub fn set_start_with_windows(
    _db: State<Db>,
    _app: tauri::AppHandle,
    _actor_id: String,
    _enabled: bool,
) -> CmdResult<()> {
    Err(
        "Start with Windows is only on the PC. On a tablet, use Android's screen pinning instead."
            .into(),
    )
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[tauri::command]
pub fn set_start_with_windows(
    db: State<Db>,
    app: tauri::AppHandle,
    actor_id: String,
    enabled: bool,
) -> CmdResult<()> {
    use tauri_plugin_autostart::ManagerExt;
    // Windows would start the plain app (the REAL shop) anyway, but a test
    // shop should not touch this PC's start-up at all.
    if crate::mode::is_test() {
        return Err("Start with Windows is set from the real shop, not the test shop.".into());
    }
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| format!("Windows did not accept the change: {e}"))?;
    log_action(
        &conn,
        Some(&actor_id),
        "settings_change",
        &json!({ "start_with_windows": enabled }),
    )?;
    Ok(())
}

/// Names of the printers Windows knows about, for the Settings screen.
///
/// `async` matters here: asking Windows for printers can take a few seconds,
/// and a plain (sync) command would run on the app's main thread and freeze
/// the whole window while it waits. Async commands run on a background
/// thread, so the screen appears instantly and the list fills in when ready.
#[tauri::command]
pub async fn list_printers() -> CmdResult<Vec<String>> {
    printer::list_printers()
}

/// Plain-text version of the receipt, shown in the checkout summary modal.
#[tauri::command]
pub fn receipt_preview(db: State<Db>, actor_id: String, sale_id: String) -> CmdResult<String> {
    let conn = db.0.lock().unwrap();
    require_active_user(&conn, &actor_id)?;
    let r = load_receipt(&conn, &sale_id)?;
    let width = paper_chars(&conn);
    Ok(receipt::receipt_text(&r, width))
}

/// Build the ESC/POS bytes for a sale and send them straight to the printer.
/// Async for the same reason as list_printers: a slow or jammed printer must
/// never freeze the till. Note the DB lock is released before printing starts.
#[tauri::command]
pub async fn print_receipt(db: State<'_, Db>, actor_id: String, sale_id: String) -> CmdResult<()> {
    let (printer_name, bytes) = {
        let conn = db.0.lock().unwrap();
        require_active_user(&conn, &actor_id)?;
        let r = load_receipt(&conn, &sale_id)?;
        let width = paper_chars(&conn);
        let printer_name = setting(&conn, "printer_name");
        if printer_name.is_empty() {
            return Err("No printer chosen yet. Pick one in Settings.".into());
        }
        (printer_name, receipt::receipt_escpos(&r, width))
    }; // lock dropped here, before the (possibly slow) print
    printer::print_raw(&printer_name, &bytes)
}

/// Settings screen "Test print": a short slip to confirm printer + width.
#[tauri::command]
pub async fn test_print(
    db: State<'_, Db>,
    actor_id: String,
    printer_name: String,
    paper_width: String,
) -> CmdResult<()> {
    let bytes = {
        let conn = db.0.lock().unwrap();
        require_active_user(&conn, &actor_id)?;
        let store_name: String = conn
            .query_row("SELECT name FROM stores LIMIT 1", [], |r| r.get(0))
            .unwrap_or_else(|_| "Store POS".into());
        let width = if paper_width == "80" { 48 } else { 32 };
        receipt::test_slip(&store_name, width)
    };
    printer::print_raw(&printer_name, &bytes)
}

fn setting(conn: &rusqlite::Connection, key: &str) -> String {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .unwrap_or_default()
}

/// 58mm paper fits 32 characters per line (Font A); 80mm fits 48.
fn paper_chars(conn: &rusqlite::Connection) -> usize {
    if setting(conn, "paper_width") == "80" {
        48
    } else {
        32
    }
}
