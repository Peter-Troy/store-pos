// Opens the SQLite file, applies versioned migrations, and seeds first-run
// data. The database lives in a normal, visible folder (C:\StorePOS\data),
// as decided in the brief, so it survives anything short of deleting it â€”
// and even then, backups and (from Step 4) the cloud can bring it back.

use rusqlite::Connection;
use std::fs;
use std::path::PathBuf;

use crate::util::{new_id, now_utc};

/// The migration list. ADD NEW MIGRATIONS AT THE END OF THIS LIST (inside the
/// macro), never anywhere else: `MIGRATIONS` below is built from it.
macro_rules! migrations {
    ($($extra:expr),*) => {
        &[
            ("001_init", include_str!("../migrations/001_init.sql")),
            ("002_auth", include_str!("../migrations/002_auth.sql")),
            ("003_sync", include_str!("../migrations/003_sync.sql")),
            ("004_app_version", include_str!("../migrations/004_app_version.sql")),
            ("005_item_images", include_str!("../migrations/005_item_images.sql")),
            ("006_session_manual_lock", include_str!("../migrations/006_session_manual_lock.sql")),
            ("007_analytics_indexes", include_str!("../migrations/007_analytics_indexes.sql")),
            ("008_receipt_number_index", include_str!("../migrations/008_receipt_number_index.sql")),
            $($extra),*
        ]
    };
}

/// Each entry = one migration, applied in order, exactly once.
/// NEVER edit an entry that has shipped â€” add a new one. A backup of the
/// whole database is written automatically before any of these are applied.
/// `pub(crate)` so the test harness can build an in-memory database with the
/// exact same schema as production instead of a hand-written copy that drifts.
pub(crate) const MIGRATIONS: &[(&str, &str)] = migrations!();

/// This build's version, from Cargo.toml (the single source of truth).
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// SQL for "this PC's device id". Other PCs' device rows arrive through sync,
/// so never pick "the" device with LIMIT 1 â€” always use this.
pub const THIS_DEVICE: &str = "(SELECT value FROM app_settings WHERE key = 'this_device_id')";

/// C:\StorePOS\data, or C:\StorePOS-TEST\data in test mode (see mode.rs).
pub fn data_dir() -> PathBuf {
    crate::mode::root().join("data")
}

/// C:\StorePOS\backups, or C:\StorePOS-TEST\backups in test mode.
pub fn backups_dir() -> PathBuf {
    crate::mode::root().join("backups")
}

pub fn db_path() -> PathBuf {
    data_dir().join("store-pos.db")
}

/// Removes this database's cloud sign-ins (the refresh key that lets a device
/// act as the store's cloud account, and the account email). Used where data
/// must not be able to sign in anywhere: the test shop, every backup that
/// leaves the tablet's own folder (backup::shareable_copy, T7-11), and the
/// setup of a new store (commands::auth::first_run_setup).
pub(crate) const STRIP_CLOUD_SIGN_IN: &str =
    "DELETE FROM app_settings WHERE substr(key, 1, 14) = 'cloud_refresh_' OR substr(key, 1, 12) = 'cloud_email_'";

