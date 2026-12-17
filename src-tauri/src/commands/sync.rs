// Cloud sync, backups and restore: the commands behind the status bar, the
// Settings screen and the "join an existing store" option on a new PC.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{log_action, require_admin, store_and_device};
use crate::backup;
use crate::sync::{self, enqueue, get_setting, set_setting, Cloud, SyncShared};
use crate::{Db, ReportDb};

fn check_env(env: &str) -> CmdResult<()> {
    // Every command that picks a cloud project comes through here, so this is
    // where the test shop says no in plain words. (sync::env_config refuses
    // too, underneath, in case anything ever skips this.)
    if env != "off" {
        if let Some(reason) = crate::mode::cloud_block_reason() {
            return Err(reason.into());
        }
    }
    if ["test", "live", "off"].contains(&env) {
        Ok(())
    } else {
        Err("The cloud project must be test, live or off.".into())
    }
}

// ---- Status bar ---------------------------------------------------------------

#[derive(Serialize)]
pub struct SyncStatus {
    pub env: String,
    /// Why sync cannot run yet (settings file missing, etc.), if anything.
    pub config_problem: Option<String>,
    pub signed_in: bool,
    pub cloud_email: Option<String>,
    /// None = not known yet / sync off.
    pub online: Option<bool>,
    /// Changes waiting to upload, NOT counting the stuck ones below.
    pub pending: i64,
    /// Changes the cloud has refused NEEDS_ATTENTION_AFTER times or more. Still
    /// queued and still retried (hourly), never dropped; an admin sees them,
    /// with the reason, under Settings → Cloud sync.
    pub stuck: i64,
    pub last_sync_ok_utc: Option<String>,
    pub last_error: Option<String>,
}

#[tauri::command]
pub fn sync_status(db: State<Db>, shared: State<SyncShared>) -> CmdResult<SyncStatus> {
    let (env, signed_in, cloud_email, pending, stuck, last_ok) = {
        let conn = db.0.lock().unwrap();
        let env = sync::current_env(&conn);
        let stuck = sync::count_needs_attention(&conn);
        (
            env.clone(),
            get_setting(&conn, &format!("cloud_refresh_{env}")).is_some(),
            get_setting(&conn, &format!("cloud_email_{env}")),
            sync::count_pending(&conn),
            stuck,
            get_setting(&conn, "last_sync_ok_utc"),
        )
    };
    let config_problem = if env == "off" {
        None
    } else {
        sync::env_config(&env).err()
    };
    let s = shared.0.lock().unwrap();
    Ok(SyncStatus {
        env,
        config_problem,
        signed_in,
        cloud_email,
        online: s.online,
        pending,
        stuck,
        last_sync_ok_utc: last_ok,
        last_error: s.last_error.clone(),
    })
}

/// The "Sync now" button. Anyone signed in may press it. It also retries
/// changes the cloud refused, without waiting for their next turn.
#[tauri::command]
pub async fn sync_now(db: State<'_, Db>, shared: State<'_, SyncShared>) -> CmdResult<SyncStatus> {
    sync::run_cycle(&db, &shared, true).await;
    sync_status(db, shared)
}

// ---- Signing this PC in (admin, Settings) ------------------------------------

#[derive(Deserialize)]
struct StoreRow {
    id: String,
    name: String,
}

/// Sign this PC in to the cloud and link this store to the cloud account.
#[tauri::command]
pub async fn cloud_sign_in(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    actor_id: String,
    env: String,
    email: String,
    password: String,
) -> CmdResult<SyncStatus> {
    check_env(&env)?;
    if env == "off" {
        return Err("Choose the test or live cloud project first.".into());
    }
    let (store_id, store_name) = {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
        let (store_id, _) = store_and_device(&conn)?;
        let name: String = conn
            .query_row(
                "SELECT name FROM stores WHERE id = ?1",
                params![store_id],
                |r| r.get(0),
            )
            .map_err(friendly("Could not read the store"))?;
        (store_id, name)
    };

    // The sign-in is checked and the store linked BEFORE it is saved. If any
    // step fails (a wrong account, or the internet dropping halfway), nothing
    // is saved, so this PC never counts as signed in to an account it was not
    // linked to, and the background sync never uses it.
    let pending = sync::start_sign_in(&shared, &env, &email, &password).await?;
    let cloud = pending.cloud()?;

    // If this account already holds a DIFFERENT store, this PC was set up on its
    // own instead of joining. Linking it would create a second, separate store.
    let stores: Vec<StoreRow> = cloud
        .rpc("list_my_stores", json!({}))
        .await
        .map_err(|e| e.message())?;
    if !stores.is_empty() && !stores.iter().any(|s| s.id == store_id) {
        return Err(format!(
            "This cloud account already belongs to the store \"{}\", which is not the store on this PC (\"{store_name}\"). \
             This PC was set up separately. To share data with that store, this PC must join it as a new PC \
             (start from an empty database and choose \"Join a store that already uses Store POS\").",
            stores[0].name
        ));
    }

    cloud
        .rpc::<Value>("claim_store", json!({ "p_store_id": store_id }))
        .await
        .map_err(|e| e.message())?;
    // Only now is it saved. Refused if the store on this PC changed meanwhile
    // (a restore, say), or someone switched project or signed out.
    pending.save(&db, &shared, |conn| {
        let (now_store, _) = store_and_device(conn)?;
        if now_store == store_id {
            Ok(())
        } else {
            Err("This PC's data changed while it was signing in. Please sign in again.".into())
        }
    })?;
    {
        let conn = db.0.lock().unwrap();
        set_setting(&conn, "sync_env", &env)
            .map_err(friendly("Could not save the cloud project"))?;
        log_action(
            &conn,
            Some(&actor_id),
            "cloud_sign_in",
            &json!({ "env": env, "email": email.trim() }),
        )?;
    }
    sync::run_cycle(&db, &shared, false).await;
    sync_status(db, shared)
}

#[tauri::command]
pub fn cloud_sign_out(db: State<Db>, shared: State<SyncShared>, actor_id: String) -> CmdResult<()> {
    let env = {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
        log_action(&conn, Some(&actor_id), "cloud_sign_out", &json!({}))?;
        sync::current_env(&conn)
    };
    sync::sign_out(&db, &shared, &env);
    Ok(())
}

/// Switch between the test project, the live project, or no cloud at all.
/// Each project keeps its own sign-in. Switching projects starts that
/// project's downloads from the beginning.
#[tauri::command]
pub fn set_sync_env(
    db: State<Db>,
    shared: State<SyncShared>,
    actor_id: String,
    env: String,
) -> CmdResult<()> {
    check_env(&env)?;
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    if sync::current_env(&conn) == env {
        return Ok(());
    }
    set_setting(&conn, "sync_env", &env).map_err(friendly("Could not save the cloud project"))?;
    // Bookmarks belong to one project; everything local is re-offered to the new one.
    conn.execute("DELETE FROM sync_cursors", [])
        .map_err(friendly("Could not switch projects"))?;
    if env != "off" {
        requeue_everything(&conn)?;
    }
    log_action(
        &conn,
        Some(&actor_id),
        "cloud_project_change",
        &json!({ "env": env }),
    )?;
    let mut s = shared.0.lock().unwrap();
    s.online = None;
    s.last_error = None;
    drop(s);
    shared.forget_token();
    Ok(())
}

