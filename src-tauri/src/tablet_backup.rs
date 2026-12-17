// The tablet's backups outside the app's own folder (Step 7, T7-11). Android only.
//
// On Android the app's own folder is wiped by uninstalling the app or by
// "Clear storage", and the backups there go with it. So every backup made on
// the tablet also goes, as a shareable copy WITHOUT the cloud sign-in
// (backup::shareable_copy), into the tablet's shared Documents/StorePOS
// folder (Documents/StorePOS-TEST for the TEST app), where it survives both.
// The Android side of this is the storepos-files plugin (plugins/).
//
// After a reinstall, Android treats those files as another app's: the new
// install cannot list them, so a restore picks one with Android's file picker
// (commands::sync::pick_backup_file). That is expected, not a fault.

use std::fs;
use std::path::Path;

use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_storepos_files::StoreFiles;

/// The newest automatic backups kept in Documents, the same number as on the PC.
const KEEP_IN_DOCUMENTS: u32 = 14;
/// The newest "Save a backup to..." copies kept in Documents (each press adds one).
const KEEP_MANUAL_IN_DOCUMENTS: u32 = 5;

/// Documents/<this> on the tablet. The TEST app keeps its own folder, so a
/// practice backup is never mistaken for the real shop's.
pub fn documents_folder() -> &'static str {
    if crate::mode::is_test() {
        "StorePOS-TEST"
    } else {
        "StorePOS"
    }
}

/// The plugin, once Tauri has set it up.
pub fn files(app: &AppHandle) -> Result<tauri::State<'_, StoreFiles<Wry>>, String> {
    app.try_state::<StoreFiles<Wry>>().ok_or_else(|| {
        "The tablet's file service is not ready yet. Try again in a moment.".to_string()
    })
}

/// A shareable copy of `backup` beside it, named so it never appears in the
/// backup list (that only shows "store-pos-…" files) and is removed afterwards.
pub fn shareable_temp(backup: &Path) -> Result<std::path::PathBuf, String> {
    let name = backup
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("The backup has no file name.")?;
    let tmp = backup.with_file_name(format!("share-tmp-{name}"));
    crate::backup::shareable_copy(backup, &tmp)?;
    Ok(tmp)
}

/// Put a shareable copy of `backup` into Documents/StorePOS under the same file
/// name, then keep only the newest automatic ones there.
pub async fn share_to_documents(app: &AppHandle, backup: &Path) -> Result<(), String> {
    let name = backup
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("The backup has no file name.")?
        .to_string();
    let tmp = shareable_temp(backup)?;
    let files = files(app)?;
    let published = files.publish(&tmp, documents_folder(), &name).await;
    let _ = fs::remove_file(&tmp);
    published?;
    for (prefix, keep) in [
        ("store-pos-auto-", KEEP_IN_DOCUMENTS),
        ("store-pos-manual-", KEEP_MANUAL_IN_DOCUMENTS),
        // The backup made just before each update (T7-14).
        ("store-pos-before-update-", KEEP_MANUAL_IN_DOCUMENTS),
    ] {
        if let Err(e) = files.prune(documents_folder(), prefix, keep).await {
            eprintln!("could not tidy old backups in Documents: {e}");
        }
    }
    Ok(())
}