pub fn open_and_migrate() -> Result<Connection, Box<dyn std::error::Error>> {
    fs::create_dir_all(data_dir())?;
    let conn = Connection::open(db_path())?;

    // WAL = safe against power cuts mid-write; foreign keys = catch bad rows early.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    tune_reads(&conn)?;

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
           name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL);",
    )?;

    // Before ANY change: data that a newer version has already upgraded must
    // not be opened by this older one (Step 5, S5-20).
    check_not_newer(&conn)?;

    for (name, sql) in MIGRATIONS {
        let already: bool = conn
            .prepare("SELECT 1 FROM schema_migrations WHERE name = ?1")?
            .exists([name])?;
        if already {
            continue;
        }
        // The brief requires a backup before a schema change. A failed backup
        // must not stop the store from opening, so it only warns.
        if let Err(e) = backup_before_migration(&conn, name) {
            eprintln!("warning: could not back up before migration {name}: {e}");
        }
        conn.execute_batch(sql)?;
        conn.execute(
            "INSERT INTO schema_migrations (name, applied_at_utc) VALUES (?1, ?2)",
            rusqlite::params![name, now_utc()],
        )?;
    }

    seed_first_run(&conn)?;
    if crate::mode::is_test() {
        // Marks this file as a test shop for good, so the real shop can refuse
        // to restore it (backup::restore) or to sync it if it is ever copied
        // over the real database. Written on every open, so even a real backup
        // restored INTO test mode is marked from then on.
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, '1')",
            [crate::mode::TEST_MARKER_KEY],
        )?;
        // A real backup restored here brings the real shop's cloud sign-ins
        // with it. The test shop never uses them, and they do not belong in a
        // folder that is meant to be copied about and thrown away.
        conn.execute(STRIP_CLOUD_SIGN_IN, [])?;
    } else {
        // The real shop on a test shop's file: lock the cloud (see mode.rs).
        // If the check itself fails, lock: a safety lock must fail shut.
        crate::mode::set_test_data_in_real_shop(crate::mode::test_marker(&conn).unwrap_or(true));
    }
    close_orphan_sessions(&conn)?;
    stamp_app_version(&conn)?;
    Ok(conn)
}

/// Refuse data that a NEWER version of the app has already upgraded.
///
/// This happens when an older installer is run on a PC after a newer version
/// has changed the database (for example, rolling back by hand). The older app
/// does not know the newer tables and columns, so it could write rows that
/// break them, or that the newer version later misreads. Opening nothing is
/// the safe answer: the data stays exactly as it was, and installing the newer
/// version again opens it normally.
///
/// "Newer" means the file records a migration this build does not have. A
/// newer version with no database change is harmless, so it is not refused.
pub(crate) fn check_not_newer(conn: &Connection) -> Result<(), String> {
    let known: std::collections::HashSet<&str> = MIGRATIONS.iter().map(|(name, _)| *name).collect();
    let applied: Vec<String> = conn
        .prepare("SELECT name FROM schema_migrations")
        .and_then(|mut stmt| stmt.query_map([], |r| r.get::<_, String>(0))?.collect())
        .map_err(|e| format!("Could not read the database's version: {e}"))?;
    if applied.iter().all(|name| known.contains(name.as_str())) {
        return Ok(());
    }
    // Which version last opened it, when the file says (stamped on every open).
    let last_used: Option<String> = conn
        .query_row(
            &format!("SELECT app_version FROM devices WHERE id = {THIS_DEVICE}"),
            [],
            |r| r.get(0),
        )
        .ok()
        .flatten()
        .filter(|v: &String| !v.trim().is_empty());
    Err(match last_used {
        Some(v) => format!(
            "This data was last used by Store POS version {v}, which is newer than the version on this PC \
             ({APP_VERSION}). Install version {v} or later, then try again. Nothing was changed."
        ),
        None => format!(
            "This data was last used by a newer version of Store POS than the one on this PC ({APP_VERSION}). \
             Install the newest version, then try again. Nothing was changed."
        ),
    })
}

/// How much of the database file SQLite may read through a memory map.
///
/// This is SQLite's own maximum (just under 2 GB). It is a ceiling, not an
/// amount of memory taken: Windows maps pages only as they are actually read,
/// and they stay in the normal file cache, which the system can reclaim at any
/// time. A database larger than this still works — the part past the ceiling is
/// read the ordinary way.
const MMAP_CEILING_BYTES: i64 = 2_147_418_112;

