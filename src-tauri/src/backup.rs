// Local backup files: a complete copy of this PC's database.
//
// * Automatic: once a day while the app is open; the newest 14 are kept.
// * Manual: the "Export backup" button in Settings.
// * Restore: replaces this PC's database with a chosen copy, without a restart.
//   The current database is saved first, so a restore can itself be undone.
//
// Copies are made with VACUUM INTO, which always produces one complete,
// consistent file, even while the app is running.

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

use crate::db;
use crate::db::THIS_DEVICE;
use crate::sync::{enqueue, get_setting, set_setting};
use crate::{Db, ReportDb};

const KEEP_AUTO: usize = 14;

/// Does this database file carry the test-shop marker (see mode.rs)?
/// Anything unreadable counts as "no": the other checks in `restore` deal
/// with files that are not Store POS backups at all.
pub(crate) fn is_test_shop_file(path: &Path) -> bool {
    Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map(|c| crate::mode::has_test_marker(&c))
        .unwrap_or(false)
}

/// The folder the admin chose in Settings, or C:\StorePOS\backups.
/// The test shop always uses C:\StorePOS-TEST\backups and ignores the
/// setting, so its backups can never land among the real shop's.
pub fn backup_dir(conn: &Connection) -> PathBuf {
    if crate::mode::is_test() {
        return db::backups_dir();
    }
    get_setting(conn, "backup_dir")
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(db::backups_dir)
}

/// Refuse anything that is not a Store POS backup, exactly as Store POS made
/// it. Used before every restore, before the preview, and when a file arrives
/// through the tablet's file picker.
pub(crate) fn check_is_backup(path: &Path) -> Result<(), String> {
    open_checked(path).map(drop)
}

const NOT_A_BACKUP: &str = "That file is not a Store POS backup.";

type Schema = std::collections::BTreeSet<(String, String, String, String)>;

/// Opens a backup file read-only, after making sure it is safe to restore
/// (F7-24, from the T7-11 security review). A backup can now come from
/// anywhere the tablet's file picker reaches, so "it opens and has a store"
/// is not enough. The file must:
///
/// 1. have a store in it;
/// 2. not come from a newer version of Store POS (it could not be opened);
/// 3. pass SQLite's own damage check;
/// 4. have exactly the tables, indexes and views that Store POS's migrations
///    make, with the same definitions, and nothing else. A file changed
///    outside Store POS could carry a database trigger (code that runs by
///    itself on every sale) or a changed view; this refuses it before any of
///    it reaches the till.
///
/// The connection also has `trusted_schema` off, so nothing in the file's
/// schema can call functions while it is being read.
fn open_checked(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| NOT_A_BACKUP.to_string())?;
    conn.execute_batch("PRAGMA trusted_schema = OFF;")
        .map_err(|_| NOT_A_BACKUP.to_string())?;
    // Which migrations made this file. A real Store POS database always records them.
    let has_record = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n == 1)
        .unwrap_or(false);
    if !has_record || !migration_record_ok(&conn) {
        return Err(NOT_A_BACKUP.into());
    }
    if db::check_not_newer(&conn).is_err() {
        return Err("That backup was made by a newer version of Store POS than this device has. \
                    Update this device first, then restore it. Nothing was changed."
            .into());
    }
    // The schema is compared BEFORE anything reads the file's tables: until it
    // is known to be ours, "stores" could be a view built to never finish.
    if schema_of(&conn)? != expected_schema(&conn)? {
        return Err("That file has been changed outside Store POS, so it cannot be restored. \
                    Use a backup that Store POS made. Nothing was changed."
            .into());
    }
    let damage: String = conn
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .unwrap_or_default();
    if damage != "ok" {
        return Err("That backup file is damaged, so it cannot be restored. Try an older backup.".into());
    }
    let stores: i64 = conn
        .query_row("SELECT COUNT(*) FROM stores", [], |r| r.get(0))
        .map_err(|_| NOT_A_BACKUP.to_string())?;
    if stores == 0 {
        return Err(NOT_A_BACKUP.into());
    }
    Ok(conn)
}

/// Every table, index, view and trigger in a database, with its definition.
///
/// Left out are only the two tables the migrations do not make themselves:
/// the migration record (checked on its own, in `migration_record_ok`) and
/// SQLite's own AUTOINCREMENT counter table, in its one exact form. Each is
/// matched by type as well as name: SQLite keeps
/// trigger names apart from table names, so a trigger called
/// "schema_migrations" is legal, and an edited file can carry a trigger called
/// "sqlite_...". Triggers and views are therefore always compared (F7-24 review).
///
/// The definitions are compared with line endings and runs of spaces made
/// uniform, so a build whose migration files have Windows line endings still
/// recognises a backup made by one without (and the other way round).
fn schema_of(conn: &Connection) -> Result<Schema, String> {
    let rows: Vec<(String, String, String, String)> = conn
        .prepare(
            "SELECT type, name, tbl_name, COALESCE(sql, '') FROM sqlite_master
             WHERE NOT (
                   (type = 'table' AND name = 'schema_migrations')
                OR (type = 'index' AND name = 'sqlite_autoindex_schema_migrations_1'
                    AND tbl_name = 'schema_migrations' AND sql IS NULL)
                OR (type = 'table' AND name = 'sqlite_sequence'
                    AND replace(replace(replace(sql, ' ', ''), char(10), ''), char(13), '')
                        = 'CREATETABLEsqlite_sequence(name,seq)'))",
        )
        .and_then(|mut s| {
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
        })
        .map_err(|_| NOT_A_BACKUP.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(t, n, tbl, sql)| (t, n, tbl, sql.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect())
}

/// The migration record must be the plain two-column table the app makes
/// (db::open_and_migrate), with nothing extra hidden in its definition: its
/// columns, and its whole CREATE statement with the spacing taken out.
fn migration_record_ok(conn: &Connection) -> bool {
    let sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'schema_migrations'",
            [],
            |r| r.get(0),
        )
        .ok();
    let squeezed: String = sql.unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect();
    let expected = "schema_migrations(nameTEXTPRIMARYKEY,applied_at_utcTEXTNOTNULL)";
    if squeezed != format!("CREATETABLE{expected}") && squeezed != format!("CREATETABLEIFNOTEXISTS{expected}") {
        return false;
    }
    let cols: rusqlite::Result<Vec<(String, String, i64, Option<String>, i64, i64)>> = conn
        .prepare("SELECT name, upper(type), \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo('schema_migrations')")
        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect());
    matches!(cols.as_deref(), Ok([
        (a, at, 0, None, 1, 0),
        (b, bt, 1, None, 0, 0),
    ]) if a == "name" && at == "TEXT" && b == "applied_at_utc" && bt == "TEXT")
}

/// The schema Store POS itself would have made: the same migrations this
/// backup records, run in order on an empty database.
fn expected_schema(backup: &Connection) -> Result<Schema, String> {
    let applied: std::collections::HashSet<String> = backup
        .prepare("SELECT name FROM schema_migrations")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(|_| NOT_A_BACKUP.to_string())?;
    let reference = Connection::open_in_memory().map_err(|e| e.to_string())?;
    for (name, sql) in db::MIGRATIONS {
        if applied.contains(*name) {
            reference
                .execute_batch(sql)
                .map_err(|_| NOT_A_BACKUP.to_string())?;
        }
    }
    schema_of(&reference)
}

/// What a backup holds, shown before the person says Yes to a restore (F7-24),
/// so a wrong or strange file is spotted before it replaces anything.
#[derive(Serialize, Debug)]
pub struct BackupPreview {
    pub store_name: String,
    /// The device the backup belongs to, and its receipt prefix.
    pub device_name: String,
    pub receipt_prefix: String,
    /// True when it is this device's own backup.
    pub same_device: bool,
    /// The version of Store POS that last opened it, when recorded.
    pub app_version: Option<String>,
    pub sales: i64,
    /// The first and last day with a sale (local dates, "2026-11-23").
    pub first_sale_day: Option<String>,
    pub last_sale_day: Option<String>,
    pub staff: Vec<PreviewStaff>,
    pub test_shop: bool,
}

#[derive(Serialize, Debug)]
pub struct PreviewStaff {
    pub name: String,
    pub role: String,
    pub active: bool,
}

