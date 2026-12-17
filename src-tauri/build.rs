// Runs before the engine is compiled.
//
// Besides Tauri's own build step, it builds the cloud addresses and publishable
// keys into the app, so a freshly installed PC can sync without anyone copying
// a settings file onto it.
//
// Where they come from: the file named by the STOREPOS_CLOUD_CONFIG environment
// variable, or C:\StorePOS\supabase-config.json. That file stays OUTSIDE the
// project folder, so the keys never sit in the source code.
//
// Only the publishable ("anon") keys are taken. They are designed to ship inside
// apps: on their own they can read and write nothing, because the cloud's
// row-level security lets only signed-in store accounts in. Anything else in the
// file is ignored, and a secret ("service_role") key stops the build.

use std::path::PathBuf;

fn main() {
    embed_cloud_config();
    tauri_build::build()
}

fn embed_cloud_config() {
    let path = std::env::var("STOREPOS_CLOUD_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\StorePOS\supabase-config.json"));
    println!("cargo:rerun-if-env-changed=STOREPOS_CLOUD_CONFIG");
    println!("cargo:rerun-if-changed={}", path.display());

    let Ok(text) = std::fs::read_to_string(&path) else {
        println!(
            "cargo:warning=No cloud settings at {} - this build can only sync if that file exists on the PC.",
            path.display()
        );
        return;
    };
    let full: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{} is not valid JSON: {e}", path.display()));

    let mut embedded = serde_json::Map::new();
    for env in ["live", "test"] {
        let Some(section) = full.get(env) else {
            continue;
        };
        let url = section
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let key = section
            .get("anon_key")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        // A secret key must never be built into an app that ships to every PC.
        if key.starts_with("sb_secret_") || key.contains("service_role") || is_service_role_jwt(key)
        {
            panic!(
                "The \"{env}\" key in {} is a SECRET key. Only the publishable key may be used.",
                path.display()
            );
        }
        if !url.is_empty() && !key.is_empty() {
            embedded.insert(
                env.into(),
                serde_json::json!({ "url": url, "anon_key": key }),
            );
        }
    }
    let json = serde_json::Value::Object(embedded).to_string();
    println!("cargo:rustc-env=STOREPOS_EMBEDDED_CLOUD_CONFIG={json}");
}

/// Old-style Supabase keys are JWTs whose middle part names the role.
fn is_service_role_jwt(key: &str) -> bool {
    let Some(payload) = key.split('.').nth(1) else {
        return false;
    };
    // Base64url decode without extra dependencies; good enough to spot the word.
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bits: u32 = 0;
    let mut n = 0;
    let mut out = Vec::new();
    for c in payload.bytes() {
        let Some(v) = table.iter().position(|&t| t == c) else {
            continue;
        };
        bits = (bits << 6) | v as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    String::from_utf8_lossy(&out).contains("service_role")
}