/// How this connection reads the file. Nothing here changes any data.
///
/// By default SQLite keeps a 2 MB page cache and asks Windows for a block at a
/// time for everything else, so reading a 280 MB database means hundreds of
/// thousands of small read calls, each one copying a 4 KB page. Reading through
/// a memory map hands SQLite the page where it already sits in the file cache,
/// with no call and no copy.
///
/// It only matters once a shop has years of history. Measured on a scratch
/// database of two years of selling (156,427 sales, 282 MB), the Analytics
/// screen for a whole year went from about 3.8 seconds to about 1.1; the
/// shop's real database today, with thirteen sales, is far too small for
/// either setting to make any difference.
///
/// The trade: with a memory map, a disk fault in the middle of a read arrives
/// as a Windows memory error instead of a tidy SQLite error. That means a
/// failing disk or a file damaged underneath us, which the till could not keep
/// selling through either way, and WAL plus the backups are what protect the
/// data there. Writing is untouched — this changes reads only.
///
/// Used by `open_and_migrate`, and by the Analytics speed test, so that what
/// the test measures is what the app actually does.
pub(crate) fn tune_reads(conn: &Connection) -> rusqlite::Result<()> {
    // execute_batch, not pragma_update: this pragma reports the value it
    // settled on, and a returned row is not an error here.
    conn.execute_batch(&format!("PRAGMA mmap_size = {MMAP_CEILING_BYTES};"))
}

/// Open the shop database a second time, READ-ONLY, for the Analytics screen.
///
/// Why a second connection at all: every till action goes through the one
/// connection in `Db`, one at a time. A year of Analytics on a busy store holds
/// a connection for most of a second, and a checkout on the same PC would wait
/// behind it. The database is in WAL mode, so a reader on its OWN connection
/// and a writer never wait for each other.
///
/// Read-only is enforced by SQLite itself: any write through this connection is
/// refused, so a slip in a report can never change the shop's data.
///
/// Opened only after `open_and_migrate` has run (the schema is already current)
/// and closed by `backup::restore` before it swaps the file.
pub fn open_reader() -> rusqlite::Result<Connection> {
    open_reader_at(&db_path())
}

pub(crate) fn open_reader_at(path: &std::path::Path) -> rusqlite::Result<Connection> {
    use rusqlite::OpenFlags;
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // A WAL reader almost never waits, but on the rare moment the writer is
    // tidying the log it may; wait briefly rather than fail the screen.
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    tune_reads(&conn)?;
    Ok(conn)
}

/// Record which version this PC runs, and queue it for the other PCs to see.
/// Also runs after a backup is restored, so an old file never reports an old version.
fn stamp_app_version(conn: &Connection) -> rusqlite::Result<()> {
    let changed = conn.execute(
        &format!(
            "UPDATE devices SET app_version = ?1
             WHERE id = {THIS_DEVICE} AND COALESCE(app_version, '') <> ?1"
        ),
        [APP_VERSION],
    )?;
    if changed > 0 {
        let id = crate::sync::this_device_id(conn);
        crate::sync::enqueue(conn, "devices", &id)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    }
    Ok(())
}

/// Write a complete, consistent copy of the database before changing its shape.
///
/// VACUUM INTO (rather than copying the file) is deliberate: in WAL mode the
/// newest writes can still be sitting in a side file, so a plain file copy can
/// miss them. VACUUM INTO always produces one clean, complete database file.
fn backup_before_migration(
    conn: &Connection,
    migration: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    // Nothing worth saving before the very first migration builds the schema.
    let has_tables: bool = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name != 'schema_migrations'")?
        .exists([])?;
    if !has_tables {
        return Ok(());
    }
    // Nor while a brand-new database is still being built: no shop exists yet
    // (the store row is written after the migrations). Without this, every
    // fresh start and every "Reset test shop" left six empty backup files.
    let has_store: bool = conn
        .prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'stores'")?
        .exists([])?
        && conn.prepare("SELECT 1 FROM stores")?.exists([])?;
    if !has_store {
        return Ok(());
    }

    fs::create_dir_all(backups_dir())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let target = backups_dir().join(format!("store-pos-before-{migration}-{stamp}.db"));
    // SQLite needs the path as a string literal; single quotes are escaped.
    let escaped = target.to_string_lossy().replace('\'', "''");
    conn.execute_batch(&format!("VACUUM INTO '{escaped}'"))?;
    Ok(())
}

