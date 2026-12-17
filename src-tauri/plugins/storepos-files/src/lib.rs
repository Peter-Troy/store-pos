//! Store POS on Android: the three things the engine cannot do by itself,
//! because Android only allows them through its own services (Step 7, T7-11).
//!
//! * `publish`  — copy a file into the tablet's shared **Documents/<folder>**,
//!   where it survives uninstalling the app and Android's "Clear storage".
//! * `prune`    — keep only the newest N of this app's files there.
//! * `pick`     — Android's file picker; the chosen file is copied into a
//!   folder of the app's own, and its path is returned.
//! * `save_as`  — Android's "save as" screen (Documents, Downloads, a USB
//!   stick, Google Drive...), then the file is written there.
//! * `install_apk` — hand a downloaded update to Android's "Install update?"
//!   screen (T7-14). This one needs a permission (REQUEST_INSTALL_PACKAGES).
//!
//! None of these needs a storage permission: Android's MediaStore lets an app
//! add files to Documents, and the file picker / "save as" screens give access
//! to just the one file the person chose.
//!
//! Only the engine calls these (from Rust). Nothing is exposed to the screens,
//! so no capability or permission entry is needed for them.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{
    plugin::{Builder, TauriPlugin},
    Manager, Runtime,
};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

/// Reached through `app.state::<StoreFiles<R>>()` once the plugin is set up.
pub struct StoreFiles<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _r: std::marker::PhantomData<fn() -> R>,
}

/// A file the person chose in Android's file picker, already copied into the
/// app's own folder.
#[derive(Debug, Deserialize)]
pub struct PickedFile {
    pub path: PathBuf,
    /// The name shown in the picker, for messages only (never used as a path).
    pub name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickResponse {
    #[serde(default)]
    cancelled: bool,
    path: Option<String>,
    name: Option<String>,
}

/// What happened when an update was handed to Android's installer (T7-14).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallOutcome {
    /// Android's "Install update?" screen is open. Whether the person taps
    /// Install is up to them; if they do, Android closes this app to install.
    #[serde(default)]
    pub started: bool,
    /// They were asked to allow "Install unknown apps" for Store POS and did not.
    #[serde(default)]
    pub not_allowed: bool,
}

#[derive(Serialize)]
struct InstallArgs<'a> {
    path: &'a str,
    /// SHA-256 (hex) of the file as the engine checked it; the Kotlin side
    /// refuses a copy that differs.
    sha256: &'a str,
}

#[derive(Deserialize)]
struct AllowedResponse {
    #[serde(default)]
    allowed: bool,
}

#[derive(Deserialize)]
struct SavedResponse {
    #[serde(default)]
    saved: bool,
}

#[derive(Deserialize)]
struct PrunedResponse {
    #[serde(default)]
    deleted: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublishArgs<'a> {
    path: &'a str,
    folder: &'a str,
    name: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PruneArgs<'a> {
    folder: &'a str,
    prefix: &'a str,
    keep: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickArgs<'a> {
    dest_dir: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SaveAsArgs<'a> {
    path: &'a str,
    name: &'a str,
    /// The file's type as Android names it ("text/csv"), so apps that open
    /// that type are offered it afterwards.
    mime: &'a str,
}

fn path_str(p: &Path) -> Result<&str, String> {
    p.to_str().ok_or_else(|| "The file's location could not be read.".to_string())
}

impl<R: Runtime> StoreFiles<R> {
    /// Copy `src` into Documents/`folder`/`name` on the tablet.
    pub async fn publish(&self, src: &Path, folder: &str, name: &str) -> Result<(), String> {
        let args = PublishArgs { path: path_str(src)?, folder, name };
        self.run::<serde_json::Value>("publish", args).await.map(|_| ())
    }

    /// Delete this app's oldest files in Documents/`folder` whose names start
    /// with `prefix`, keeping the newest `keep`. Returns how many went.
    pub async fn prune(&self, folder: &str, prefix: &str, keep: u32) -> Result<u32, String> {
        let r: PrunedResponse = self.run("prune", PruneArgs { folder, prefix, keep }).await?;
        Ok(r.deleted)
    }

    /// Android's file picker. `None` when the person backs out.
    pub async fn pick(&self, dest_dir: &Path) -> Result<Option<PickedFile>, String> {
        let r: PickResponse = self.run("pick", PickArgs { dest_dir: path_str(dest_dir)? }).await?;
        if r.cancelled {
            return Ok(None);
        }
        match r.path {
            Some(p) => Ok(Some(PickedFile { path: PathBuf::from(p), name: r.name.unwrap_or_default() })),
            None => Err("The chosen file could not be read.".into()),
        }
    }

    /// Android's "save as" screen, for a backup. `false` when the person backs out.
    pub async fn save_as(&self, src: &Path, suggested_name: &str) -> Result<bool, String> {
        self.save_as_typed(src, suggested_name, "application/octet-stream").await
    }

    /// Android's "save as" screen for a file of type `mime` (T7-12: "text/csv").
    pub async fn save_as_typed(&self, src: &Path, suggested_name: &str, mime: &str) -> Result<bool, String> {
        let args = SaveAsArgs { path: path_str(src)?, name: suggested_name, mime };
        let r: SavedResponse = self.run("saveAs", args).await?;
        Ok(r.saved)
    }

    /// Before downloading an update: may Store POS install it? Opens Android's
    /// "Allow from this source" switch the first time, and says if it was turned on.
    pub async fn prepare_install(&self) -> Result<bool, String> {
        let r: AllowedResponse = self.run("prepareInstall", serde_json::json!({})).await?;
        Ok(r.allowed)
    }

    /// Delete copies handed to Android's installer earlier.
    pub async fn clear_update_cache(&self) -> Result<(), String> {
        self.run::<serde_json::Value>("clearUpdateCache", serde_json::json!({})).await.map(|_| ())
    }

    /// Hand a downloaded, already-checked update to Android's installer (T7-14).
    /// `sha256` is the hex SHA-256 of the bytes the engine checked.
    pub async fn install_apk(&self, apk: &Path, sha256: &str) -> Result<InstallOutcome, String> {
        self.run("installApk", InstallArgs { path: path_str(apk)?, sha256 }).await
    }

    #[cfg(target_os = "android")]
    async fn run<T: serde::de::DeserializeOwned>(&self, cmd: &str, args: impl Serialize) -> Result<T, String> {
        self.handle.run_mobile_plugin_async(cmd, args).await.map_err(|e| e.to_string())
    }

    #[cfg(not(target_os = "android"))]
    async fn run<T: serde::de::DeserializeOwned>(&self, _cmd: &str, _args: impl Serialize) -> Result<T, String> {
        Err("This is only available on the Android tablet.".into())
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("storepos-files")
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let files = StoreFiles { handle: _api.register_android_plugin("com.storepos.files", "FilesPlugin")? };
            #[cfg(not(target_os = "android"))]
            let files = StoreFiles::<R> { _r: std::marker::PhantomData };
            app.manage(files);
            Ok(())
        })
        .build()
}