fn requeue_everything(conn: &Connection) -> CmdResult<()> {
    for table in sync::TABLES {
        conn.execute(
            &format!(
                "INSERT OR IGNORE INTO outbox (table_name, record_id, queued_at_utc)
                 SELECT '{table}', id, datetime('now') FROM {table}"
            ),
            [],
        )
        .map_err(friendly("Could not queue data for the cloud"))?;
    }
    Ok(())
}

// ---- Every PC's sync health (admin dashboard) --------------------------------

#[derive(Serialize)]
pub struct DeviceStatus {
    pub name: String,
    pub receipt_prefix: String,
    pub last_sync_at_utc: Option<String>,
    pub is_this_pc: bool,
    /// None for a PC that has not run version 0.5.0 or later yet.
    pub app_version: Option<String>,
}

#[tauri::command]
pub fn list_devices(db: State<Db>) -> CmdResult<Vec<DeviceStatus>> {
    let conn = db.0.lock().unwrap();
    let this = sync::this_device_id(&conn);
    let own_last = get_setting(&conn, "last_sync_ok_utc");
    let mut stmt = conn
        .prepare("SELECT id, name, receipt_prefix, last_sync_at_utc, app_version FROM devices ORDER BY name")
        .map_err(friendly("Could not load the PC list"))?;
    let rows = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let is_this = id == this;
            Ok(DeviceStatus {
                name: r.get(1)?,
                receipt_prefix: r.get(2)?,
                last_sync_at_utc: if is_this { own_last.clone() } else { r.get(3)? },
                is_this_pc: is_this,
                app_version: r.get(4)?,
            })
        })
        .map_err(friendly("Could not load the PC list"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load the PC list"))?;
    Ok(rows)
}

// ---- A new PC joining a store that already exists in the cloud ---------------

#[derive(Serialize)]
pub struct CloudStore {
    pub id: String,
    pub name: String,
}

/// Step 1 of joining: sign in and list the stores this cloud account holds.
#[tauri::command]
pub async fn cloud_find_stores(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    env: String,
    email: String,
    password: String,
) -> CmdResult<Vec<CloudStore>> {
    check_env(&env)?;
    {
        let conn = db.0.lock().unwrap();
        if !sync::is_fresh(&conn) {
            return Err(
                "This PC already has its own data, so it cannot join another store.".into(),
            );
        }
    }
    // Saved only once the account turns out to hold a store, and only if this
    // PC is still empty then. Backing out to "New store" while the cloud is
    // still answering makes the setup forget the sign-in, so the late reply is
    // thrown away instead of saved (see PendingSignIn).
    let pending = sync::start_sign_in(&shared, &env, &email, &password).await?;
    let stores: Vec<StoreRow> = pending
        .cloud()?
        .rpc("list_my_stores", json!({}))
        .await
        .map_err(|e| e.message())?;
    if stores.is_empty() {
        return Err(
            "This cloud account has no store yet. Set up the first PC normally, sign it in under \
             Settings → Cloud sync, then come back to this PC."
                .into(),
        );
    }
    pending.save(&db, &shared, |conn| {
        if sync::is_fresh(conn) {
            Ok(())
        } else {
            Err("This PC already has its own data, so it cannot join another store.".into())
        }
    })?;
    Ok(stores
        .into_iter()
        .map(|s| CloudStore {
            id: s.id,
            name: s.name,
        })
        .collect())
}

/// Step 2 of joining: make this PC part of that store and download everything.
#[tauri::command]
pub async fn cloud_join_store(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    env: String,
    store_id: String,
    store_name: String,
    device_name: String,
    receipt_prefix: String,
) -> CmdResult<()> {
    check_env(&env)?;
    let device_name = device_name.trim().to_string();
    let prefix = receipt_prefix.trim().to_uppercase();
    if device_name.is_empty() {
        return Err("Please name this PC, e.g. Counter 2.".into());
    }
    if prefix.is_empty() || prefix.len() > 6 {
        return Err("The receipt prefix should be 1 to 6 letters or numbers, e.g. PC2.".into());
    }

    let cloud = Cloud::connect(&db, &shared, &env)
        .await
        .map_err(|e| e.message())?;
    let taken = cloud
        .select(&format!(
            "devices?select=name,receipt_prefix&store_id=eq.{store_id}"
        ))
        .await
        .map_err(|e| e.message())?;
    if let Some(other) = taken
        .iter()
        .find(|d| d.get("receipt_prefix").and_then(Value::as_str) == Some(prefix.as_str()))
    {
        let name = other
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("another PC");
        return Err(format!(
            "\"{name}\" already uses receipt prefix {prefix}. Pick another, e.g. PC2 or PC3."
        ));
    }

    {
        let mut guard = db.0.lock().unwrap();
        if !sync::is_fresh(&guard) {
            return Err(
                "This PC already has its own data, so it cannot join another store.".into(),
            );
        }
        let tx = guard
            .transaction()
            .map_err(friendly("Could not join the store"))?;
        let (old_store, device_id) = store_and_device(&tx)?;
        let steps = || -> rusqlite::Result<()> {
            tx.execute(
                "INSERT INTO stores (id, name) VALUES (?1, ?2) ON CONFLICT(id) DO NOTHING",
                params![store_id, store_name],
            )?;
            tx.execute(
                "UPDATE devices SET store_id = ?1, name = ?2, receipt_prefix = ?3 WHERE id = ?4",
                params![store_id, device_name, prefix, device_id],
            )?;
            if old_store != store_id {
                // The placeholder store this PC created for itself on first launch.
                for t in ["audit_log", "device_sessions", "users"] {
                    tx.execute(
                        &format!("DELETE FROM {t} WHERE store_id = ?1"),
                        params![old_store],
                    )?;
                }
                tx.execute("DELETE FROM stores WHERE id = ?1", params![old_store])?;
            }
            tx.execute("DELETE FROM outbox", [])?;
            tx.execute("DELETE FROM sync_cursors", [])?;
            set_setting(&tx, "sync_env", &env)?;
            // From here on the background sync may run (see sync::waiting_to_join).
            set_setting(&tx, "store_joined", "1")?;
            Ok(())
        };
        steps().map_err(friendly("Could not join the store"))?;
        enqueue(&tx, "devices", &device_id)?;
        tx.commit().map_err(friendly("Could not join the store"))?;
    }

    cloud
        .rpc::<Value>("claim_store", json!({ "p_store_id": store_id }))
        .await
        .map_err(|e| e.message())?;
    sync::run_cycle(&db, &shared, false).await;
    if let Some(problem) = shared.0.lock().unwrap().last_error.clone() {
        let button = if cfg!(target_os = "android") { "Sync" } else { "Sync now" };
        return Err(format!("Joined the store, but the first download did not finish: {problem} Press {button} to try again."));
    }
    Ok(())
}

// ---- Backup files -------------------------------------------------------------

#[tauri::command]
pub async fn export_backup(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    actor_id: String,
) -> CmdResult<String> {
    let path = {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
        let path = backup::export(&conn, "manual")?;
        log_action(
            &conn,
            Some(&actor_id),
            "backup_export",
            &json!({ "file": path.to_string_lossy() }),
        )?;
        path
    };

    // Catch the snapshot history up at the same time, so the admin does not
    // have to wait a day to see it work. Done after the lock is released, and
    // never allowed to fail the backup: the database copy is the important
    // part and it is already safely written by here.
    if let Err(e) = save_snapshots_to_disk(&db, &shared).await {
        eprintln!("could not save cloud snapshots during a manual backup: {e}");
    }

    Ok(path.to_string_lossy().into_owned())
}

/// Backup files to pick from. Open to the first-run screen too, so a PC whose
/// database was lost can be brought back before anyone can log in.
#[tauri::command]
pub fn list_backups(db: State<Db>) -> CmdResult<Vec<backup::BackupFile>> {
    let conn = db.0.lock().unwrap();
    Ok(backup::list(&conn))
}

/// Who may restore: an admin, or anyone on a PC that has no one able to log
/// in yet (a fresh install: nothing there to protect). Also guards bringing a
/// file in through the tablet's file picker, which is the first half of a restore.
fn require_restore_allowed(conn: &rusqlite::Connection, actor_id: Option<&str>) -> CmdResult<()> {
    let anyone_can_log_in: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE pin_hash IS NOT NULL AND active = 1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .unwrap_or(true);
    if anyone_can_log_in {
        let actor = actor_id.ok_or("Only an admin can restore a backup.")?;
        require_admin(conn, actor)?;
    }
    Ok(())
}

/// Replace this PC's data with a backup file. Admin only, except on a PC that
/// has no one able to log in yet (nothing there to protect).
#[tauri::command]
pub async fn restore_backup(
    db: State<'_, Db>,
    reports: State<'_, ReportDb>,
    shared: State<'_, SyncShared>,
    actor_id: Option<String>,
    file_name: String,
) -> CmdResult<()> {
    {
        let conn = db.0.lock().unwrap();
        require_restore_allowed(&conn, actor_id.as_deref())?;
    }
    let resume_at = backup::restore(&db, &reports, &shared, &file_name)?;
    let conn = db.0.lock().unwrap();
    // A file brought in through the tablet's picker was only a way in: once its
    // data is restored, the extra full copy goes (T7-11 review).
    if file_name.starts_with("store-pos-picked-") {
        let _ = std::fs::remove_file(backup::backup_dir(&conn).join(&file_name));
    }
    // Logged in the restored database, so the record survives. The resume
    // number shows where receipt numbering picked up after the restore.
    let _ = log_action(
        &conn,
        actor_id.as_deref(),
        "backup_restore",
        &json!({ "file": file_name, "receipts_resume_at": resume_at }),
    );
    Ok(())
}

/// What a backup file in the backup folder holds, shown before the person
/// confirms a restore (F7-24). It runs the same safety checks as the restore,
/// so a bad file is refused here, before anyone presses Yes. Same rule as
/// restoring for who may look: it shows staff names.
// async: checking a big file takes a moment, and must not freeze the screen.
#[tauri::command]
pub async fn backup_preview(
    db: State<'_, Db>,
    actor_id: Option<String>,
    file_name: String,
) -> CmdResult<backup::BackupPreview> {
    let conn = db.0.lock().unwrap();
    require_restore_allowed(&conn, actor_id.as_deref())?;
    backup::check_backup_name(&file_name)?;
    let path = backup::backup_dir(&conn).join(&file_name);
    let this_device: Option<String> = get_setting(&conn, "this_device_id");
    drop(conn); // reading a big backup must not hold up the till
    backup::preview(&path, this_device.as_deref())
}

// ---- The tablet: file picker and "save as" (Step 7, T7-11) ------------------

/// A backup file brought in through the tablet's file picker.
#[derive(Serialize)]
pub struct PickedBackup {
    /// Its name in the backup list ("store-pos-picked-…"): restore it with
    /// restore_backup, which runs every usual check and asks nothing new.
    pub file_name: String,
    /// The name the file had where it was picked, to show the person.
    pub shown_name: String,
}

/// Open Android's file picker and copy the chosen backup into this tablet's
/// backup folder. Nothing is restored yet: the screen then asks the usual
/// questions and calls restore_backup with `file_name`. None when the person
/// backs out. Same permission as a restore.
#[tauri::command]
pub async fn pick_backup_file(
    app: tauri::AppHandle,
    db: State<'_, Db>,
    actor_id: Option<String>,
) -> CmdResult<Option<PickedBackup>> {
    let dir = {
        let conn = db.0.lock().unwrap();
        require_restore_allowed(&conn, actor_id.as_deref())?;
        backup::backup_dir(&conn)
    };
    // The picker waits for the person, so the database lock is NOT held here.
    #[cfg(target_os = "android")]
    {
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not prepare the backup folder: {e}"))?;
        let Some(picked) = crate::tablet_backup::files(&app)?.pick(&dir).await? else {
            return Ok(None);
        };
        if let Err(e) = backup::check_is_backup(&picked.path) {
            let _ = std::fs::remove_file(&picked.path);
            return Err(format!("{e} Nothing was changed."));
        }
        let file_name = picked
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("The chosen file could not be read.")?
            .to_string();
        Ok(Some(PickedBackup {
            file_name,
            shown_name: picked.name,
        }))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, dir);
        Err("Choosing a file this way is only on the tablet. On a PC, copy the file into the backup folder.".into())
    }
}

