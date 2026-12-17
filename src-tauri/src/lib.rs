// Engine entry point: opens the database, then exposes the commands the UI
// may call. The UI can only do what is listed in generate_handler! below.
//
// From Step 3 the engine also owns permissions: the commands marked admin
// check the acting user's role in the database rather than trusting the
// screen that called them.

mod auth;
mod backup;
mod commands;
mod db;
mod license; // no license code, no app (Windows PCs)
mod limits; // safety limits on typed numbers (F7-12, F7-14)
mod mode;
mod printer;
mod receipt;
mod sample;
mod sync;
#[cfg(target_os = "android")]
mod tablet_backup;
#[cfg(test)]
mod testing; // shared in-memory database harness for `cargo test`
#[cfg(test)]
mod till_speed; // how fast the cashier screen is on years of history (ignored by default)
mod util;
// No automatic updates (owner's decision, 2026-12-12): a new version is
// installed by hand on each PC, by USB stick or over AnyDesk. See
// docs/release-checklist.md.

use std::sync::Mutex;

/// Shared database handle. SQLite is fast enough for a till that a single
/// connection behind a mutex is the simplest correct choice.
pub struct Db(pub Mutex<rusqlite::Connection>);

/// A second, READ-ONLY connection used only by the Analytics screen, so a long
/// report never makes a checkout on this PC wait (see `db::open_reader`).
/// Empty until Analytics is first opened. `backup::restore` empties it before
/// swapping the database file and keeps it locked until the swap is done.
///
/// Lock order, to rule out two tasks each holding the lock the other wants:
/// `Db` first, then `ReportDb` (only restore holds both). Analytics never takes
/// `Db` while it holds `ReportDb`.
pub struct ReportDb(pub Mutex<Option<rusqlite::Connection>>);

/// A plain Windows message box for a failure before the window exists.
#[cfg(windows)]
pub(crate) fn startup_error(message: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (text, title) = (wide(message), wide("Store POS"));
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
pub(crate) fn startup_error(message: &str) {
    eprintln!("{message}");
}

/// Opens the shop's folder and database, then starts the background work.
/// An Err is a reason the app cannot run, in plain words; `fail_at_startup`
/// shows it. Nothing has been opened or changed when an Err comes back.
fn start_engine(app: &mut tauri::App, test_mode: bool) -> Result<(), String> {
    use tauri::Manager;
    // Android (Step 7): every folder lives inside the app's own private
    // folder, so tell mode.rs where that is before anything opens a file.
    #[cfg(target_os = "android")]
    match app.path().app_data_dir() {
        Ok(dir) => {
            // Second, independent check that the TEST app is the test shop
            // (fail shut). Android names the app's folder after its app id, so
            // the folder name and the mode must agree. If they do not, stop
            // before any database is opened, rather than let the TEST app act
            // as the real shop (cloud unlocked) or the real app as the test shop.
            let folder_says_test =
                dir.file_name().and_then(|n| n.to_str()) == Some(mode::ANDROID_TEST_APP_ID);
            if folder_says_test != mode::is_test() {
                return Err(
                    "Store POS could not tell whether this is the TEST app or the real app, \
                            so it stopped to keep your data safe."
                        .into(),
                );
            }
            mode::set_app_dir(dir)
        }
        Err(e) => {
            return Err(format!(
                "Android did not give the app a folder for its data.\n\n{e}"
            ))
        }
    }
    // After the folder is known (a saved code lives in it), and before any
    // command can run: until this has an answer the app counts as locked.
    license::check_at_start();
    // Opened here, after the single-instance check, never before it: a
    // second copy must not touch the database (it would, for example,
    // close the first window's signed-in session as "app closed").
    let conn = db::open_and_migrate()
        .map_err(|e| format!("The store database could not be opened.\n\n{e}"))?;
    app.manage(Db(Mutex::new(conn)));
    app.manage(ReportDb(Mutex::new(None)));
    if test_mode {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_title("Store POS - TEST SHOP (not your real shop)");
        }
    }
    // Cloud sync and daily backups run quietly in the background for as
    // long as the app is open. Selling never waits for them.
    sync::set_app_handle(app.handle().clone());
    tauri::async_runtime::spawn(sync::background_loop(app.handle().clone()));
    // Keep this last: it tells the screen it may now call everything else
    // (`startup_state`).
    app.manage(EngineReady);
    Ok(())
}