/// Reads a backup's preview, after the same checks a restore makes.
/// `this_device_id` is the live device's id, to say whether it is ours.
pub fn preview(path: &Path, this_device_id: Option<&str>) -> Result<BackupPreview, String> {
    let conn = open_checked(path)?;
    let read = || -> rusqlite::Result<BackupPreview> {
        let device_id: Option<String> = conn
            .query_row("SELECT value FROM app_settings WHERE key = 'this_device_id'", [], |r| r.get(0))
            .ok();
        let (device_name, receipt_prefix, app_version, store_id): (String, String, Option<String>, String) =
            conn.query_row(
                &format!("SELECT name, receipt_prefix, app_version, store_id FROM devices WHERE id = {THIS_DEVICE}"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        let store_name: String =
            conn.query_row("SELECT name FROM stores WHERE id = ?1", [&store_id], |r| r.get(0))?;
        let (sales, first_sale_day, last_sale_day) = conn.query_row(
            "SELECT COUNT(*), MIN(local_date), MAX(local_date) FROM sales",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let staff = conn
            .prepare(
                "SELECT display_name, role, active FROM users
                 ORDER BY active DESC, role = 'admin' DESC, display_name COLLATE NOCASE",
            )?
            .query_map([], |r| {
                Ok(PreviewStaff { name: r.get(0)?, role: r.get(1)?, active: r.get::<_, i64>(2)? == 1 })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(BackupPreview {
            store_name,
            same_device: device_id.is_some() && device_id.as_deref() == this_device_id,
            device_name,
            receipt_prefix,
            app_version: app_version.filter(|v| !v.trim().is_empty()),
            sales,
            first_sale_day,
            last_sale_day,
            staff,
            test_shop: crate::mode::has_test_marker(&conn),
        })
    };
    // It passed the checks, so a failure here means rows the app never leaves
    // missing (no row for the file's own device, for one).
    read().map_err(|_| "That backup is missing its own device details, so it cannot be restored.".to_string())
}

/// A copy of the backup `src` at `dest` that is safe to keep OUTSIDE the
/// app's own folder (the tablet's Documents folder, a USB stick, Google
/// Drive...): the same data, minus the cloud sign-in (Step 7, T7-11).
///
/// The sign-in is the one thing in a backup that works anywhere: with it, a
/// copy could act as the store's cloud account. Sales, items, staff and PINs
/// stay, so a restore from this copy brings everything back; an admin just
/// signs the tablet in to the cloud again afterwards.
///
/// The keys are deleted with secure_delete on and the file is then VACUUMed,
/// so the old values do not linger in free space inside the file.
// Used by the tablet (tablet_backup.rs) and by tests; the Windows build has no caller.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn shareable_copy(src: &Path, dest: &Path) -> Result<(), String> {
    let make = || -> Result<(), String> {
        let _ = fs::remove_file(dest);
        let source = Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("Could not read the backup: {e}"))?;
        let escaped = dest.to_string_lossy().replace('\'', "''");
        source
            .execute_batch(&format!("VACUUM INTO '{escaped}'"))
            .map_err(|e| format!("Could not copy the backup: {e}"))?;
        drop(source);
        let copy = Connection::open(dest).map_err(|e| e.to_string())?;
        copy.execute_batch("PRAGMA journal_mode = DELETE; PRAGMA secure_delete = ON;")
            .map_err(|e| e.to_string())?;
        copy.execute(db::STRIP_CLOUD_SIGN_IN, [])
            .map_err(|e| e.to_string())?;
        copy.execute_batch("VACUUM").map_err(|e| e.to_string())?;
        // Check, rather than trust: a copy that still signs in must never leave.
        let left: i64 = copy
            .query_row(
                "SELECT COUNT(*) FROM app_settings WHERE substr(key, 1, 14) = 'cloud_refresh_' OR substr(key, 1, 12) = 'cloud_email_'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if left != 0 {
            return Err("Could not remove the cloud sign-in from the copy.".into());
        }
        Ok(())
    };
    let made = make();
    if made.is_err() {
        let _ = fs::remove_file(dest);
    }
    made
}

/// Write a full copy of the database. `kind` becomes part of the file name
/// ("auto", "manual", "before-restore").
pub fn export(conn: &Connection, kind: &str) -> Result<PathBuf, String> {
    let dir = backup_dir(conn);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create the backup folder {}: {e}", dir.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let target = dir.join(format!("store-pos-{kind}-{stamp}.db"));
    let escaped = target.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("VACUUM INTO '{escaped}'"))
        .map_err(|e| format!("Could not write the backup file: {e}"))?;
    Ok(target)
}

#[derive(Serialize)]
pub struct BackupFile {
    pub file_name: String,
    pub size_kb: u64,
    pub modified_local: String,
}

/// Safety margin added on top of the counter when a restore cannot know how
/// many sales happened after the backup was taken. See step_receipts_clear.
const RESTORE_RECEIPT_GAP: i64 = 1000;

/// The next receipt number the open database would use: its stored counter, or
/// one past the highest receipt it has actually issued, whichever is larger.
/// This is the same rule checkout uses -- literally the same function,
/// commands::sales::next_receipt_seq. 0 when it cannot be read.
pub(crate) fn highest_receipt_seq(conn: &Connection) -> i64 {
    crate::commands::sales::next_receipt_seq(conn)
        .map(|(_, _, seq)| seq)
        .unwrap_or(0)
}

/// Step this PC's receipt counter clear of numbers the backup cannot know about.
///
/// A backup file is a snapshot. Sales made AFTER it was taken are not in it,
/// but they are in the cloud. Left alone, the restored counter would hand out
/// receipt numbers the cloud has already seen, and those sales would be refused
/// on upload (the cloud keeps one receipt number per store). The till would
/// still sell -- a sale is never blocked -- but the sale would be stranded on
/// this PC, missing from the cloud and from every other PC's reports.
///
/// Two things guard against that:
///
/// * `live_floor`: how far the database being replaced had got. When the PC is
///   working and the owner is restoring an older copy, this is exact.
/// * `RESTORE_RECEIPT_GAP`: a margin on top, for when the live database is gone
///   (the PC died, so there is nothing to read) and the cloud may be ahead of
///   the backup by however many sales were made after it.
///
/// Gaps in receipt numbers are harmless: they only have to be unique, not
/// consecutive.
///
/// This does NOT rely on the cloud correcting the counter. The pull skips a row
/// that is waiting in the outbox, and the restore queues this one. What really
/// catches up is checkout's own rule: once the pull has brought this PC's sales
/// back down, the next receipt number is taken past the highest one it finds.
///
/// Best effort on purpose: a restore is a recovery and must not fail because
/// this could not be written. Returns the number receipts resume at, or None
/// if the counter could not be moved -- which the activity log then shows as
/// no resume number, rather than as a number that was never really set.
pub(crate) fn step_receipts_clear(conn: &Connection, live_floor: i64) -> Option<i64> {
    let bump = || -> Result<i64, String> {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let device_id: String = tx
            .query_row(
                &format!("SELECT id FROM devices WHERE id = {THIS_DEVICE}"),
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        tx.execute(
            &format!("UPDATE devices SET next_receipt_seq = MAX(next_receipt_seq, ?1) + ?2 WHERE id = {THIS_DEVICE}"),
            params![live_floor, RESTORE_RECEIPT_GAP],
        )
        .map_err(|e| e.to_string())?;
        // Same transaction as the write, like every other change that syncs.
        enqueue(&tx, "devices", &device_id)?;
        let seq: i64 = tx
            .query_row(
                &format!("SELECT next_receipt_seq FROM devices WHERE id = {THIS_DEVICE}"),
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(seq)
    };
    match bump() {
        Ok(seq) => Some(seq),
        Err(e) => {
            // There is nothing useful to do here, but it must not be silent.
            eprintln!("Restore: could not step this PC's receipt counter: {e}");
            None
        }
    }
}

/// Backup files in the backup folder, newest first.
pub fn list(conn: &Connection) -> Vec<BackupFile> {
    let dir = backup_dir(conn);
    let mut files: Vec<(std::time::SystemTime, BackupFile)> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("store-pos-") && name.ends_with(".db")) {
                return None;
            }
            let meta = e.metadata().ok()?;
            let modified = meta.modified().ok()?;
            let local: chrono::DateTime<chrono::Local> = modified.into();
            Some((
                modified,
                BackupFile {
                    file_name: name,
                    size_kb: meta.len().div_ceil(1024),
                    modified_local: local.format("%Y-%m-%d %H:%M").to_string(),
                },
            ))
        })
        .collect();
    // Newest first: Reverse() on the modified time sorts descending.
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.into_iter().map(|(_, f)| f).collect()
}

/// Called every few seconds by the sync loop; does real work once a day.
///
/// Returns None when it is not time yet. Otherwise Some(the result of the
/// copy): the daily moment came round, whether or not the copy itself worked.
/// The caller uses that to do the once-a-day jobs that cannot run here, such
/// as saving the cloud's snapshots beside this backup, or (on the tablet)
/// putting a copy in Documents: those must not run holding the database lock
/// the till sells through.
pub fn auto_backup_if_due(db: &Db) -> Option<Result<PathBuf, String>> {
    let conn = db.0.lock().unwrap();
    let due = get_setting(&conn, "last_auto_backup_utc")
        .and_then(|t| DateTime::parse_from_rfc3339(&t).ok())
        .is_none_or(|t| Utc::now().signed_duration_since(t).num_hours() >= 24);
    if !due {
        return None;
    }
    // Nothing to back up on a brand-new install (no sales, items or staff PIN
    // yet). Worse than useless: after a reinstall, an empty copy would be the
    // NEWEST file in the backup folder (and, on the tablet, in Documents), the
    // one most easily restored by mistake over the real data (T7-11). The
    // attempt is not recorded, so the first real backup follows soon after setup.
    if crate::sync::is_fresh(&conn) {
        return None;
    }
    // Record the attempt either way, so a full disk does not retry every 5 seconds.
    let _ = set_setting(&conn, "last_auto_backup_utc", &crate::util::now_utc());
    let made = export(&conn, "auto");
    match &made {
        Ok(_) => prune_auto(&backup_dir(&conn)),
        Err(e) => eprintln!("automatic backup failed: {e}"),
    }
    Some(made)
}

/// Files brought in through the tablet's file picker ("store-pos-picked-..."):
/// the newest two are kept, so a file just picked is always still there for
/// its restore, and earlier picks do not pile up (each is a full copy).
const KEEP_PICKED: usize = 2;

/// A leftover shareable copy ("share-tmp-...", tablet_backup.rs) is swept once it
/// is this old. Never younger: one may be in the middle of being saved.
const SHARE_TMP_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(60 * 60);

fn prune_auto(dir: &Path) {
    let names: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok).map(|e| e.path()).collect();
    let starts = |p: &PathBuf, prefix: &str| p.file_name().map(|n| n.to_string_lossy().starts_with(prefix)).unwrap_or(false);
    // The timestamp in the name sorts oldest first.
    for (prefix, keep) in [("store-pos-auto-", KEEP_AUTO), ("store-pos-picked-", KEEP_PICKED)] {
        let mut files: Vec<&PathBuf> = names.iter().filter(|p| starts(p, prefix)).collect();
        files.sort();
        let excess = files.len().saturating_sub(keep);
        for old in files.into_iter().take(excess) {
            let _ = fs::remove_file(old);
        }
    }
    // A shareable copy left behind when the app was closed mid-save (T7-11).
    for tmp in names.iter().filter(|p| starts(p, "share-tmp-")) {
        let old_enough = fs::metadata(tmp)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= SHARE_TMP_MAX_AGE);
        if old_enough {
            let _ = fs::remove_file(tmp);
        }
    }
}