/// Make a backup now and let the admin choose where to keep it (Android's
/// "save as": Documents, Downloads, a USB stick, Google Drive...). The copy that
/// is saved leaves out the cloud sign-in (backup::shareable_copy); a copy also
/// goes to Documents/StorePOS. Returns false when the admin backs out (the
/// backup in the tablet's own folder is still made). Admin only.
#[tauri::command]
pub async fn save_backup_as(
    app: tauri::AppHandle,
    db: State<'_, Db>,
    actor_id: String,
) -> CmdResult<bool> {
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, db, actor_id);
        Err(
            "Saving a backup this way is only on the tablet. On a PC, use Export backup now."
                .into(),
        )
    }
    #[cfg(target_os = "android")]
    {
        let path = {
            let conn = db.0.lock().unwrap();
            require_admin(&conn, &actor_id)?;
            backup::export(&conn, "manual")?
        };
        {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or("The backup has no file name.")?
                .to_string();
            let tmp = crate::tablet_backup::shareable_temp(&path)?;
            let saved = crate::tablet_backup::files(&app)?
                .save_as(&tmp, &name)
                .await;
            let _ = std::fs::remove_file(&tmp);
            let saved = saved?;
            {
                let conn = db.0.lock().unwrap();
                log_action(
                    &conn,
                    Some(&actor_id),
                    "backup_export",
                    &json!({ "file": name, "saved_elsewhere": saved }),
                )?;
            }
            if let Err(e) = crate::tablet_backup::share_to_documents(&app, &path).await {
                eprintln!("could not copy the backup to Documents: {e}");
            }
            Ok(saved)
        }
    }
}

// ---- Selective restore from the cloud's daily snapshots ---------------------

const ITEM_FIELDS: [&str; 8] = [
    "name",
    "barcode",
    "sku",
    "category",
    "price_centavos",
    "cost_centavos",
    "low_stock_threshold",
    "archived",
];

async fn snapshot_items(
    db: &Db,
    shared: &SyncShared,
    date: &str,
) -> CmdResult<Vec<Map<String, Value>>> {
    let (env, store_id) = {
        let conn = db.0.lock().unwrap();
        (sync::current_env(&conn), store_and_device(&conn)?.0)
    };
    if env == "off" {
        return Err("Cloud sync is off, so there are no cloud snapshots.".into());
    }
    if chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_err() {
        return Err("Pick a snapshot date from the list.".into());
    }
    let cloud = Cloud::connect(db, shared, &env)
        .await
        .map_err(|e| e.message())?;
    let rows = cloud
        .select(&format!(
            "daily_snapshots?select=items&store_id=eq.{store_id}&snapshot_date=eq.{date}"
        ))
        .await
        .map_err(|e| e.message())?;
    let items = rows
        .first()
        .and_then(|r| r.get("items"))
        .and_then(Value::as_array)
        .ok_or("No snapshot was found for that day.")?;
    Ok(items
        .iter()
        .filter_map(|v| v.as_object().cloned())
        .collect())
}