/// Windows: a message box, then stop, exactly as before Step 7 (without it
/// the window would simply never appear).
/// Android: there is no message box, so the reason is kept for the app's own
/// screen (`startup_state`, shown by App.tsx) and the window stays open.
/// No database is managed, so no other command can run.
fn fail_at_startup(app: &mut tauri::App, problem: String) {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        startup_error(&problem); // also into Android's log
                                 // The failure card cannot show the orange test banner (nothing else has
                                 // started), so the TEST app says which app it is in the message itself.
        let problem = if mode::is_test() {
            format!("(Store POS TEST app) {problem}")
        } else {
            problem
        };
        app.manage(StartupProblem(problem));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        startup_error(&problem);
        std::process::exit(1);
    }
}

/// Android: why the app could not start (see `fail_at_startup`).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct StartupProblem(pub String);

/// Managed once `start_engine` has finished everything.
struct EngineReady;

/// How far the engine has got. The screen's copy of this is in types.ts.
#[derive(Debug, PartialEq, serde::Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum StartupState {
    Starting,
    Ready,
    Failed { problem: String },
}

fn startup_state_from(ready: bool, problem: Option<String>) -> StartupState {
    match problem {
        Some(problem) => StartupState::Failed { problem },
        None if ready => StartupState::Ready,
        None => StartupState::Starting,
    }
}

/// The first thing the screen asks, repeatedly, until it stops being
/// "starting". It has to: the window is created BEFORE `.setup()` runs, and on
/// Android the screen can be calling the engine while the database is still
/// opening (F7-31). Needs no database, so it answers at any moment, including
/// when the database failed to open.
#[tauri::command]
fn startup_state(app: tauri::AppHandle) -> StartupState {
    use tauri::Manager;
    startup_state_from(
        app.try_state::<EngineReady>().is_some(),
        app.try_state::<StartupProblem>().map(|p| p.0.clone()),
    )
}