/// First launch on a fresh PC: create the store and this device.
///
/// Note what is NOT created: staff accounts. Step 3 onward, the first admin
/// is created by the owner on the first-run screen, with a PIN. A user row
/// with no PIN can never log in, which is also what makes upgrading a Step 2
/// database safe â€” its placeholder accounts simply cannot be used.
fn seed_first_run(conn: &Connection) -> rusqlite::Result<()> {
    let has_store: bool = conn.prepare("SELECT 1 FROM stores")?.exists([])?;
    if has_store {
        return Ok(());
    }

    let store_id = new_id();
    let device_id = new_id();
    conn.execute(
        "INSERT INTO stores (id, name) VALUES (?1, ?2)",
        // The owner sets the real name during setup. A test shop says what it is.
        rusqlite::params![
            store_id,
            if crate::mode::is_test() {
                "Test Shop"
            } else {
                "My Store"
            }
        ],
    )?;
    // A test shop's receipts start "TST-", so a test slip is never mistaken
    // for a real one.
    let prefix = if crate::mode::is_test() { "TST" } else { "PC1" };
    conn.execute(
        "INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq, registered_at_utc)
         VALUES (?1, ?2, ?3, ?4, 1, ?5)",
        rusqlite::params![device_id, store_id, "Counter 1", prefix, now_utc()],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO app_settings (key, value) VALUES
           ('paper_width', '58'),
           ('printer_name', ''),
           ('idle_lock_minutes', '15'),
           ('this_device_id', ?1)",
        rusqlite::params![device_id],
    )?;
    // Queue the new store and PC for the first sync. (On an older database,
    // migration 003 queued everything that already existed.)
    crate::sync::enqueue(conn, "stores", &store_id)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    crate::sync::enqueue(conn, "devices", &device_id)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    Ok(())
}