// ---- Keeping the snapshot history on disk as well --------------------------
//
// The cloud throws away any daily snapshot over 30 days old, and the Free plan
// has no backups of its own. The nightly local backup already copies this PC's
// whole database, but that is this PC's view; the snapshot is the agreed
// master data (items, staff, PCs, the store) as the cloud had it that night.
//
// So once a day, after the local backup, every snapshot this PC has not saved
// yet is written beside it as a plain JSON file. The admin's backup folder may
// itself be an external drive or a synced folder, which puts the history in a
// third place for free. Nothing new had to be built: it reuses the same cloud
// connection and the same `daily_snapshots` table the restore screen reads.

/// Far longer than the cloud's 30 days — that is the whole point. These files
/// are small (master data only, no sales), so two years costs very little.
const KEEP_SNAPSHOT_FILES: usize = 730;

fn snapshot_dir(conn: &Connection) -> std::path::PathBuf {
    backup::backup_dir(conn).join("snapshots")
}

fn snapshot_file_name(date: &str) -> String {
    format!("store-pos-snapshot-{date}.json")
}

/// Cloud dates not already on disk, oldest first.
///
/// Pulled out as a plain function so it can be tested without a cloud: given
/// what the cloud has and what the folder already holds, this is the whole
/// decision.
fn snapshots_to_fetch(cloud_dates: &[String], on_disk: &[String]) -> Vec<String> {
    let mut missing: Vec<String> = cloud_dates
        .iter()
        .filter(|d| !on_disk.iter().any(|f| f == &snapshot_file_name(d)))
        .cloned()
        .collect();
    missing.sort(); // "YYYY-MM-DD" sorts oldest first
    missing
}

fn files_in(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect()
}

/// Snapshot files already safely on disk.
///
/// An empty file does not count. A power cut in the wrong moment can leave a
/// named but empty file behind, and treating that as "saved" would skip that
/// day for ever — exactly the history this is meant to keep.
fn saved_snapshot_files(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.metadata().map(|m| m.len() > 0).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect()
}

/// Write the file so that it is either completely there or not there at all:
/// contents flushed to the disk itself, then put into place under its real
/// name. Without the flush a power cut can leave the name with no contents.
fn write_snapshot_file(dir: &std::path::Path, date: &str, text: &str) -> Result<(), String> {
    use std::io::Write;
    // The part-file carries a one-off name, so a manual backup and the daily
    // run happening together cannot write over each other.
    let part = dir.join(format!(
        "{}.{}.part",
        snapshot_file_name(date),
        crate::util::new_id()
    ));
    let target = dir.join(snapshot_file_name(date));
    let outcome = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&part, &target)
    })();
    if let Err(e) = outcome {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Could not write {}: {e}", target.display()));
    }
    Ok(())
}

/// Delete the oldest snapshot files once there are more than we keep.
fn prune_snapshot_files(dir: &std::path::Path) {
    let mut saved: Vec<String> = files_in(dir)
        .into_iter()
        .filter(|n| n.starts_with("store-pos-snapshot-") && n.ends_with(".json"))
        .collect();
    saved.sort(); // the date in the name sorts oldest first
    let excess = saved.len().saturating_sub(KEEP_SNAPSHOT_FILES);
    for old in saved.into_iter().take(excess) {
        let _ = std::fs::remove_file(dir.join(old));
    }
}

/// Save every cloud snapshot this PC has not got yet. Returns how many were
/// written. Called once a day by the sync loop, right after the local backup.
///
/// Not a command: no one asks for it, and there is no actor to check. It only
/// reads from the cloud and writes files.
pub async fn save_snapshots_to_disk(db: &Db, shared: &SyncShared) -> Result<usize, String> {
    let (env, store_id, dir) = {
        let conn = db.0.lock().unwrap();
        (
            sync::current_env(&conn),
            store_and_device(&conn)?.0,
            snapshot_dir(&conn),
        )
    };
    if env == "off" {
        return Ok(0); // nothing to copy from
    }

    // Only days that are over. The cloud writes a date's row at 11:55 pm, so
    // today's is either missing or still to be written; saving it now would
    // freeze a half-made snapshot that is never looked at again.
    let today = crate::util::today_local();
    let cloud = Cloud::connect(db, shared, &env)
        .await
        .map_err(|e| e.message())?;
    let rows = cloud
        .select(&format!(
            "daily_snapshots?select=snapshot_date&store_id=eq.{store_id}\
             &snapshot_date=lt.{today}&order=snapshot_date.desc"
        ))
        .await
        .map_err(|e| e.message())?;
    // Every date is re-read as a real date before it is used in a file name or
    // another query. The column is a Postgres `date`, so this should never
    // reject anything — but a value from the network must not be able to steer
    // where a file is written.
    let cloud_dates: Vec<String> = rows
        .iter()
        .filter_map(|r| r.get("snapshot_date").and_then(Value::as_str))
        .filter_map(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .map(|d| d.format("%Y-%m-%d").to_string())
        .collect();

    std::fs::create_dir_all(&dir).map_err(|e| {
        format!(
            "Could not create the snapshot folder {}: {e}",
            dir.display()
        )
    })?;

    let wanted = snapshots_to_fetch(&cloud_dates, &saved_snapshot_files(&dir));
    let mut written = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for date in wanted {
        // Fetched one day at a time, and only the missing ones, so a PC that
        // is already up to date downloads nothing but the short list above.
        // One bad day must not stop the others: each is kept or skipped on its
        // own, and whatever fails is tried again on the next run.
        //
        // "select=*" rather than a list of names: the file keeps every part of
        // the day the cloud has (new parts may be added later), and a cloud whose
        // schema.sql has not been re-run yet still answers instead of refusing
        // a column it does not have.
        let full = match cloud
            .select(&format!(
                "daily_snapshots?select=*&store_id=eq.{store_id}&snapshot_date=eq.{date}"
            ))
            .await
        {
            Ok(rows) => rows,
            Err(e) => {
                failures.push(format!("{date}: {}", e.message()));
                continue;
            }
        };
        let Some(row) = full.first() else { continue };
        let text = match serde_json::to_string_pretty(row) {
            Ok(t) => t,
            Err(e) => {
                failures.push(format!("{date}: {e}"));
                continue;
            }
        };
        match write_snapshot_file(&dir, &date, &text) {
            Ok(()) => written += 1,
            Err(e) => failures.push(e),
        }
    }

    // Pruning runs even after a failure, so a part-finished run cannot let the
    // folder grow without limit.
    prune_snapshot_files(&dir);

    if written == 0 && !failures.is_empty() {
        return Err(failures.join("; "));
    }
    Ok(written)
}

#[tauri::command]
pub async fn list_snapshots(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    actor_id: String,
) -> CmdResult<Vec<String>> {
    let (env, store_id) = {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
        (sync::current_env(&conn), store_and_device(&conn)?.0)
    };
    if env == "off" {
        return Ok(Vec::new());
    }
    let cloud = Cloud::connect(&db, &shared, &env)
        .await
        .map_err(|e| e.message())?;
    let rows = cloud
        .select(&format!(
            "daily_snapshots?select=snapshot_date&store_id=eq.{store_id}&order=snapshot_date.desc"
        ))
        .await
        .map_err(|e| e.message())?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            r.get("snapshot_date")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .collect())
}