/// A backup file is named by one plain file name inside the backup folder:
/// no folders, and no drive letter ("D:x.db" would leave the folder on Windows).
pub(crate) fn check_backup_name(file_name: &str) -> Result<(), String> {
    let mut parts = Path::new(file_name).components();
    let one_plain_name = matches!(parts.next(), Some(std::path::Component::Normal(_))) && parts.next().is_none();
    if !one_plain_name || file_name.contains(['/', '\\', ':']) || !file_name.ends_with(".db") {
        return Err("Pick a backup file from the list.".into());
    }
    Ok(())
}

/// One complete copy of `src` at `dest`, read with nothing in the file able to
/// run: VACUUM INTO writes a single self-contained file (no side files).
fn copy_for_restore(src: &Path, dest: &Path) -> Result<(), String> {
    remove_with_side_files(dest);
    let made = (|| -> Result<(), String> {
        let source = Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| NOT_A_BACKUP.to_string())?;
        source
            .execute_batch("PRAGMA trusted_schema = OFF;")
            .map_err(|e| e.to_string())?;
        if let Some(dir) = dest.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let escaped = dest.to_string_lossy().replace('\'', "''");
        source
            .execute_batch(&format!("VACUUM INTO '{escaped}'"))
            .map_err(|e| format!("Could not read the backup file: {e}. Nothing was changed."))
    })();
    if made.is_err() {
        remove_with_side_files(dest);
    }
    made
}

/// The private copy a restore checks and then puts in place (F7-24 review).
fn incoming_path() -> PathBuf {
    db::data_dir().join("restore-incoming.db")
}

/// Deletes a database file and its side files ("-wal", "-shm", "-journal").
fn remove_with_side_files(path: &Path) {
    let _ = fs::remove_file(path);
    for side in ["-wal", "-shm", "-journal"] {
        let _ = fs::remove_file(PathBuf::from(format!("{}{side}", path.display())));
    }
}

/// Removes the private restore copy when the restore ends, whichever way.
/// Made after the database lock is taken, so it is dropped (and the file
/// deleted) before the lock is let go: a second restore cannot have its
/// copy deleted underneath it.
struct IncomingCopy(PathBuf);
impl Drop for IncomingCopy {
    fn drop(&mut self) {
        remove_with_side_files(&self.0);
    }
}

