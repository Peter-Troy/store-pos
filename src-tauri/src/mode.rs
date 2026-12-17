// Real shop or test shop.
//
// The app normally opens the real shop in C:\StorePOS. Started with `--test`
// (the "Store POS (TEST)" shortcut) or with STOREPOS_TEST=1 (`npm run
// tauri:test`), it opens a completely separate shop in C:\StorePOS-TEST:
// its own database, backups and spreadsheets, and NO cloud at all. That is
// enforced here in the engine, not just hidden on screen:
//   * every folder the app uses comes from `root()`;
//   * `sync::current_env` reports "off" and `sync::env_config` refuses, so no
//     request can ever reach Supabase from a test shop;
//   * the test database carries a marker (app_settings 'test_shop') so the
//     REAL shop refuses to restore a test backup, and locks the cloud if a
//     test file is ever copied over the real database by hand.
//
// The mode is decided once, at launch, and never changes while the app runs.

use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static TEST_MODE: OnceLock<bool> = OnceLock::new();

/// The REAL shop has opened a database that carries the test marker — a test
/// shop file copied over the real one by hand, say. Its made-up sales, staff
/// and PCs must never reach the live cloud, so the cloud is locked exactly as
/// in test mode until a real backup is restored. Re-worked out on every open
/// (`db::open_and_migrate`), so a restore clears it.
static TEST_DATA_IN_REAL_SHOP: AtomicBool = AtomicBool::new(false);

/// app_settings key written into every test database.
pub const TEST_MARKER_KEY: &str = "test_shop";

/// Android only (Step 7): the app's own private folder, which Tauri gives us
/// at start-up (`lib.rs` sets it before the database opens). Android has no
/// C: drive, and an app may only write inside its own folder.
#[cfg(target_os = "android")]
static APP_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The app id of the separate "Store POS TEST" app on Android. Android has no
/// start-up switches like `--test`, so the TEST app is a second app with its
/// own id (built with STOREPOS_ANDROID_TEST=1, see the Android build.gradle.kts).
pub const ANDROID_TEST_APP_ID: &str = "com.storepos.app.test";

/// Tell the engine where the Android app's own folder is. First call wins.
#[cfg(target_os = "android")]
pub fn set_app_dir(dir: PathBuf) {
    let _ = APP_DIR.set(dir);
}

/// Read the launch switches. Called once, first thing in `run()`.
pub fn init_from_launch() -> bool {
    let by_flag = std::env::args().any(|a| a == "--test");
    let by_env = std::env::var("STOREPOS_TEST")
        .map(|v| v.trim() == "1")
        .unwrap_or(false);
    // On Android: is this the separate TEST app? Always false on Windows.
    let by_app_id = running_as_android_test_app();
    let test = by_flag || by_env || by_app_id;
    let _ = TEST_MODE.set(test);
    test
}

/// True when this run is the test shop. False until `init_from_launch` runs,
/// which is never in `cargo test`: the automated tests use their own
/// in-memory or temp-folder databases and never reach these folders anyway.
pub fn is_test() -> bool {
    TEST_MODE.get().copied().unwrap_or(false)
}

/// The top folder for everything this run writes.
pub fn root() -> PathBuf {
    root_for(is_test())
}

/// Windows: C:\StorePOS or C:\StorePOS-TEST, exactly as before Step 7.
#[cfg(not(target_os = "android"))]
pub(crate) fn root_for(test: bool) -> PathBuf {
    PathBuf::from(if test {
        r"C:\StorePOS-TEST"
    } else {
        r"C:\StorePOS"
    })
}

/// Android: a folder inside the app's own private folder.
#[cfg(target_os = "android")]
pub(crate) fn root_for(test: bool) -> PathBuf {
    match APP_DIR.get() {
        Some(base) => android_root_for(base, test),
        // Only before lib.rs has set the folder, which it does before anything
        // opens a file. A path that cannot be written makes the open fail
        // loudly instead of writing somewhere unexpected.
        None => PathBuf::from("/storepos-app-folder-not-set"),
    }
}

/// The Android rule on its own, so a test can check it on Windows too. The
/// real and test shops are side by side, never one inside the other. (The
/// TEST app also has its own app id, so Android gives it a separate private
/// folder anyway; this keeps the two apart even if that ever changed.)
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn android_root_for(base: &std::path::Path, test: bool) -> PathBuf {
    base.join(if test { "StorePOS-TEST" } else { "StorePOS" })
}

/// Android: this process's name is its app id (the first part of
/// /proc/self/cmdline). Only the exact TEST app id counts.
#[cfg(target_os = "android")]
fn running_as_android_test_app() -> bool {
    std::fs::read("/proc/self/cmdline")
        .map(|bytes| is_android_test_app_id(&bytes))
        .unwrap_or(false)
}

#[cfg(not(target_os = "android"))]
fn running_as_android_test_app() -> bool {
    false
}

/// Does this /proc/self/cmdline content name the TEST app? The name ends at
/// the first zero byte; anything after it is ignored.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn is_android_test_app_id(cmdline: &[u8]) -> bool {
    let name = cmdline.split(|b| *b == 0).next().unwrap_or_default();
    name == ANDROID_TEST_APP_ID.as_bytes()
}