#[derive(Serialize)]
pub struct ItemChange {
    pub item_id: String,
    pub name_now: String,
    pub name_then: String,
    /// Plain descriptions, e.g. "price 25.00 → 20.00".
    pub differences: Vec<String>,
}

fn describe(field: &str, v: &Value) -> String {
    match (field, v) {
        ("price_centavos" | "cost_centavos", Value::Number(n)) => {
            crate::util::fmt_centavos(n.as_i64().unwrap_or(0))
        }
        ("archived", Value::Number(n)) => {
            if n.as_i64() == Some(1) {
                "archived".into()
            } else {
                "active".into()
            }
        }
        (_, Value::Null) => "(none)".into(),
        (_, Value::String(s)) => s.clone(),
        (_, other) => other.to_string(),
    }
}

fn label(field: &str) -> &str {
    match field {
        "price_centavos" => "price",
        "cost_centavos" => "cost",
        "low_stock_threshold" => "low-stock level",
        "archived" => "status",
        other => other,
    }
}

/// Which items differ today from how they were on `date`.
#[tauri::command]
pub async fn snapshot_item_changes(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    actor_id: String,
    date: String,
) -> CmdResult<Vec<ItemChange>> {
    {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
    }
    let then = snapshot_items(&db, &shared, &date).await?;
    let conn = db.0.lock().unwrap();
    let mut out = Vec::new();
    for snap in then {
        let Some(id) = snap.get("id").and_then(Value::as_str) else {
            continue;
        };
        let now = conn
            .query_row(
                &format!("SELECT {} FROM items WHERE id = ?1", ITEM_FIELDS.join(", ")),
                params![id],
                |r| {
                    let mut m = Map::new();
                    for (i, f) in ITEM_FIELDS.iter().enumerate() {
                        m.insert(
                            f.to_string(),
                            match r.get_ref(i)? {
                                rusqlite::types::ValueRef::Integer(n) => Value::from(n),
                                rusqlite::types::ValueRef::Text(t) => {
                                    Value::String(String::from_utf8_lossy(t).into_owned())
                                }
                                _ => Value::Null,
                            },
                        );
                    }
                    Ok(m)
                },
            )
            .ok();
        let Some(now) = now else { continue };
        let differences: Vec<String> = ITEM_FIELDS
            .iter()
            .filter(|f| now.get(**f) != snap.get(**f).or(Some(&Value::Null)))
            .map(|f| {
                format!(
                    "{} {} → {}",
                    label(f),
                    describe(f, &now[*f]),
                    describe(f, snap.get(*f).unwrap_or(&Value::Null))
                )
            })
            .collect();
        if !differences.is_empty() {
            out.push(ItemChange {
                item_id: id.to_string(),
                name_now: now["name"].as_str().unwrap_or("").to_string(),
                name_then: snap
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                differences,
            });
        }
    }
    out.sort_by_key(|row| row.name_now.to_lowercase());
    Ok(out)
}

/// Put the chosen items back the way they were on `date`. Each restore is a
/// new edit (new version, logged, synced to every PC), never a rewind.
#[tauri::command]
pub async fn restore_items_from_snapshot(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    actor_id: String,
    date: String,
    item_ids: Vec<String>,
) -> CmdResult<usize> {
    {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
    }
    let then = snapshot_items(&db, &shared, &date).await?;
    let mut guard = db.0.lock().unwrap();
    let tx = guard
        .transaction()
        .map_err(friendly("Could not restore items"))?;
    let mut restored = 0;
    for snap in then.iter().filter(|s| {
        s.get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| item_ids.iter().any(|w| w == id))
    }) {
        let id = snap["id"].as_str().unwrap_or_default();
        let barcode = snap.get("barcode").and_then(Value::as_str);
        if let Some(bc) = barcode {
            let clash: bool = tx
                .prepare("SELECT 1 FROM items WHERE barcode = ?1 AND id != ?2")
                .and_then(|mut s| s.exists(params![bc, id]))
                .map_err(friendly("Could not restore items"))?;
            if clash {
                return Err(format!(
                    "\"{}\" used barcode {bc} on {date}, but another item uses it now. Nothing was restored.",
                    snap.get("name").and_then(Value::as_str).unwrap_or("An item")
                ));
            }
        }
        let num = |f: &str| snap.get(f).and_then(Value::as_i64).unwrap_or(0);
        let text = |f: &str| snap.get(f).and_then(Value::as_str).map(str::to_string);
        // The same limits as typing them in (finding F7-14): an old snapshot
        // must not bring back a price or level the item screen would refuse.
        // Refuse the whole restore, as the barcode clash above does.
        let name = snap
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("An item");
        crate::limits::check_price_and_cost(num("price_centavos"), num("cost_centavos"))
            .and_then(|_| crate::limits::check_low_stock_level(num("low_stock_threshold")))
            .map_err(|why| {
                format!("\"{name}\" on {date}: {why} Nothing was restored. Untick that item and restore the others.")
            })?;
        tx.execute(
            "UPDATE items SET name = ?1, barcode = ?2, sku = ?3, category = ?4, price_centavos = ?5,
               cost_centavos = ?6, low_stock_threshold = ?7, archived = ?8, version = version + 1
             WHERE id = ?9",
            params![
                text("name").unwrap_or_default(), barcode, text("sku"), text("category").unwrap_or_default(),
                num("price_centavos"), num("cost_centavos"), num("low_stock_threshold"), num("archived"), id
            ],
        )
        .map_err(friendly("Could not restore items"))?;
        enqueue(&tx, "items", id)?;
        restored += 1;
    }
    log_action(
        &tx,
        Some(&actor_id),
        "snapshot_restore",
        &json!({ "date": date, "items": restored }),
    )?;
    tx.commit().map_err(friendly("Could not restore items"))?;
    Ok(restored)
}

// ---- Changes the cloud refused (QA finding F-013) ----------------------------
//
// The admin's "Needs attention" list. Nothing here can delete or edit a queued
// change: the only action is "try again". A refused sale is still a real sale,
// and the brief says a transaction must never be lost.

/// One entry on the list. A sale's own item lines and stock changes are folded
/// into the sale's entry, so one refused sale reads as one problem, not twelve.
#[derive(Serialize, Debug)]
pub struct RefusedChange {
    /// Every queue entry this covers. "Try again now" sends them all.
    pub seqs: Vec<i64>,
    /// What it is, in shop words: "Sale PC1-000460".
    pub title: String,
    /// One line of specifics: amount, time, cashier.
    pub detail: String,
    /// Item lines and stock changes folded into this entry.
    pub parts: i64,
    /// The cloud's reason, already in plain words (see sync::http_err_from).
    pub reason: String,
    /// Most refusals among the folded entries.
    pub attempts: i64,
    pub waiting_since_utc: String,
    pub last_tried_at_utc: Option<String>,
}

#[tauri::command]
pub fn list_refused_changes(db: State<Db>, actor_id: String) -> CmdResult<Vec<RefusedChange>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    list_refused_on(&conn).map_err(friendly("Could not read the refused changes"))
}