// On Android (Step 7) this is where the app starts: Android loads the engine
// as a library and calls the function this tag marks. On Windows, main.rs
// calls run() directly and the tag does nothing.
#[cfg_attr(
    any(target_os = "android", target_os = "ios"),
    tauri::mobile_entry_point
)]
pub fn run() {
    // Real shop or test shop: decided once, before anything opens a folder.
    let test_mode = mode::init_from_launch();

    let builder = tauri::Builder::default();

    // Desktop only. These two plugins do not exist on Android (Step 7):
    // Android already runs a single copy of an app, and a tablet uses screen
    // pinning instead of "start with Windows". Same condition as Cargo.toml.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    let builder = builder
        // Must be the first plugin: a second launch is caught before anything
        // else starts, and the window that is already open comes to the front.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            use tauri::{Emitter, Manager};
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
            // Only one copy runs at a time, so clicking the OTHER shortcut
            // (real while the test shop is open, or the reverse) just brings
            // this window forward. Say so, or it looks like the click worked.
            let wanted_test = args.iter().any(|a| a == "--test");
            if wanted_test != mode::is_test() {
                let _ = app.emit("other-shop-refused", wanted_test);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent, // required argument; unused on Windows
            None,
        ));

    // Android only (Step 7, T7-11): backups into the tablet's Documents folder,
    // the file picker and the "save as" screen. Same condition as Cargo.toml.
    #[cfg(target_os = "android")]
    let builder = builder.plugin(tauri_plugin_storepos_files::init());

    builder
        .manage(sync::SyncShared::new())
        .setup(move |app| {
            if let Err(problem) = start_engine(app, test_mode) {
                fail_at_startup(app, problem);
            }
            Ok(())
        })
        // `license::gate` stands in front of every command below.
        .invoke_handler(license::gate(tauri::generate_handler![
            // is the engine ready yet, or why could it not start
            startup_state,
            // this PC's license code
            license::license_status,
            license::enter_license,
            // setup, login, logout
            commands::auth::setup_status,
            commands::auth::first_run_setup,
            commands::auth::list_login_users,
            commands::auth::login,
            commands::auth::logout,
            commands::auth::change_pin,
            // staff accounts (admin)
            commands::staff::list_staff,
            commands::staff::save_staff,
            commands::staff::set_staff_active,
            commands::staff::reset_pin,
            commands::staff::active_sessions,
            // activity log and per-cashier reports (admin)
            commands::activity::activity_feed,
            commands::activity::cashier_report,
            commands::activity::my_sales_today,
            // analytics (admin)
            commands::analytics::analytics_summary,
            commands::analytics::analytics_time,
            commands::analytics::analytics_items,
            commands::analytics::analytics_people,
            commands::analytics::analytics_stock,
            commands::analytics::export_report_csv,
            // the TEST shop's own buttons (refused outside test mode)
            commands::test_shop::sample_logins,
            commands::test_shop::test_shop_reset,
            // items & stock (admin, except lookups the till needs)
            commands::items::list_items,
            commands::items::find_item_by_barcode,
            commands::items::save_item,
            commands::items::set_item_archived,
            commands::items::quick_add_item,
            commands::items::get_item_image,
            commands::items::set_item_image,
            commands::items::remove_item_image,
            commands::stock::adjust_stock,
            commands::stock::negative_stock_items,
            // selling
            commands::sales::checkout,
            commands::sales::list_recent_sales,
            commands::sales::void_sale,
            // hold / resume
            commands::held::hold_sale,
            commands::held::list_held_sales,
            commands::held::delete_held_sale,
            // settings & printing
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::list_printers,
            commands::settings::print_receipt,
            commands::settings::receipt_preview,
            commands::settings::test_print,
            commands::settings::app_version,
            commands::settings::get_theme,
            commands::settings::set_theme,
            commands::settings::get_start_with_windows,
            commands::settings::set_start_with_windows,
            // cloud sync, backups, restore
            commands::sync::sync_status,
            commands::sync::sync_now,
            commands::sync::cloud_sign_in,
            commands::sync::cloud_sign_out,
            commands::sync::set_sync_env,
            commands::sync::list_devices,
            commands::sync::cloud_find_stores,
            commands::sync::cloud_join_store,
            commands::sync::export_backup,
            commands::sync::list_backups,
            commands::sync::restore_backup,
            commands::sync::backup_preview,
            commands::sync::pick_backup_file,
            commands::sync::save_backup_as,
            commands::sync::list_snapshots,
            commands::sync::snapshot_item_changes,
            commands::sync::restore_items_from_snapshot,
            commands::sync::list_refused_changes,
            commands::sync::retry_refused_changes,
        ]))
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    /// The exact words App.tsx waits for (types.ts `StartupState`). If these
    /// drift, the app sits on "Starting…" for ever.
    #[test]
    fn startup_state_answers_in_the_shape_the_screen_reads() {
        let json = |ready, problem: Option<&str>| {
            serde_json::to_value(startup_state_from(ready, problem.map(String::from))).unwrap()
        };
        assert_eq!(json(false, None), serde_json::json!({ "state": "starting" }));
        assert_eq!(json(true, None), serde_json::json!({ "state": "ready" }));
        assert_eq!(
            json(false, Some("No folder.")),
            serde_json::json!({ "state": "failed", "problem": "No folder." })
        );
        // A recorded problem always wins over "ready".
        assert_eq!(
            startup_state_from(true, Some("x".into())),
            StartupState::Failed { problem: "x".into() }
        );
    }
}