/// The refusal every cloud entry point gives in test mode.
pub const NO_CLOUD_IN_TEST: &str =
    "This is the TEST shop. It never connects to the cloud, so your real shop's data stays untouched.";

/// The refusal when the real shop is running on a test shop's data.
pub const NO_CLOUD_WITH_TEST_DATA: &str =
    "This PC is running on TEST-SHOP data, so cloud sync is switched off \
     to keep made-up sales out of your real records. Restore a real backup in Settings > Backups.";

/// Does this database carry the test-shop marker? PRESENT means test,
/// whatever value it holds: a marker someone edited to "0" still counts.
/// An unreadable answer counts as "no" here; see `test_marker` for the
/// version that lets the caller decide.
pub fn has_test_marker(conn: &Connection) -> bool {
    test_marker(conn).unwrap_or(false)
}

/// The same question, with a database error passed back instead of guessed.
pub fn test_marker(conn: &Connection) -> rusqlite::Result<bool> {
    conn.prepare("SELECT 1 FROM app_settings WHERE key = ?1")?
        .exists([TEST_MARKER_KEY])
}

pub fn set_test_data_in_real_shop(on: bool) {
    TEST_DATA_IN_REAL_SHOP.store(on, Ordering::SeqCst);
}

pub fn test_data_in_real_shop() -> bool {
    !is_test() && TEST_DATA_IN_REAL_SHOP.load(Ordering::SeqCst)
}

/// Why the cloud is locked right now, or None when it may be used. Every
/// cloud entry point asks this (sync::current_env, sync::env_config,
/// commands::sync::check_env).
pub fn cloud_block_reason() -> Option<&'static str> {
    block_reason_for(is_test(), TEST_DATA_IN_REAL_SHOP.load(Ordering::SeqCst))
}

/// The rule itself, apart from the app-wide switches, so a test can check it
/// without flipping a switch other tests running alongside depend on.
fn block_reason_for(test_mode: bool, marked_file: bool) -> Option<&'static str> {
    if test_mode {
        Some(NO_CLOUD_IN_TEST)
    } else if marked_file {
        Some(NO_CLOUD_WITH_TEST_DATA)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_shop_lives_in_its_own_top_folder_never_inside_the_real_one() {
        let real = root_for(false);
        let test = root_for(true);
        assert_eq!(real, PathBuf::from(r"C:\StorePOS"));
        assert_eq!(test, PathBuf::from(r"C:\StorePOS-TEST"));
        assert!(
            !test.starts_with(&real),
            "the test folder must not sit inside the real one"
        );
        assert!(!real.starts_with(&test));
    }

    #[test]
    fn on_android_the_two_shops_sit_side_by_side_inside_the_app_folder() {
        let base = PathBuf::from("/data/user/0/com.storepos.app/files");
        let real = android_root_for(&base, false);
        let test = android_root_for(&base, true);
        assert!(
            real.starts_with(&base) && test.starts_with(&base),
            "both stay inside the app's own folder"
        );
        assert_ne!(real, test);
        assert!(
            !test.starts_with(&real),
            "the test folder must not sit inside the real one"
        );
        assert!(!real.starts_with(&test));
    }

    #[test]
    fn only_the_exact_android_test_app_id_opens_the_test_shop() {
        assert!(is_android_test_app_id(b"com.storepos.app.test\0"));
        assert!(
            is_android_test_app_id(b"com.storepos.app.test"),
            "with or without the closing zero"
        );
        assert!(
            !is_android_test_app_id(b"com.storepos.app\0"),
            "the real app is the real shop"
        );
        assert!(
            !is_android_test_app_id(b"com.storepos.app.testing\0"),
            "a longer name is not the test app"
        );
        assert!(
            !is_android_test_app_id(b"com.storepos.app.test:sync\0"),
            "a helper process name is not the test app"
        );
        assert!(!is_android_test_app_id(b""));
        assert!(
            !is_android_test_app_id(b"\0com.storepos.app.test"),
            "only the first part counts"
        );
    }

    #[test]
    fn the_marker_counts_when_present_whatever_its_value() {
        let db = crate::testing::TestDb::new();
        assert!(!has_test_marker(&db.conn), "a real shop has no marker");
        for value in ["1", "0", ""] {
            db.conn
                .execute(
                    "INSERT OR REPLACE INTO app_settings (key, value) VALUES (?1, ?2)",
                    [TEST_MARKER_KEY, value],
                )
                .unwrap();
            assert!(
                has_test_marker(&db.conn),
                "value {value:?} must still count as a test shop"
            );
        }
    }

    #[test]
    fn the_cloud_is_locked_in_test_mode_and_for_a_test_file_in_the_real_shop() {
        assert_eq!(block_reason_for(true, false), Some(NO_CLOUD_IN_TEST));
        assert_eq!(block_reason_for(true, true), Some(NO_CLOUD_IN_TEST));
        assert_eq!(block_reason_for(false, true), Some(NO_CLOUD_WITH_TEST_DATA));
        assert_eq!(
            block_reason_for(false, false),
            None,
            "the real shop on its own data syncs as normal"
        );
    }

    #[test]
    fn cargo_test_runs_count_as_the_real_mode_unless_switched() {
        // Nothing in the test binary calls init_from_launch.
        assert!(!is_test());
    }
}
