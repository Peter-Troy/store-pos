// The TEST shop's own buttons: "Fill with sample shop" and "Reset test shop".
//
// Both refuse outright unless the app was started in test mode (mode.rs), and
// the reset also checks the file it is about to delete really is inside
// C:\StorePOS-TEST — two separate locks between these buttons and the real
// shop's data.

use rusqlite::Connection;
use serde::Serialize;
use tauri::State;

use super::CmdResult;
use crate::auth::require_admin;
use crate::{db, mode, sample, Db, ReportDb};

#[derive(Serialize)]
pub struct SampleLogin {
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub pin: String,
}

/// The sample staff's sign-in details, for the screen to show in test mode.
/// Only ever answered in test mode: these PINs mean nothing anywhere else.
#[tauri::command]
pub fn sample_logins() -> CmdResult<Vec<SampleLogin>> {
    if !mode::is_test() {
        return Err("Only the test shop has sample sign-ins.".into());
    }
    Ok(sample::SAMPLE_LOGINS
        .iter()
        .map(|(u, d, r, p)| SampleLogin {
            username: u.to_string(),
            display_name: d.to_string(),
            role: r.to_string(),
            pin: p.to_string(),
        })
        .collect())
}

/// Wipe the test shop and start again, empty (`fill = false`) or with the
/// sample shop in it (`fill = true`). The screen reloads itself afterwards.
///
/// Who may: anyone while nobody can sign in yet (the first-run screen), and
/// after that an admin of the test shop — the same rule as restoring a backup.
#[tauri::command]
pub async fn test_shop_reset(
    db: State<'_, Db>,
    reports: State<'_, ReportDb>,
    actor_id: Option<String>,
    fill: bool,
) -> CmdResult<Option<sample::SampleSummary>> {
    if !mode::is_test() {
        return Err("This only works in the test shop. Your real shop was not touched.".into());
    }
    let live = db::db_path();
    if !live.starts_with(mode::root_for(true)) {
        // Cannot happen while the mode is test, and must not be trusted to.
        return Err(format!(
            "Refusing to reset {}: it is not inside the test folder.",
            live.display()
        ));
    }

    // Lock order as everywhere: the till's connection first, then the report one.
    let mut guard = db.0.lock().unwrap_or_else(|p| p.into_inner());
    let anyone_can_log_in: bool = guard
        .query_row(
            "SELECT COUNT(*) FROM users WHERE pin_hash IS NOT NULL AND active = 1",
            [],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .unwrap_or(true);
    if anyone_can_log_in {
        let actor = actor_id
            .as_deref()
            .ok_or("Only an admin can reset the test shop.")?;
        require_admin(&guard, actor)?;
    }
    let mut report_guard = reports.0.lock().unwrap_or_else(|p| p.into_inner());
    *report_guard = None;

    // Close the file by swapping in a throwaway connection, then delete it.
    // Side files first, the database itself LAST: if a removal fails part-way
    // (an antivirus holding a file), the old test shop is still whole, so
    // "nothing was changed" below is true. (Same order as backup::restore.)
    *guard = Connection::open_in_memory().map_err(|e| e.to_string())?;
    let removed = (|| -> std::io::Result<()> {
        for side in ["-wal", "-shm", ""] {
            let p = std::path::PathBuf::from(format!("{}{side}", live.display()));
            if p.exists() {
                std::fs::remove_file(p)?;
            }
        }
        Ok(())
    })();

    // Whatever happened, the till must have a real database again.
    let fresh = db::open_and_migrate().map_err(|e| {
        format!("The test shop could not be reopened ({e}). Close Store POS and open it again.")
    })?;
    *guard = fresh;
    removed
        .map_err(|e| format!("The test shop could not be cleared ({e}). Nothing was changed."))?;

    if !fill {
        return Ok(None);
    }
    let now = chrono::Local::now().naive_local();
    let summary = sample::fill(&guard, now, &crate::auth::hash_pin)?;
    Ok(Some(summary))
}