/// "Try again now". `seqs` empty = every refused change. Marks them due, runs
/// one sync round, and returns the list as it stands afterwards: anything the
/// cloud still refuses is back on it with a fresh reason and time.
#[tauri::command]
pub async fn retry_refused_changes(
    db: State<'_, Db>,
    shared: State<'_, SyncShared>,
    actor_id: String,
    seqs: Vec<i64>,
) -> CmdResult<Vec<RefusedChange>> {
    {
        let conn = db.0.lock().unwrap();
        require_admin(&conn, &actor_id)?;
        let n = sync::mark_for_retry(&conn, &seqs)
            .map_err(friendly("Could not retry the refused changes"))?;
        log_action(
            &conn,
            Some(&actor_id),
            "sync_retry",
            &json!({ "changes": n, "all": seqs.is_empty(), "seqs": seqs }),
        )?;
    }
    // If a round is already running this returns at once; the background loop
    // then picks the rows up within seconds, because they are now due.
    sync::run_cycle(&db, &shared, false).await;
    let conn = db.0.lock().unwrap();
    list_refused_on(&conn).map_err(friendly("Could not read the refused changes"))
}

/// The list itself, without Tauri, so tests can call it.
pub fn list_refused_on(conn: &Connection) -> rusqlite::Result<Vec<RefusedChange>> {
    use rusqlite::OptionalExtension;

    struct Queued {
        seq: i64,
        table: String,
        id: String,
        attempts: i64,
        reason: String,
        queued: String,
        tried: Option<String>,
    }
    let queued: Vec<Queued> = {
        let mut stmt = conn.prepare(
            "SELECT seq, table_name, record_id, attempts, COALESCE(last_error, ''), queued_at_utc, last_tried_at_utc
             FROM outbox WHERE attempts >= ?1 ORDER BY seq",
        )?;
        let rows = stmt
            .query_map(params![sync::NEEDS_ATTENTION_AFTER], |r| {
                Ok(Queued {
                    seq: r.get(0)?,
                    table: r.get(1)?,
                    id: r.get(2)?,
                    attempts: r.get(3)?,
                    reason: r.get(4)?,
                    queued: r.get(5)?,
                    tried: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };

    // Read one row's describing fields as text. A row that has gone (cannot
    // normally happen) or a value of an odd type just reads as None.
    let text = |sql: &str, id: &str| -> Option<Vec<String>> {
        conn.query_row(sql, params![id], |r| {
            let n = r.as_ref().column_count();
            Ok((0..n)
                .map(|i| match r.get_ref(i) {
                    Ok(rusqlite::types::ValueRef::Text(t)) => {
                        String::from_utf8_lossy(t).into_owned()
                    }
                    Ok(rusqlite::types::ValueRef::Integer(v)) => v.to_string(),
                    _ => String::new(),
                })
                .collect())
        })
        .optional()
        .ok()
        .flatten()
    };
    let parent_sale = |table: &str, id: &str| -> Option<String> {
        let sql = match table {
            "sale_lines" => "SELECT sale_id FROM sale_lines WHERE id = ?1",
            "stock_movements" => "SELECT sale_id FROM stock_movements WHERE id = ?1",
            _ => return None,
        };
        conn.query_row(sql, params![id], |r| r.get::<_, Option<String>>(0))
            .optional()
            .ok()
            .flatten()
            .flatten()
    };
    let entry = |q: &Queued, title: String, detail: String| RefusedChange {
        seqs: vec![q.seq],
        title,
        detail,
        parts: 0,
        reason: q.reason.clone(),
        attempts: q.attempts,
        waiting_since_utc: q.queued.clone(),
        last_tried_at_utc: q.tried.clone(),
    };

    let mut out: Vec<RefusedChange> = Vec::new();
    let mut sale_entry: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    // Sales first, so their parts can be folded in below.
    for q in queued.iter().filter(|q| q.table == "sales") {
        let (title, detail) = match text(
            "SELECT s.receipt_number, s.total_centavos, s.created_at_local, COALESCE(u.display_name, '')
             FROM sales s LEFT JOIN users u ON u.id = s.cashier_id WHERE s.id = ?1",
            &q.id,
        ) {
            Some(v) => (
                format!("Sale {}", v[0]),
                format!(
                    "₱{} · {} · cashier {}",
                    crate::util::fmt_centavos(v[1].parse().unwrap_or(0)),
                    v[2],
                    v[3]
                ),
            ),
            None => ("A sale".to_string(), "No longer found on this PC".to_string()),
        };
        sale_entry.insert(q.id.clone(), out.len());
        out.push(entry(q, title, detail));
    }

    for q in queued.iter().filter(|q| q.table != "sales") {
        if let Some(i) = parent_sale(&q.table, &q.id).and_then(|s| sale_entry.get(&s).copied()) {
            let e = &mut out[i];
            e.seqs.push(q.seq);
            e.parts += 1;
            e.attempts = e.attempts.max(q.attempts);
            continue;
        }
        let row = |sql: &str| text(sql, &q.id);
        let (title, detail) = match q.table.as_str() {
            "sale_lines" => match row(
                "SELECT l.item_name, l.quantity, COALESCE(s.receipt_number, '?')
                 FROM sale_lines l LEFT JOIN sales s ON s.id = l.sale_id WHERE l.id = ?1",
            ) {
                Some(v) => (
                    format!("Item line of sale {}", v[2]),
                    format!("{} × {}", v[0], v[1]),
                ),
                None => ("An item line of a sale".into(), String::new()),
            },
            "stock_movements" => match row(
                "SELECT COALESCE(i.name, ''), m.quantity_change, m.movement_type
                 FROM stock_movements m LEFT JOIN items i ON i.id = m.item_id WHERE m.id = ?1",
            ) {
                Some(v) => {
                    let qty: i64 = v[1].parse().unwrap_or(0);
                    (
                        format!("Stock change: {}", v[0]),
                        format!("{qty:+} ({})", v[2].replace('_', " ")),
                    )
                }
                None => ("A stock change".into(), String::new()),
            },
            "items" => match row("SELECT name, COALESCE(barcode, '') FROM items WHERE id = ?1") {
                Some(v) if !v[1].is_empty() => {
                    (format!("Item: {}", v[0]), format!("Barcode {}", v[1]))
                }
                Some(v) => (format!("Item: {}", v[0]), String::new()),
                None => ("An item".into(), String::new()),
            },
            "item_images" => match row("SELECT name FROM items WHERE id = ?1") {
                Some(v) => (format!("Picture of {}", v[0]), String::new()),
                None => ("An item picture".into(), String::new()),
            },
            "users" => match row("SELECT display_name, username FROM users WHERE id = ?1") {
                Some(v) => (
                    format!("Staff account: {}", v[0]),
                    format!("Username {}", v[1]),
                ),
                None => ("A staff account".into(), String::new()),
            },
            "audit_log" => match row("SELECT action, details FROM audit_log WHERE id = ?1") {
                Some(v) => (
                    "Activity log entry".into(),
                    super::activity::describe_audit(&v[0], &v[1]),
                ),
                None => ("An activity log entry".into(), String::new()),
            },
            "device_sessions" => match row("SELECT COALESCE(u.display_name, ''), d.started_at_utc
                 FROM device_sessions d LEFT JOIN users u ON u.id = d.user_id WHERE d.id = ?1")
            {
                Some(v) => (
                    "Sign-in record".into(),
                    format!(
                        "{}, started {}",
                        v[0],
                        crate::util::utc_to_local_display(&v[1])
                    ),
                ),
                None => ("A sign-in record".into(), String::new()),
            },
            "devices" => match row("SELECT name FROM devices WHERE id = ?1") {
                Some(v) => (format!("PC details: {}", v[0]), String::new()),
                None => ("PC details".into(), String::new()),
            },
            "stores" => match row("SELECT name FROM stores WHERE id = ?1") {
                Some(v) => (format!("Store details: {}", v[0]), String::new()),
                None => ("Store details".into(), String::new()),
            },
            other => (
                format!("A change to {}", other.replace('_', " ")),
                String::new(),
            ),
        };
        out.push(entry(q, title, detail));
    }

    // Oldest problem first, the order they happened in.
    out.sort_by_key(|e| e.seqs.first().copied().unwrap_or(i64::MAX));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- Saving the cloud's snapshots beside the local backup --------------
    //
    // The cloud part needs a cloud, so these cover the decisions that do not:
    // which days still have to be fetched, and which files get thrown away.

    #[test]
    fn only_days_not_already_on_disk_are_fetched() {
        let cloud = vec![
            "2026-11-14".to_string(),
            "2026-11-13".to_string(),
            "2026-11-12".to_string(),
        ];
        let on_disk = vec![
            "store-pos-snapshot-2026-11-13.json".to_string(),
            "store-pos-auto-20261113-030000.db".to_string(), // a database backup, not ours
        ];
        assert_eq!(
            snapshots_to_fetch(&cloud, &on_disk),
            vec!["2026-11-12".to_string(), "2026-11-14".to_string()],
            "oldest first, and the day already saved is left alone"
        );
    }

    #[test]
    fn a_pc_that_is_up_to_date_fetches_nothing() {
        let cloud = vec!["2026-11-14".to_string()];
        let on_disk = vec!["store-pos-snapshot-2026-11-14.json".to_string()];
        assert!(snapshots_to_fetch(&cloud, &on_disk).is_empty());
    }

    #[test]
    fn a_pc_that_was_switched_off_for_days_catches_up_on_all_of_them() {
        let cloud: Vec<String> = (10..=14).map(|d| format!("2026-11-{d}")).collect();
        let missing = snapshots_to_fetch(&cloud, &[]);
        assert_eq!(missing.len(), 5);
        assert_eq!(missing[0], "2026-11-10", "the oldest is saved first");
    }

    #[test]
    fn pruning_keeps_the_newest_and_never_touches_the_database_backups() {
        let dir =
            std::env::temp_dir().join(format!("storepos-snap-test-{}", crate::util::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One more snapshot than we keep, plus a database backup beside them.
        for i in 0..=KEEP_SNAPSHOT_FILES {
            let day = chrono::NaiveDate::from_ymd_opt(2020, 1, 1).unwrap()
                + chrono::Duration::days(i as i64);
            std::fs::write(
                dir.join(snapshot_file_name(&day.format("%Y-%m-%d").to_string())),
                "{}",
            )
            .unwrap();
        }
        let keep_me = dir.join("store-pos-auto-20261113-030000.db");
        std::fs::write(&keep_me, "not a snapshot").unwrap();

        prune_snapshot_files(&dir);

        let left: Vec<String> = files_in(&dir)
            .into_iter()
            .filter(|n| n.ends_with(".json"))
            .collect();
        assert_eq!(
            left.len(),
            KEEP_SNAPSHOT_FILES,
            "one too many should have gone"
        );
        assert!(
            !left.contains(&snapshot_file_name("2020-01-01")),
            "the oldest goes first"
        );
        assert!(
            keep_me.exists(),
            "a database backup must never be pruned by this"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_empty_file_left_by_a_power_cut_is_fetched_again() {
        let dir =
            std::env::temp_dir().join(format!("storepos-snap-empty-{}", crate::util::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        // One good day, one that was named but never written.
        std::fs::write(dir.join(snapshot_file_name("2026-11-13")), "{\"items\":[]}").unwrap();
        std::fs::write(dir.join(snapshot_file_name("2026-11-14")), "").unwrap();

        let cloud = vec!["2026-11-13".to_string(), "2026-11-14".to_string()];
        let missing = snapshots_to_fetch(&cloud, &saved_snapshot_files(&dir));

        assert_eq!(
            missing,
            vec!["2026-11-14".to_string()],
            "the empty file must not count as saved, or that day is lost for good"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn writing_a_snapshot_leaves_the_real_file_and_no_part_file() {
        let dir =
            std::env::temp_dir().join(format!("storepos-snap-write-{}", crate::util::new_id()));
        std::fs::create_dir_all(&dir).unwrap();

        write_snapshot_file(&dir, "2026-11-14", "{\"items\":[1,2,3]}").unwrap();

        let names = files_in(&dir);
        assert_eq!(
            names,
            vec![snapshot_file_name("2026-11-14")],
            "no leftovers"
        );
        let text = std::fs::read_to_string(dir.join(snapshot_file_name("2026-11-14"))).unwrap();
        assert_eq!(text, "{\"items\":[1,2,3]}");

        // Writing the same day again replaces it cleanly rather than failing.
        write_snapshot_file(&dir, "2026-11-14", "{\"items\":[]}").unwrap();
        assert_eq!(files_in(&dir).len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_snapshot_file_is_named_after_the_day_it_covers() {
        assert_eq!(
            snapshot_file_name("2026-11-14"),
            "store-pos-snapshot-2026-11-14.json"
        );
    }

    // ---- The admin's "Needs attention" list (QA finding F-013) --------------
    //
    // list_refused_on reads outbox rows refused 3+ times and describes them in
    // shop words. A refused sale must read as ONE problem with its item lines
    // and stock changes folded in, not one entry per row.

    use crate::testing::{sale, TestDb};

    /// Queue a row the way a write command does and return its outbox seq.
    fn queue(conn: &Connection, table: &str, id: &str) -> i64 {
        enqueue(conn, table, id).unwrap();
        conn.query_row(
            "SELECT seq FROM outbox WHERE table_name = ?1 AND record_id = ?2",
            params![table, id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// Pretend the cloud has refused this row `attempts` times.
    fn refuse(conn: &Connection, seq: i64, attempts: i64, reason: &str) {
        conn.execute(
            "UPDATE outbox SET attempts = ?2, last_tried_at_utc = '2026-11-18T10:00:00Z', last_error = ?3
             WHERE seq = ?1",
            params![seq, attempts, reason],
        )
        .unwrap();
    }

    fn sale_movement(
        t: &TestDb,
        item_id: &str,
        sale_id: Option<&str>,
        qty: i64,
        kind: &str,
    ) -> String {
        let id = crate::util::new_id();
        t.conn
            .execute(
                "INSERT INTO stock_movements (id, store_id, item_id, device_id, quantity_change,
                        movement_type, sale_id, created_at_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '2026-11-18T09:00:00Z')",
                params![id, t.store_id, item_id, t.device_id, qty, kind, sale_id],
            )
            .unwrap();
        id
    }

    fn line_ids(t: &TestDb, sale_id: &str) -> Vec<String> {
        let mut stmt = t
            .conn
            .prepare("SELECT id FROM sale_lines WHERE sale_id = ?1 ORDER BY rowid")
            .unwrap();
        let ids = stmt
            .query_map(params![sale_id], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        ids
    }

    fn receipt(t: &TestDb, sale_id: &str) -> String {
        t.conn
            .query_row(
                "SELECT receipt_number FROM sales WHERE id = ?1",
                params![sale_id],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn a_refused_sale_with_its_lines_and_stock_changes_is_one_entry() {
        let t = TestDb::new();
        t.conn.execute("DELETE FROM outbox", []).unwrap();
        let ana = t.add_user("ana", "Ana Cruz", "cashier");
        let soap = t.add_item("Soap", 2550, 1800);
        let rice = t.add_item("Rice 1kg", 5000, 4200);
        let sale_id = t.add_sale(
            sale(&ana, 12550)
                .on_date("2026-11-18")
                .line(&soap, 3, 2550, 1800)
                .line(&rice, 1, 5000, 4200),
        );
        let lines = line_ids(&t, &sale_id);
        let m1 = sale_movement(&t, &soap, Some(&sale_id), -3, "sale");
        let m2 = sale_movement(&t, &rice, Some(&sale_id), -1, "sale");

        // Queued in checkout order: the sale, its lines, its stock changes.
        let s = queue(&t.conn, "sales", &sale_id);
        let l1 = queue(&t.conn, "sale_lines", &lines[0]);
        let l2 = queue(&t.conn, "sale_lines", &lines[1]);
        let q1 = queue(&t.conn, "stock_movements", &m1);
        let q2 = queue(&t.conn, "stock_movements", &m2);
        refuse(
            &t.conn,
            s,
            3,
            "Another sale already uses this receipt number",
        );
        refuse(&t.conn, l1, 3, "x");
        refuse(&t.conn, l2, 7, "x");
        refuse(&t.conn, q1, 3, "x");
        refuse(&t.conn, q2, 4, "x");

        let list = list_refused_on(&t.conn).unwrap();
        assert_eq!(list.len(), 1, "one sale, one entry: {list:?}");
        let e = &list[0];
        assert_eq!(
            e.seqs,
            vec![s, l1, l2, q1, q2],
            "Try again must resend every part"
        );
        assert_eq!(e.parts, 4);
        assert_eq!(e.title, format!("Sale {}", receipt(&t, &sale_id)));
        assert_eq!(e.detail, "₱125.50 · 2026-11-18 12:00:00 · cashier Ana Cruz");
        assert_eq!(
            e.reason, "Another sale already uses this receipt number",
            "the sale's own reason"
        );
        assert_eq!(e.attempts, 7, "the most refusals among the parts");
        assert_eq!(e.last_tried_at_utc.as_deref(), Some("2026-11-18T10:00:00Z"));
    }

    #[test]
    fn a_refused_line_of_a_sale_that_went_through_is_listed_on_its_own() {
        let t = TestDb::new();
        t.conn.execute("DELETE FROM outbox", []).unwrap();
        let ana = t.add_user("ana", "Ana Cruz", "cashier");
        let soap = t.add_item("Soap", 2550, 1800);
        let sale_id = t.add_sale(sale(&ana, 5100).line(&soap, 2, 2550, 1800));
        let line = line_ids(&t, &sale_id).remove(0);

        // The sale itself is queued but has only failed once (not on the list).
        let s = queue(&t.conn, "sales", &sale_id);
        refuse(&t.conn, s, 1, "x");
        let l = queue(&t.conn, "sale_lines", &line);
        refuse(&t.conn, l, 3, "line refused");

        let list = list_refused_on(&t.conn).unwrap();
        assert_eq!(list.len(), 1, "{list:?}");
        assert_eq!(list[0].seqs, vec![l]);
        assert_eq!(list[0].parts, 0);
        assert_eq!(
            list[0].title,
            format!("Item line of sale {}", receipt(&t, &sale_id))
        );
        assert_eq!(list[0].detail, "Soap × 2");
        assert_eq!(list[0].reason, "line refused");
    }

    #[test]
    fn rows_refused_fewer_than_three_times_are_not_listed() {
        let t = TestDb::new();
        t.conn.execute("DELETE FROM outbox", []).unwrap();
        for (i, attempts) in [0, 1, 2].into_iter().enumerate() {
            let item = t.add_item(&format!("Item {i}"), 100, 50);
            let seq = queue(&t.conn, "items", &item);
            if attempts > 0 {
                refuse(&t.conn, seq, attempts, "x");
            }
        }
        assert!(list_refused_on(&t.conn).unwrap().is_empty());
    }

    #[test]
    fn rows_that_no_longer_exist_or_belong_to_an_unknown_table_get_a_plain_title() {
        let t = TestDb::new();
        t.conn.execute("DELETE FROM outbox", []).unwrap();
        // Queued rows whose record is gone (cannot normally happen) and a table
        // a newer version may have added. None of these may panic.
        let gone_sale = queue(&t.conn, "sales", "no-such-sale");
        let gone_line = queue(&t.conn, "sale_lines", "no-such-line");
        let gone_move = queue(&t.conn, "stock_movements", "no-such-move");
        let gone_item = queue(&t.conn, "items", "no-such-item");
        let gone_user = queue(&t.conn, "users", "no-such-user");
        let gone_log = queue(&t.conn, "audit_log", "no-such-log");
        let other = queue(&t.conn, "loyalty_points", "lp-1");
        for seq in [
            gone_sale, gone_line, gone_move, gone_item, gone_user, gone_log, other,
        ] {
            refuse(&t.conn, seq, 3, "x");
        }

        let list = list_refused_on(&t.conn).unwrap();
        let titles: Vec<(&str, &str)> = list
            .iter()
            .map(|e| (e.title.as_str(), e.detail.as_str()))
            .collect();
        assert_eq!(
            titles,
            vec![
                ("A sale", "No longer found on this PC"),
                ("An item line of a sale", ""),
                ("A stock change", ""),
                ("An item", ""),
                ("A staff account", ""),
                ("An activity log entry", ""),
                ("A change to loyalty points", ""),
            ]
        );
        assert!(list.iter().all(|e| e.parts == 0 && e.seqs.len() == 1));
    }

    #[test]
    fn the_list_mixes_kinds_in_the_order_they_were_queued() {
        let t = TestDb::new();
        t.conn.execute("DELETE FROM outbox", []).unwrap();
        let ana = t.add_user("ana", "Ana Cruz", "cashier");
        let soap = t.add_item("Soap", 2550, 1800);
        t.conn
            .execute(
                "UPDATE items SET barcode = '4800001' WHERE id = ?1",
                params![soap],
            )
            .unwrap();
        let restock = sale_movement(&t, &soap, None, 5, "restock");
        let sale_id = t.add_sale(sale(&ana, 2550).line(&soap, 1, 2550, 1800));
        let line = line_ids(&t, &sale_id).remove(0);

        // A stock change and an item first, then the sale, then its line.
        let m = queue(&t.conn, "stock_movements", &restock);
        let i = queue(&t.conn, "items", &soap);
        let s = queue(&t.conn, "sales", &sale_id);
        let l = queue(&t.conn, "sale_lines", &line);
        for seq in [m, i, s, l] {
            refuse(&t.conn, seq, 3, "x");
        }

        let list = list_refused_on(&t.conn).unwrap();
        let got: Vec<(&str, &str, &[i64])> = list
            .iter()
            .map(|e| (e.title.as_str(), e.detail.as_str(), e.seqs.as_slice()))
            .collect();
        let sale_title = format!("Sale {}", receipt(&t, &sale_id));
        assert_eq!(got.len(), 3, "{list:?}");
        assert_eq!(got[0], ("Stock change: Soap", "+5 (restock)", &[m][..]));
        assert_eq!(got[1], ("Item: Soap", "Barcode 4800001", &[i][..]));
        assert_eq!((got[2].0, got[2].2), (sale_title.as_str(), &[s, l][..]));
    }

    #[test]
    fn the_retry_shows_in_the_activity_log_in_plain_words() {
        use crate::commands::activity::describe_audit;
        assert_eq!(
            describe_audit("sync_retry", r#"{"changes":1}"#),
            "Asked the cloud to take 1 refused change again"
        );
        assert_eq!(
            describe_audit("sync_retry", r#"{"changes":4}"#),
            "Asked the cloud to take 4 refused changes again"
        );
    }
}
