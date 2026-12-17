// The Android code in ./android is copied into the app's Android project by
// Tauri's build (see `links` in Cargo.toml). No commands are exposed to the
// screens: only the engine (store_pos_lib) calls this plugin, from Rust.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).android_path("android").build();
}