/// Sessions on THIS PC left open because the app was closed or the PC lost
/// power. Closing them at startup keeps "who is signed in" honest. Other PCs'
/// sessions (copied in by sync) are theirs to close, never ours.
fn close_orphan_sessions(conn: &Connection) -> rusqlite::Result<()> {
    let ids: Vec<String> = conn
        .prepare(&format!(
            "SELECT id FROM device_sessions WHERE ended_at_utc IS NULL AND device_id = {THIS_DEVICE}"
        ))?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for id in ids {
        conn.execute(
            "UPDATE device_sessions SET ended_at_utc = ?1, end_reason = 'app_closed' WHERE id = ?2",
            rusqlite::params![now_utc(), id],
        )?;
        crate::sync::enqueue(conn, "device_sessions", &id)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::testing::TestDb;
    use crate::util::{new_id, now_utc};

    /// The harness builds the schema without the migration ledger; add it,
    /// filled in exactly as open_and_migrate would leave it.
    fn with_ledger(db: &TestDb) {
        db.conn
            .execute_batch("CREATE TABLE schema_migrations (name TEXT PRIMARY KEY, applied_at_utc TEXT NOT NULL);")
            .unwrap();
        for (name, _) in super::MIGRATIONS {
            db.conn
                .execute(
                    "INSERT INTO schema_migrations (name, applied_at_utc) VALUES (?1, ?2)",
                    rusqlite::params![name, now_utc()],
                )
                .unwrap();
        }
    }

    #[test]
    fn data_from_this_version_opens() {
        let db = TestDb::new();
        with_ledger(&db);
        assert_eq!(super::check_not_newer(&db.conn), Ok(()));
    }

    #[test]
    fn data_from_an_older_version_opens() {
        // An older file simply lacks the latest migrations; they are applied next.
        let db = TestDb::new();
        with_ledger(&db);
        let last = super::MIGRATIONS.last().unwrap().0;
        db.conn
            .execute("DELETE FROM schema_migrations WHERE name = ?1", [last])
            .unwrap();
        assert_eq!(super::check_not_newer(&db.conn), Ok(()));
    }

    #[test]
    fn data_upgraded_by_a_newer_version_is_refused_and_names_that_version() {
        let db = TestDb::new();
        with_ledger(&db);
        db.conn
            .execute("INSERT INTO schema_migrations (name, applied_at_utc) VALUES ('999_from_the_future', ?1)", [now_utc()])
            .unwrap();
        db.conn
            .execute(
                &format!(
                    "UPDATE devices SET app_version = '9.9.9' WHERE id = {}",
                    super::THIS_DEVICE
                ),
                [],
            )
            .unwrap();
        let err = super::check_not_newer(&db.conn).unwrap_err();
        assert!(
            err.contains("version 9.9.9"),
            "says which version to install: {err}"
        );
        assert!(err.contains("Nothing was changed"), "{err}");
    }

    #[test]
    fn a_newer_file_with_no_version_recorded_is_still_refused() {
        let db = TestDb::new();
        with_ledger(&db);
        db.conn
            .execute("INSERT INTO schema_migrations (name, applied_at_utc) VALUES ('999_from_the_future', ?1)", [now_utc()])
            .unwrap();
        db.conn
            .execute(
                &format!(
                    "UPDATE devices SET app_version = NULL WHERE id = {}",
                    super::THIS_DEVICE
                ),
                [],
            )
            .unwrap();
        let err = super::check_not_newer(&db.conn).unwrap_err();
        assert!(err.contains("newer version"), "{err}");
    }

    /// Guard against the schema and the engine drifting apart again. The
    /// "Lock screen" menu item writes 'manual_lock', but migration 002 only
    /// allowed three reasons, so every deliberate lock was refused by the
    /// CHECK constraint and the session stayed open (QA finding F-014).
    /// Migration 006 widened it; this test fails if the list ever narrows.
    #[test]
    fn every_end_reason_the_engine_writes_is_allowed_by_the_schema() {
        let db = TestDb::new();
        let user_id = db.add_user("tess", "Tess", "cashier");

        // The exact list `logout` in commands/auth.rs accepts.
        for reason in ["logout", "idle_lock", "manual_lock", "app_closed"] {
            let session_id = new_id();
            db.conn
                .execute(
                    "INSERT INTO device_sessions (id, store_id, device_id, user_id, started_at_utc)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![session_id, db.store_id, db.device_id, user_id, now_utc()],
                )
                .expect("open a session");
            db.conn
                .execute(
                    "UPDATE device_sessions SET ended_at_utc = ?1, end_reason = ?2 WHERE id = ?3",
                    rusqlite::params![now_utc(), reason, session_id],
                )
                .unwrap_or_else(|e| panic!("end_reason '{reason}' was refused by the schema: {e}"));
        }

        // And it is still a closed list: anything else is a bug, not a reason.
        let session_id = new_id();
        db.conn
            .execute(
                "INSERT INTO device_sessions (id, store_id, device_id, user_id, started_at_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![session_id, db.store_id, db.device_id, user_id, now_utc()],
            )
            .expect("open a session");
        assert!(
            db.conn
                .execute(
                    "UPDATE device_sessions SET end_reason = 'went_for_lunch' WHERE id = ?1",
                    rusqlite::params![session_id],
                )
                .is_err(),
            "an unknown end_reason should still be refused"
        );
    }

    /// The rebuild in migration 006 must leave 002's indexes in place: the
    /// "who is signed in" list and the per-user session history lean on them.
    #[test]
    fn the_session_indexes_survive_the_rebuild() {
        let db = TestDb::new();
        for index in ["idx_device_sessions_user", "idx_device_sessions_open"] {
            let exists: bool = db
                .conn
                .prepare("SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1")
                .expect("prepare")
                .exists([index])
                .expect("query");
            assert!(exists, "{index} is missing after the migrations ran");
        }
        // The rebuild's scratch table must not be left behind.
        let leftover: bool = db
            .conn
            .prepare("SELECT 1 FROM sqlite_master WHERE name = 'device_sessions_new'")
            .expect("prepare")
            .exists([])
            .expect("query");
        assert!(
            !leftover,
            "device_sessions_new was left behind by migration 006"
        );
    }
}