/// Replace this device's database with a backup file from the backup folder.
pub fn restore(
    db: &Db,
    reports: &ReportDb,
    shared: &crate::sync::SyncShared,
    file_name: &str,
) -> Result<Option<i64>, String> {
    check_backup_name(file_name)?;
    let mut guard = db.0.lock().unwrap();
    let incoming_copy = IncomingCopy(incoming_path());
    let incoming = incoming_copy.0.as_path();
    let source = backup_dir(&guard).join(file_name);

    // Refuse anything that is not a Store POS backup exactly as Store POS made
    // it, or that a newer version made, before touching ours (F7-24).
    check_is_backup(&source)?;
    // Then take one private, self-contained copy and check THAT, and restore
    // only that. The backup folder can be a USB stick or a shared folder: a
    // file swapped there after the check, or a "-wal" side file that changed
    // what the check saw, can no longer reach the till (F7-24 review).
    copy_for_restore(&source, incoming)?;
    check_is_backup(incoming)?;
    // A test shop's backup must never replace the real shop's data: it would
    // bring made-up sales into the real records and, from there, the cloud.
    if !crate::mode::is_test() && is_test_shop_file(incoming) {
        return Err(
            "That backup is from the TEST shop, so it cannot be restored into the real shop."
                .into(),
        );
    }
    // Where this device keeps its backups stays as it is now: a restored file
    // must not send later backups to a folder it names (F7-24 review).
    let live_backup_dir = get_setting(&guard, "backup_dir");

    // How far this PC had already got. Read it NOW, while the live database is
    // still open: the backup about to replace it does not contain the sales
    // made after it was taken, so its counter can be well behind. See
    // step_receipts_clear below.
    let live_floor = highest_receipt_seq(&guard);

    let safety = export(&guard, "before-restore")?;

    // The Analytics screen's read-only connection holds the file open too.
    // Windows will not delete the -wal/-shm files while it does, and if it
    // survived the swap it would go on reading the OLD file. So close it, and
    // keep its lock until this function returns: an Analytics click during the
    // swap waits, then opens a fresh connection to whichever file is live.
    // Lock order is Db then ReportDb (see lib.rs); `guard` is already held.
    // A crashed report must not stop a restore (or poison the till's lock with it).
    let mut report_guard = reports.0.lock().unwrap_or_else(|p| p.into_inner());
    *report_guard = None;

    // Close the live database by swapping in a throwaway one, then copy over it.
    *guard = Connection::open_in_memory().map_err(|e| e.to_string())?;
    let live = db::db_path();
    let copy = (|| -> std::io::Result<()> {
        for side in ["-wal", "-shm"] {
            let p = PathBuf::from(format!("{}{side}", live.display()));
            if p.exists() {
                fs::remove_file(p)?;
            }
        }
        fs::copy(incoming, &live)?;
        Ok(())
    })();

    let reopened = copy
        .map_err(|e| e.to_string())
        .and_then(|_| db::open_and_migrate().map_err(|e| e.to_string()));
    // The cloud pass held in memory belonged to the data just replaced. Forget
    // it while the database lock is still held, so the background sync cannot
    // run a round on the restored data with it; a sign-in reply still on its
    // way is thrown away too. The next round signs in from the restored data's
    // own saved sign-in, if it has one (a PC's own backups keep it; copies
    // saved outside a tablet do not). (Harmless if the restore failed below:
    // the old data's sign-in is simply read again.)
    shared.forget_token();
    match reopened {
        Ok(conn) => {
            *guard = conn;
            let kept = match &live_backup_dir {
                Some(dir) => set_setting(&guard, "backup_dir", dir),
                None => guard
                    .execute("DELETE FROM app_settings WHERE key = 'backup_dir'", [])
                    .map(|_| ()),
            };
            if let Err(e) = kept {
                eprintln!("restore: could not keep this device's backup folder setting: {e}");
            }
            Ok(step_receipts_clear(&guard, live_floor))
        }
        Err(e) => {
            // Put the pre-restore copy back so the till keeps working. Side
            // files the failed open may have left must go first: replayed onto
            // the safety copy, they would damage it.
            for side in ["-wal", "-shm"] {
                let _ = fs::remove_file(PathBuf::from(format!("{}{side}", live.display())));
            }
            let _ = fs::copy(&safety, &live);
            *guard = db::open_and_migrate()
                .map_err(|e2| format!("Restore failed ({e}) and so did undoing it ({e2})."))?;
            Err(format!("Restore failed, nothing was changed: {e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestDb;
    use crate::util::{new_id, now_utc};

    // ---- Inline setup ------------------------------------------------------
    // These tests care about one number: the receipt counter. The shared
    // harness makes up random receipt numbers, so the sales here are written
    // by hand with the exact receipt number each case needs.

    /// One completed sale carrying an exact receipt number. The money is a
    /// round 100.00 in centavos and never looked at; only the number matters.
    fn issue_receipt(db: &TestDb, device_id: &str, cashier_id: &str, receipt_number: &str) {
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

    /// A second PC's row in this database, as cloud sync would bring in.
    fn add_other_device(db: &TestDb, name: &str, prefix: &str) -> String {
        let id = new_id();
        db.conn
            .execute(
                "INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq, registered_at_utc)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                params![id, db.store_id, name, prefix, now_utc()],
            )
            .expect("insert other device");
        id
    }

    fn set_counter(db: &TestDb, seq: i64) {
        db.conn
            .execute(
                &format!("UPDATE devices SET next_receipt_seq = ?1 WHERE id = {THIS_DEVICE}"),
                params![seq],
            )
            .expect("set the receipt counter");
    }

    fn stored_counter(db: &TestDb) -> i64 {
        db.conn
            .query_row(
                &format!("SELECT next_receipt_seq FROM devices WHERE id = {THIS_DEVICE}"),
                [],
                |r| r.get(0),
            )
            .expect("read the receipt counter")
    }

    /// How many entries are waiting in the sync queue for one row.
    fn queued_for(db: &TestDb, table: &str, record_id: &str) -> i64 {
        db.conn
            .query_row(
                "SELECT COUNT(*) FROM outbox WHERE table_name = ?1 AND record_id = ?2",
                params![table, record_id],
                |r| r.get(0),
            )
            .expect("count outbox rows")
    }

    // ---- highest_receipt_seq ----------------------------------------------

    /// 1. A brand new till has no sales, so the floor is simply the counter.
    #[test]
    fn highest_receipt_seq_returns_the_stored_counter_when_no_sales_exist() {
        let db = TestDb::new();
        assert_eq!(highest_receipt_seq(&db.conn), 1, "a fresh PC starts at 1");

        set_counter(&db, 460);
        assert_eq!(highest_receipt_seq(&db.conn), 460);
    }

    /// 2. The "restored an older backup" shape: the sales are there but the
    /// counter is behind them. The floor must step past the highest number
    /// actually issued, or the PC would hand out the same number twice.
    #[test]
    fn highest_receipt_seq_steps_past_the_highest_receipt_already_issued() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        set_counter(&db, 11);
        issue_receipt(&db, &db.device_id, &amy, "PC1-000011");
        issue_receipt(&db, &db.device_id, &amy, "PC1-000460");
        issue_receipt(&db, &db.device_id, &amy, "PC1-000120"); // out of order on purpose

        assert_eq!(
            highest_receipt_seq(&db.conn),
            461,
            "one past the highest, 000460"
        );
    }

    /// 3. Another PC's sales live in this database too once sync has run.
    /// They must not push this PC's counter up: each PC numbers its own
    /// receipts, and a jump of thousands would waste numbers for no reason.
    #[test]
    fn highest_receipt_seq_is_not_fooled_by_another_devices_sales() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        let pc2 = add_other_device(&db, "Counter 2", "PC2");
        set_counter(&db, 5);
        issue_receipt(&db, &pc2, &amy, "PC2-009000");

        assert_eq!(highest_receipt_seq(&db.conn), 5);
    }

    /// 4. Same again for a receipt number under a different prefix (the admin
    /// renamed this PC's prefix in Settings). Only numbers that could actually
    /// repeat count.
    #[test]
    fn highest_receipt_seq_is_not_fooled_by_a_different_receipt_prefix() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        set_counter(&db, 5);
        issue_receipt(&db, &db.device_id, &amy, "OLD-009000");

        assert_eq!(
            highest_receipt_seq(&db.conn),
            5,
            "a PC1 receipt can never clash with an OLD one"
        );
    }

    // ---- step_receipts_clear ----------------------------------------------

    /// 5. The restored database is the one that is ahead: the gap goes on top
    /// of its own counter.
    #[test]
    fn step_receipts_clear_adds_the_gap_to_the_stored_counter_when_it_is_ahead() {
        let db = TestDb::new();
        set_counter(&db, 2_000);

        let resumed = step_receipts_clear(&db.conn, 500);

        assert_eq!(resumed, Some(3_000), "2000 plus the 1000 safety gap");
        assert_eq!(
            stored_counter(&db),
            3_000,
            "the number reported must be the number stored"
        );
    }

    /// 6. The usual restore: the live database had got further than the backup,
    /// so the gap goes on top of the live floor, not the backup's counter.
    #[test]
    fn step_receipts_clear_adds_the_gap_to_the_live_floor_when_it_is_ahead() {
        let db = TestDb::new();
        set_counter(&db, 1); // the backup predates all of those sales

        let resumed = step_receipts_clear(&db.conn, 461);

        assert_eq!(resumed, Some(1_461));
        assert_eq!(stored_counter(&db), 1_461);
    }

    /// 7. Project rule: every write queues its row for the cloud in the same
    /// transaction. Without this the other PCs would never learn the new
    /// counter, and nothing would record that this one moved.
    #[test]
    fn step_receipts_clear_queues_the_device_row_for_cloud_sync() {
        let db = TestDb::new();
        assert_eq!(
            queued_for(&db, "devices", &db.device_id),
            0,
            "nothing queued before the restore"
        );

        step_receipts_clear(&db.conn, 1);

        assert_eq!(queued_for(&db, "devices", &db.device_id), 1);
    }

    /// 8. The point of the whole exercise: after stepping, every receipt number
    /// the till will hand out is clear of every number already issued -- the
    /// ones in the restored file, and the higher ones the cloud holds.
    #[test]
    fn step_receipts_clear_leaves_the_next_receipt_number_clear_of_every_one_issued() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        set_counter(&db, 11); // restored backup: counter behind its own sales
        issue_receipt(&db, &db.device_id, &amy, "PC1-000011");
        issue_receipt(&db, &db.device_id, &amy, "PC1-000460");

        // The live database had reached 000700 before it was replaced.
        let resumed = step_receipts_clear(&db.conn, 700).expect("the counter should move");

        assert_eq!(resumed, 1_700);
        let floor = highest_receipt_seq(&db.conn);
        assert_eq!(
            floor, 1_700,
            "the stepped counter now wins over the restored sales"
        );
        assert!(floor > 460, "the next receipt must be past PC1-000460");
        assert!(
            floor > 700,
            "and past the highest number the cloud already holds"
        );
    }

    /// 9. Best effort: if the counter cannot be written the restore still
    /// finishes, and the caller is told "no resume number" rather than a
    /// number that was never really stored.
    #[test]
    fn step_receipts_clear_returns_none_when_the_counter_cannot_be_moved() {
        let db = TestDb::new();
        db.conn
            .execute("DELETE FROM devices", [])
            .expect("drop this PC's device row");

        assert_eq!(step_receipts_clear(&db.conn, 500), None);
    }

    // ---- The test-shop marker ------------------------------------------------
    //
    // The real shop refuses to restore a backup carrying it (see `restore`).
    // These check the reading of the marker; real files in the temp folder,
    // because the check opens the backup file itself.

    // ---- F7-24 review fixes ------------------------------------------------------

    #[test]
    fn backup_names_must_be_one_plain_file_in_the_folder() {
        for bad in ["D:evil.db", "..\\x.db", "../x.db", "a/b.db", "C:\\x.db", "x.txt", "", ".db\\"] {
            assert!(check_backup_name(bad).is_err(), "{bad:?} must be refused");
        }
        for ok in ["store-pos-auto-20261122-021215.db", "store-pos-picked-1732.db", "my copy.db"] {
            assert_eq!(check_backup_name(ok), Ok(()), "{ok:?}");
        }
    }

    #[test]
    fn schema_comparison_ignores_line_endings_and_spacing_only() {
        let a = Connection::open_in_memory().unwrap();
        a.execute_batch("CREATE VIEW v AS\n  SELECT 1 AS x;").unwrap();
        let b = Connection::open_in_memory().unwrap();
        b.execute_batch("CREATE VIEW v AS\r\n    SELECT 1 AS x;").unwrap();
        assert_eq!(schema_of(&a).unwrap(), schema_of(&b).unwrap());
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE VIEW v AS SELECT 2 AS x;").unwrap();
        assert_ne!(schema_of(&a).unwrap(), schema_of(&c).unwrap(), "a real change still shows");
    }

    #[test]
    fn check_refuses_a_migration_record_with_a_different_shape() {
        let (path, db) = temp_db("record-shape");
        drop(db);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "ALTER TABLE schema_migrations RENAME TO old_record;
             CREATE TABLE schema_migrations (name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL,
                                             extra TEXT DEFAULT 'x');
             INSERT INTO schema_migrations (name, applied_at_utc) SELECT name, applied_at_utc FROM old_record;
             DROP TABLE old_record;",
        )
        .unwrap();
        drop(conn);
        let got = check_is_backup(&path);
        let _ = fs::remove_dir_all(path.parent().unwrap());
        assert_eq!(got, Err(NOT_A_BACKUP.to_string()));
    }

    #[test]
    fn the_restore_copy_is_one_self_contained_file_that_passes_the_check() {
        let (path, db) = temp_db("restore-copy");
        // Leave the database open in WAL mode with a write only in the -wal file.
        db.add_item("Rice 1kg", 6_000, 5_000);
        let dest = path.with_file_name("incoming.db");
        assert_eq!(copy_for_restore(&path, &dest), Ok(()));
        assert!(!side_file(&dest, "-wal").exists() && !side_file(&dest, "-shm").exists());
        assert_eq!(check_is_backup(&dest), Ok(()));
        assert!(!is_test_shop_file(&dest));
        assert!(
            !side_file(&dest, "-wal").exists() && !side_file(&dest, "-shm").exists(),
            "reading the copy leaves no side files behind"
        );
        let items: i64 = open_ro(&dest).query_row("SELECT COUNT(*) FROM items", [], |r| r.get(0)).unwrap();
        assert_eq!(items, 1, "the write still only in the -wal file came along");
        drop(db);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_restore_copy_of_a_non_database_fails_and_leaves_nothing() {
        let dir = std::env::temp_dir().join(format!("storepos-copy-bad-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("notes.db");
        fs::write(&src, b"not a database at all, just text that is long enough").unwrap();
        let dest = dir.join("incoming.db");
        assert!(copy_for_restore(&src, &dest).is_err());
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Records the migrations the harness applied, the way db::open_and_migrate
    /// does, so a temp file looks like the app's own database to the checks.
    fn record_migrations(conn: &Connection) {
        conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL);")
            .unwrap();
        for (name, _) in db::MIGRATIONS {
            conn.execute("INSERT INTO schema_migrations (name, applied_at_utc) VALUES (?1, ?2)", params![name, now_utc()])
                .unwrap();
        }
    }

    fn temp_db(tag: &str) -> (std::path::PathBuf, TestDb) {
        let dir = std::env::temp_dir().join(format!("storepos-{tag}-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("backup.db");
        let db = TestDb::on_file(&path);
        record_migrations(&db.conn);
        (path, db)
    }

    #[test]
    fn a_backup_marked_as_the_test_shop_is_recognised() {
        let (path, db) = temp_db("marker-yes");
        db.conn
            .execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, '1')",
                [crate::mode::TEST_MARKER_KEY],
            )
            .unwrap();
        drop(db);
        assert!(is_test_shop_file(&path));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_real_backup_or_an_unreadable_file_is_not_taken_for_the_test_shop() {
        let (path, db) = temp_db("marker-no");
        drop(db);
        assert!(!is_test_shop_file(&path), "no marker: a real shop's backup");
        let junk = path.with_file_name("junk.db");
        fs::write(&junk, b"not a database").unwrap();
        assert!(!is_test_shop_file(&junk));
        assert!(!is_test_shop_file(&path.with_file_name("missing.db")));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // ---- The shareable copy (Step 7, T7-11) ----------------------------------
    //
    // A copy meant to leave the app's folder: everything except the cloud
    // sign-in, and the sign-in must not survive even as leftover bytes.

    const SECRET_TOKEN: &str = "SECRET-REFRESH-TOKEN-1234";
    const SECRET_EMAIL: &str = "owner-secret-mailbox@example.test";

    fn put_setting(db: &TestDb, key: &str, value: &str) {
        db.conn
            .execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, ?2)",
                params![key, value],
            )
            .unwrap();
    }

    /// A file-backed shop with staff (one with a PIN hash), an item, stock,
    /// a sale, the cloud sign-in for two environments, and look-alike keys
    /// that must be kept. Closed (so the WAL is folded into the main file)
    /// before the path is returned.
    fn shop_with_sign_in(tag: &str) -> std::path::PathBuf {
        let (path, db) = temp_db(tag);
        let admin = db.add_user("admin", "Admin", "admin");
        db.conn
            .execute(
                "UPDATE users SET pin_hash = 'argon2-fake-hash-KEEP-ME' WHERE id = ?1",
                params![admin],
            )
            .unwrap();
        let cashier = db.add_user("cashier", "Cashier", "cashier");
        let item = db.add_item("Coke 1.5L", 8_500, 6_000);
        db.add_stock(&item, 24);
        db.add_stock(&item, -2);
        db.add_sale(crate::testing::sale(&cashier, 17_000).line(&item, 2, 8_500, 6_000));
        put_setting(&db, "sync_env", "live");
        put_setting(&db, "cloud_refresh_live", SECRET_TOKEN);
        put_setting(&db, "cloud_refresh_test", &format!("{SECRET_TOKEN}-test"));
        put_setting(&db, "cloud_email_live", SECRET_EMAIL);
        put_setting(&db, "cloud_email_test", SECRET_EMAIL);
        // Look-alikes: other cloud_* keys, the prefix without its underscore,
        // and the prefix in the middle of a key. All must stay.
        put_setting(&db, "cloud_env", "live");
        put_setting(&db, "cloud_kept_x", "kept");
        put_setting(&db, "cloud_refreshX", "kept");
        put_setting(&db, "x_cloud_refresh_live", "kept");
        put_setting(&db, "cloud_emails", "kept");
        drop(db);
        path
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn contains(haystack: &[u8], needle: &str) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
    }

    fn side_file(path: &Path, suffix: &str) -> std::path::PathBuf {
        let mut s = path.as_os_str().to_owned();
        s.push(suffix);
        std::path::PathBuf::from(s)
    }

    fn settings(conn: &Connection) -> Vec<(String, String)> {
        conn.prepare("SELECT key, value FROM app_settings ORDER BY key")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn open_ro(path: &Path) -> Connection {
        Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }

    #[test]
    fn shareable_copy_drops_the_cloud_sign_in_and_keeps_everything_else() {
        let src = shop_with_sign_in("share-keep");
        let dest = src.with_file_name("shareable.db");
        shareable_copy(&src, &dest).expect("copy made");

        let s = open_ro(&src);
        let d = open_ro(&dest);

        let signed_in = "SELECT COUNT(*) FROM app_settings WHERE substr(key, 1, 14) = 'cloud_refresh_' OR substr(key, 1, 12) = 'cloud_email_'";
        assert_eq!(count(&s, signed_in), 4, "source still signed in (untouched)");
        assert_eq!(count(&d, signed_in), 0, "copy has no sign-in");

        // Every other setting is carried over with the same value.
        let others: Vec<(String, String)> = settings(&s)
            .into_iter()
            .filter(|(k, _)| !k.starts_with("cloud_refresh_") && !k.starts_with("cloud_email_"))
            .collect();
        let copied = settings(&d);
        assert_eq!(copied, others);
        for key in [
            "this_device_id",
            "sync_env",
            "cloud_env",
            "cloud_kept_x",
            "cloud_refreshX",
            "x_cloud_refresh_live",
            "cloud_emails",
        ] {
            assert!(copied.iter().any(|(k, _)| k == key), "{key} kept");
        }

        for table in ["stores", "devices", "users", "items", "sales", "sale_lines", "stock_movements"] {
            let q = format!("SELECT COUNT(*) FROM {table}");
            assert_eq!(count(&d, &q), count(&s, &q), "{table} row count");
        }
        assert_eq!(count(&d, "SELECT COUNT(*) FROM users"), 2);
        assert_eq!(count(&d, "SELECT COUNT(*) FROM sales"), 1);
        assert_eq!(count(&d, "SELECT COUNT(*) FROM stock_movements"), 2);
        let hash: Option<String> = d
            .query_row("SELECT pin_hash FROM users WHERE username = 'admin'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(hash.as_deref(), Some("argon2-fake-hash-KEEP-ME"), "PINs stay");
        assert_eq!(count(&d, "SELECT COALESCE(SUM(total_centavos), 0) FROM sales"), 17_000);
        drop((s, d));
        let _ = fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn shareable_copy_leaves_no_trace_of_the_secret_in_the_file_bytes() {
        let src = shop_with_sign_in("share-bytes");
        let dest = src.with_file_name("shareable.db");
        shareable_copy(&src, &dest).expect("copy made");

        // The source is untouched: the token is really in its bytes, so the
        // search below is a real search and not a false pass.
        let src_bytes = fs::read(&src).unwrap();
        assert!(contains(&src_bytes, SECRET_TOKEN), "source holds the token");
        assert!(contains(&src_bytes, SECRET_EMAIL), "source holds the email");

        let bytes = fs::read(&dest).unwrap();
        assert!(!contains(&bytes, SECRET_TOKEN), "token text left in the copy");
        assert!(!contains(&bytes, SECRET_EMAIL), "email text left in the copy");
        // (Not "cloud_refresh_live": the kept look-alike "x_cloud_refresh_live"
        // contains that text legitimately.)
        assert!(contains(&src_bytes, "cloud_refresh_test"));
        assert!(!contains(&bytes, "cloud_refresh_test"), "key name left in the copy");
        assert!(!contains(&bytes, "cloud_email_test"), "key name left in the copy");
        // Sanity: kept data really is in the raw bytes we searched.
        assert!(contains(&bytes, "argon2-fake-hash-KEEP-ME"));
        let _ = fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn shareable_copy_is_a_valid_backup_with_no_side_files() {
        let src = shop_with_sign_in("share-valid");
        let dest = src.with_file_name("shareable.db");
        shareable_copy(&src, &dest).expect("copy made");
        assert_eq!(check_is_backup(&dest), Ok(()));
        assert!(!side_file(&dest, "-wal").exists(), "no -wal beside the copy");
        assert!(!side_file(&dest, "-shm").exists(), "no -shm beside the copy");
        assert!(!side_file(&dest, "-journal").exists(), "no -journal beside the copy");
        // A plain rollback-journal file, so it is one self-contained file.
        let d = open_ro(&dest);
        let mode: String = d.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode.to_lowercase(), "delete");
        drop(d);
        let _ = fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn shareable_copy_of_a_non_database_fails_and_leaves_no_dest() {
        let dir = std::env::temp_dir().join(format!("storepos-share-junk-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let junk = dir.join("junk.db");
        fs::write(&junk, b"this is not a sqlite database at all, just text").unwrap();
        let dest = dir.join("shareable.db");
        // Even a stale file at dest must not survive a failed copy.
        fs::write(&dest, b"stale").unwrap();
        assert!(shareable_copy(&junk, &dest).is_err());
        assert!(!dest.exists(), "dest removed after a failure");

        let missing = dir.join("missing.db");
        assert!(shareable_copy(&missing, &dest).is_err());
        assert!(!dest.exists(), "dest not created from a missing source");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shareable_copy_of_a_database_without_app_settings_fails_and_leaves_no_dest() {
        // A real SQLite file that is not a Store POS database: VACUUM INTO
        // works, then the strip step fails. The half-made copy must go.
        let dir = std::env::temp_dir().join(format!("storepos-share-other-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let other = dir.join("other.db");
        Connection::open(&other)
            .unwrap()
            .execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);")
            .unwrap();
        let dest = dir.join("shareable.db");
        assert!(shareable_copy(&other, &dest).is_err());
        assert!(!dest.exists(), "half-made copy removed");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shareable_copy_replaces_an_existing_dest_file() {
        let src = shop_with_sign_in("share-replace");
        let dest = src.with_file_name("shareable.db");
        fs::write(&dest, b"an old file that is in the way").unwrap();
        shareable_copy(&src, &dest).expect("copy made over the old file");
        assert_eq!(check_is_backup(&dest), Ok(()));
        // Doing it twice in a row works too (the first copy is replaced).
        shareable_copy(&src, &dest).expect("second copy made");
        let d = open_ro(&dest);
        assert_eq!(count(&d, "SELECT COUNT(*) FROM sales"), 1);
        drop(d);
        let _ = fs::remove_dir_all(src.parent().unwrap());
    }

    #[test]
    fn strip_cloud_sign_in_deletes_only_the_two_prefixes() {
        let db = TestDb::new();
        for k in ["cloud_refresh_live", "cloud_refresh_test", "cloud_email_live", "cloud_email_"] {
            put_setting(&db, k, "gone");
        }
        for k in [
            "cloud_env",
            "cloud_kept_x",
            "cloud_refresh",
            "cloud_refreshX",
            "cloud_email",
            "x_cloud_email_live",
            "sync_env",
        ] {
            put_setting(&db, k, "kept");
        }
        db.conn.execute(db::STRIP_CLOUD_SIGN_IN, []).unwrap();
        assert_eq!(count(&db.conn, "SELECT COUNT(*) FROM app_settings WHERE value = 'gone'"), 0);
        assert_eq!(count(&db.conn, "SELECT COUNT(*) FROM app_settings WHERE value = 'kept'"), 7);
        assert_eq!(
            count(&db.conn, "SELECT COUNT(*) FROM app_settings WHERE key = 'this_device_id'"),
            1
        );
    }

    // ---- check_is_backup ------------------------------------------------------

    #[test]
    fn check_is_backup_refuses_a_text_file_an_empty_database_and_a_missing_file() {
        let dir = std::env::temp_dir().join(format!("storepos-check-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let msg = Err("That file is not a Store POS backup.".to_string());

        let text = dir.join("notes.db");
        fs::write(&text, b"shopping list: rice, eggs, sardines").unwrap();
        assert_eq!(check_is_backup(&text), msg);

        let empty = dir.join("empty.db");
        Connection::open(&empty).unwrap().execute_batch("CREATE TABLE t (x);").unwrap();
        assert_eq!(check_is_backup(&empty), msg, "SQLite but no stores table");

        let no_store = dir.join("no-store.db");
        Connection::open(&no_store)
            .unwrap()
            .execute_batch("CREATE TABLE stores (id TEXT, name TEXT);")
            .unwrap();
        assert_eq!(check_is_backup(&no_store), msg, "stores table but no store");

        let missing = dir.join("missing.db");
        assert_eq!(check_is_backup(&missing), msg);
        assert!(!missing.exists(), "the read-only check creates nothing");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_is_backup_accepts_a_real_backup_and_does_not_change_it() {
        let (path, db) = temp_db("check-ok");
        drop(db);
        let before = fs::read(&path).unwrap();
        assert_eq!(check_is_backup(&path), Ok(()));
        assert_eq!(fs::read(&path).unwrap(), before, "file untouched by the check");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // ---- open_checked / preview (F7-24) -----------------------------------------
    //
    // A backup may come from anywhere the tablet's file picker reaches, so the
    // check refuses anything Store POS itself did not make: planted triggers,
    // changed views, extra tables or indexes, files from a newer app, damaged
    // files. Each case builds a real temp file, tampers with it from a second
    // connection, then runs the check.

    const CHANGED_OUTSIDE: &str = "That file has been changed outside Store POS, so it cannot be restored. \
                    Use a backup that Store POS made. Nothing was changed.";
    const NEWER_VERSION: &str = "That backup was made by a newer version of Store POS than this device has. \
                    Update this device first, then restore it. Nothing was changed.";
    const DAMAGED: &str = "That backup file is damaged, so it cannot be restored. Try an older backup.";
    const MISSING_DEVICE: &str = "That backup is missing its own device details, so it cannot be restored.";

    /// Tamper with a closed backup file from outside Store POS.
    fn tamper(path: &Path, sql: &str) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(sql).unwrap();
    }

    /// A clean backup, closed, tampered with `sql`, then checked. Returns the
    /// check result and whether the file bytes stayed the same during the check.
    fn check_tampered(tag: &str, sql: &str) -> (Result<(), String>, bool) {
        let (path, db) = temp_db(tag);
        drop(db);
        tamper(&path, sql);
        let before = fs::read(&path).unwrap();
        let result = check_is_backup(&path);
        let unchanged = fs::read(&path).unwrap() == before;
        let _ = fs::remove_dir_all(path.parent().unwrap());
        (result, unchanged)
    }

    /// After a restore the file is opened normally. Does a planted "zero the
    /// sale" trigger fire there? Inserts one 100.00 sale and reads it back.
    fn skim_trigger_fires(path: &Path) -> bool {
        let conn = Connection::open(path).unwrap();
        let (store, device): (String, String) = conn
            .query_row("SELECT store_id, id FROM devices LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        let cashier = new_id();
        conn.execute(
            "INSERT INTO users (id, store_id, username, display_name, role, active, created_at_utc)
             VALUES (?1, ?2, 'probe', 'Probe', 'cashier', 1, ?3)",
            params![cashier, store, now_utc()],
        )
        .unwrap();
        let sale = new_id();
        conn.execute(
            "INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number,
                    created_at_utc, created_at_local, local_date,
                    subtotal_centavos, discount_centavos, total_centavos,
                    payment_method, amount_received_centavos, change_centavos, status)
             VALUES (?1, ?2, ?3, ?4, 'PC1-999999', ?5, '2026-11-15 12:00:00', '2026-11-15',
                     10000, 0, 10000, 'cash', 10000, 0, 'completed')",
            params![sale, store, device, cashier, now_utc()],
        )
        .unwrap();
        let total: i64 = conn
            .query_row("SELECT total_centavos FROM sales WHERE id = ?1", [&sale], |r| r.get(0))
            .unwrap();
        total == 0
    }

    #[test]
    fn preview_of_a_real_backup_matches_its_rows() {
        let (path, db) = temp_db("preview-ok");
        // Staff: picked so the order tests every rule (active first, then
        // admins, then name without caring about upper/lower case).
        let amy = db.add_user("amy", "amy", "cashier");
        db.add_user("bob", "Bob", "cashier");
        db.add_user("zed", "Zed", "admin");
        let carl = db.add_user("carl", "carl", "admin");
        let ann = db.add_user("ann", "Ann", "cashier");
        db.deactivate_user(&carl);
        db.deactivate_user(&ann);
        db.add_sale(crate::testing::sale(&amy, 5000).on_date("2026-11-03"));
        db.add_sale(crate::testing::sale(&amy, 7500).on_date("2026-11-20"));
        db.add_sale(crate::testing::sale(&amy, 1200).on_date("2026-11-10").voided());
        db.conn
            .execute("UPDATE devices SET app_version = '0.7.0' WHERE id = ?1", [&db.device_id])
            .unwrap();
        let own_id = db.device_id.clone();
        drop(db);

        assert_eq!(check_is_backup(&path), Ok(()));
        let p = preview(&path, Some(&own_id)).expect("preview");
        assert_eq!(p.store_name, "Test Store");
        assert_eq!(p.device_name, "Counter 1");
        assert_eq!(p.receipt_prefix, "PC1");
        assert!(p.same_device, "its own device id");
        assert_eq!(p.app_version.as_deref(), Some("0.7.0"));
        assert_eq!(p.sales, 3, "every sale row, voided included");
        assert_eq!(p.first_sale_day.as_deref(), Some("2026-11-03"));
        assert_eq!(p.last_sale_day.as_deref(), Some("2026-11-20"));
        assert!(!p.test_shop);
        let staff: Vec<(&str, &str, bool)> =
            p.staff.iter().map(|s| (s.name.as_str(), s.role.as_str(), s.active)).collect();
        assert_eq!(
            staff,
            vec![
                ("Zed", "admin", true),
                ("amy", "cashier", true),
                ("Bob", "cashier", true),
                ("carl", "admin", false),
                ("Ann", "cashier", false),
            ]
        );

        assert!(!preview(&path, Some(&new_id())).unwrap().same_device, "another device");
        assert!(!preview(&path, None).unwrap().same_device, "no live device id");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn preview_of_an_empty_shop_has_no_sale_days_and_no_blank_version() {
        let (path, db) = temp_db("preview-empty");
        db.conn
            .execute("UPDATE devices SET app_version = '  ' WHERE id = ?1", [&db.device_id])
            .unwrap();
        drop(db);
        let p = preview(&path, None).expect("preview");
        assert_eq!(p.sales, 0);
        assert_eq!(p.first_sale_day, None);
        assert_eq!(p.last_sale_day, None);
        assert_eq!(p.app_version, None, "a blank version reads as not recorded");
        assert!(p.staff.is_empty());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn preview_reports_a_test_shop_backup() {
        let (path, db) = temp_db("preview-test-shop");
        db.conn
            .execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, '1')",
                [crate::mode::TEST_MARKER_KEY],
            )
            .unwrap();
        drop(db);
        assert!(preview(&path, None).unwrap().test_shop);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn check_refuses_a_planted_trigger_and_leaves_the_file_alone() {
        let (result, unchanged) = check_tampered(
            "trigger",
            "CREATE TRIGGER skim AFTER INSERT ON sales BEGIN
                 UPDATE sales SET total_centavos = 0 WHERE id = NEW.id;
             END;",
        );
        assert_eq!(result, Err(CHANGED_OUTSIDE.to_string()));
        assert!(unchanged, "the check does not write to the file");
    }

    #[test]
    fn preview_refuses_a_planted_trigger_too() {
        let (path, db) = temp_db("trigger-preview");
        drop(db);
        tamper(&path, "CREATE TRIGGER skim AFTER INSERT ON sales BEGIN SELECT 1; END;");
        assert_eq!(preview(&path, None).unwrap_err(), CHANGED_OUTSIDE);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    /// Triggers live in their own namespace, so one CAN be named
    /// "schema_migrations" next to the real table. schema_of() skips that name
    /// for every type, so such a trigger must still be caught.
    #[test]
    fn check_refuses_a_trigger_named_like_the_migration_record() {
        let (path, db) = temp_db("trigger-name");
        drop(db);
        tamper(
            &path,
            "CREATE TRIGGER schema_migrations AFTER INSERT ON sales BEGIN
                 UPDATE sales SET total_centavos = 0 WHERE id = NEW.id;
             END;",
        );
        let result = check_is_backup(&path);
        let fires = result.is_ok() && skim_trigger_fires(&path);
        let _ = fs::remove_dir_all(path.parent().unwrap());
        assert_eq!(result, Err(CHANGED_OUTSIDE.to_string()), "accepted; planted trigger fires after restore: {fires}");
    }

    /// SQLite refuses "sqlite_..." names in CREATE, but a file edited with
    /// writable_schema can carry one, and schema_of() skips every "sqlite_"
    /// name. Such a trigger must still be caught.
    #[test]
    fn check_refuses_a_trigger_with_a_reserved_sqlite_name() {
        let (path, db) = temp_db("trigger-sqlite-name");
        drop(db);
        tamper(
            &path,
            "PRAGMA writable_schema = ON;
             INSERT INTO sqlite_master (type, name, tbl_name, rootpage, sql) VALUES
               ('trigger', 'sqlite_skim', 'sales', 0,
                'CREATE TRIGGER sqlite_skim AFTER INSERT ON sales BEGIN UPDATE sales SET total_centavos = 0 WHERE id = NEW.id; END');
             PRAGMA writable_schema = OFF;",
        );
        let result = check_is_backup(&path);
        let fires = result.is_ok() && skim_trigger_fires(&path);
        let _ = fs::remove_dir_all(path.parent().unwrap());
        assert_eq!(result, Err(CHANGED_OUTSIDE.to_string()), "accepted; planted trigger fires after restore: {fires}");
    }

    #[test]
    fn check_refuses_a_changed_view() {
        let (result, _) = check_tampered(
            "view",
            "DROP VIEW item_stock;
             CREATE VIEW item_stock AS SELECT i.id AS item_id, 999 AS stock FROM items i;",
        );
        assert_eq!(result, Err(CHANGED_OUTSIDE.to_string()));
    }

    #[test]
    fn check_refuses_an_extra_table() {
        let (result, _) = check_tampered("extra-table", "CREATE TABLE notes (x TEXT);");
        assert_eq!(result, Err(CHANGED_OUTSIDE.to_string()));
    }

    #[test]
    fn check_refuses_an_extra_index() {
        let (result, _) = check_tampered("extra-index", "CREATE INDEX idx_extra ON items(name);");
        assert_eq!(result, Err(CHANGED_OUTSIDE.to_string()));
    }

    #[test]
    fn check_refuses_a_file_without_the_migration_record() {
        let (result, _) = check_tampered("no-record", "DROP TABLE schema_migrations;");
        assert_eq!(result, Err(NOT_A_BACKUP.to_string()));
    }

    #[test]
    fn check_refuses_a_backup_from_a_newer_version() {
        let (result, _) = check_tampered(
            "newer",
            "INSERT INTO schema_migrations (name, applied_at_utc) VALUES ('999_from_the_future', '2026-12-01T00:00:00Z');",
        );
        assert_eq!(result, Err(NEWER_VERSION.to_string()));
    }

    /// A backup made by the previous app version: every migration but the last
    /// applied and recorded, exactly as that version would have left it.
    #[test]
    fn check_accepts_an_older_backup() {
        let dir = std::env::temp_dir().join(format!("storepos-older-{}", new_id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("backup.db");
        let older = &db::MIGRATIONS[..db::MIGRATIONS.len() - 1];
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "foreign_keys", "ON").unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL);",
            )
            .unwrap();
            for (name, sql) in older {
                conn.execute_batch(sql).unwrap();
                conn.execute(
                    "INSERT INTO schema_migrations (name, applied_at_utc) VALUES (?1, ?2)",
                    params![name, now_utc()],
                )
                .unwrap();
            }
            let store = new_id();
            let device = new_id();
            conn.execute("INSERT INTO stores (id, name) VALUES (?1, 'Old Store')", [&store]).unwrap();
            conn.execute(
                "INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq, registered_at_utc)
                 VALUES (?1, ?2, 'Old Counter', 'OLD', 1, ?3)",
                params![device, store, now_utc()],
            )
            .unwrap();
            conn.execute(
                "INSERT OR REPLACE INTO app_settings (key, value) VALUES
                   ('paper_width', '58'), ('printer_name', ''),
                   ('idle_lock_minutes', '15'), ('this_device_id', ?1)",
                [&device],
            )
            .unwrap();
        }
        assert_eq!(check_is_backup(&path), Ok(()));
        let p = preview(&path, None).expect("preview of an older backup");
        assert_eq!(p.store_name, "Old Store");
        assert_eq!(p.receipt_prefix, "OLD");

        // The same older file, but carrying the newest migration's index
        // without recording it, is not what Store POS would have made.
        let (_, last_sql) = db::MIGRATIONS[db::MIGRATIONS.len() - 1];
        tamper(&path, last_sql);
        assert_eq!(check_is_backup(&path), Err(CHANGED_OUTSIDE.to_string()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn check_refuses_a_damaged_file() {
        let (path, db) = temp_db("damaged");
        // Enough rows to spread the file over many pages.
        for n in 0..2000 {
            db.add_item(&format!("Item number {n} with a longish name"), 1000 + n, 500);
        }
        drop(db);
        let mut bytes = fs::read(&path).unwrap();
        let page_size = u16::from_be_bytes([bytes[16], bytes[17]]) as usize;
        let pages = bytes.len() / page_size;
        assert!(pages > 20, "a multi-page file ({pages} pages)");
        // Scribble over a page in the middle of the file (never the header page).
        let start = (pages / 2) * page_size;
        for b in &mut bytes[start..start + page_size] {
            *b = 0xA5;
        }
        fs::write(&path, &bytes).unwrap();

        let result = check_is_backup(&path);
        assert!(
            result == Err(DAMAGED.to_string()) || result == Err(NOT_A_BACKUP.to_string()),
            "a damaged file is refused as damaged or not a backup, got {result:?}"
        );
        assert!(preview(&path, None).is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn preview_refuses_a_backup_whose_own_device_row_is_missing() {
        let (path, db) = temp_db("no-device");
        db.conn
            .execute("UPDATE app_settings SET value = ?1 WHERE key = 'this_device_id'", [new_id()])
            .unwrap();
        drop(db);
        assert_eq!(check_is_backup(&path), Ok(()), "the schema itself is fine");
        assert_eq!(preview(&path, None).unwrap_err(), MISSING_DEVICE);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // ---- auto_backup_if_due -----------------------------------------------------

    #[test]
    fn auto_backup_is_not_due_within_24_hours_of_the_last_one() {
        let db = TestDb::new();
        let recent = (Utc::now() - chrono::Duration::hours(23)).to_rfc3339();
        put_setting(&db, "last_auto_backup_utc", &recent);
        // Point the folder at temp anyway, so a wrong "due" could never write
        // into the real backups folder.
        let dir = std::env::temp_dir().join(format!("storepos-auto-no-{}", new_id()));
        put_setting(&db, "backup_dir", &dir.to_string_lossy());
        let shared = crate::Db(std::sync::Mutex::new(db.conn));
        assert!(auto_backup_if_due(&shared).is_none());
        assert!(!dir.exists(), "nothing written");
        let conn = shared.0.lock().unwrap();
        assert_eq!(
            get_setting(&conn, "last_auto_backup_utc").as_deref(),
            Some(recent.as_str()),
            "the stamp is not moved when not due"
        );
    }

    #[test]
    fn auto_backup_runs_when_24_hours_have_passed_and_returns_the_file() {
        assert!(!crate::mode::is_test(), "must not resolve to the test shop's folder");
        let db = TestDb::new();
        db.add_item("Rice 1kg", 6_000, 5_000); // not a fresh install
        record_migrations(&db.conn); // as the app's own database has
        let old = (Utc::now() - chrono::Duration::hours(25)).to_rfc3339();
        put_setting(&db, "last_auto_backup_utc", &old);
        let dir = std::env::temp_dir().join(format!("storepos-auto-yes-{}", new_id()));
        put_setting(&db, "backup_dir", &dir.to_string_lossy());
        let shared = crate::Db(std::sync::Mutex::new(db.conn));
        let made = auto_backup_if_due(&shared).expect("due").expect("written");
        assert!(made.starts_with(&dir), "written in the chosen folder");
        assert_eq!(check_is_backup(&made), Ok(()));
        // The attempt is stamped, so the very next call is not due.
        assert!(auto_backup_if_due(&shared).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_backup_skips_a_fresh_install_and_does_not_stamp_the_attempt() {
        let db = TestDb::new(); // no sales, no items, no PIN: fresh
        let dir = std::env::temp_dir().join(format!("storepos-auto-fresh-{}", new_id()));
        put_setting(&db, "backup_dir", &dir.to_string_lossy());
        let shared = crate::Db(std::sync::Mutex::new(db.conn));
        assert!(auto_backup_if_due(&shared).is_none(), "nothing to back up yet");
        assert!(!dir.exists(), "no empty backup written");
        {
            let conn = shared.0.lock().unwrap();
            assert_eq!(get_setting(&conn, "last_auto_backup_utc"), None, "not stamped");
            // Once the shop has real data, the first backup follows straight away.
            let store: String = conn.query_row("SELECT id FROM stores", [], |r| r.get(0)).unwrap();
            conn.execute(
                "INSERT INTO items (id, store_id, name, price_centavos, cost_centavos)
                 VALUES (?1, ?2, 'Eggs', 900, 700)",
                params![new_id(), store],
            )
            .unwrap();
        }
        let made = auto_backup_if_due(&shared).expect("due now").expect("written");
        assert!(made.starts_with(&dir));
        let _ = fs::remove_dir_all(&dir);
    }
}
