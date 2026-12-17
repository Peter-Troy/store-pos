// Cloud sync with Supabase.
//
// The PC always writes to its own database first; selling never waits on the
// internet. This module then:
//   * PUSHES: every write command puts the changed row's id in the `outbox`.
//     The engine uploads queued rows and clears them once the cloud confirms.
//     Uploads are keyed by UUID, so a retry can never create a duplicate.
//   * PULLS: the cloud stamps every row with `server_seq`, a counter it
//     assigns itself. Each PC remembers the highest number it has seen per
//     table and asks only for newer rows. PC clocks are never used to order
//     changes.
//
// Rules applied when a row arrives from the cloud:
//   * A row this PC changed but has not uploaded yet is left alone; ours goes
//     up next and the cloud keeps whichever is newer.
//   * Items and staff accounts only take the cloud copy if its version is at
//     least as new as ours.
//   * Events (stock movements, sale lines, the activity log) are only ever
//     added, never overwritten.
//   * This PC's own device row is never overwritten. Only its receipt counter
//     can move up, so receipt numbers never repeat.

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;

/// The running app, so a sync round can tell the screens that other PCs'
/// changes have arrived. Set once at start (lib.rs); None in tests.
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

pub fn set_app_handle(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

/// Event name the screens listen for. The cashier screen reloads its item
/// tiles and re-prices the cart on it, so a price changed on another PC is
/// what the cashier sees (Step 6 finding: the screen showed the old price
/// and worked out change from it, while the sale was charged the new one).
pub const DATA_CHANGED_EVENT: &str = "data-changed";
use std::time::{Duration, Instant};

use crate::util::now_utc;
use crate::Db;

/// Synced tables, parents before children, so a sale never arrives before the
/// cashier and items it points at.
pub const TABLES: [&str; 10] = [
    "stores",
    "devices",
    "users",
    "items",
    "item_images",
    "sales",
    "sale_lines",
    "stock_movements",
    "audit_log",
    "device_sessions",
];

fn is_append_only(table: &str) -> bool {
    matches!(table, "sale_lines" | "stock_movements" | "audit_log")
}

fn is_versioned(table: &str) -> bool {
    matches!(table, "items" | "users" | "item_images")
}

/// Rows per upload request. Pictures are about 20 KB each, so they travel in
/// small groups; everything else is tiny and goes 200 at a time.
fn push_batch(table: &str) -> usize {
    if table == "item_images" {
        10
    } else {
        PUSH_BATCH
    }
}

/// Rows per download request, for the same reason.
fn page_size(table: &str) -> usize {
    if table == "item_images" {
        25
    } else {
        PAGE
    }
}

fn table_rank(table: &str) -> usize {
    TABLES
        .iter()
        .position(|t| *t == table)
        .unwrap_or(usize::MAX)
}

/// The optional cloud settings file that overrides the built-in addresses.
/// Windows: C:\StorePOS\supabase-config.json, as always (also in test mode,
/// where the cloud is locked anyway). Android (Step 7): the same file name in
/// the real shop's folder inside the app's own folder.
pub fn config_path() -> std::path::PathBuf {
    #[cfg(target_os = "android")]
    {
        crate::mode::root_for(false).join("supabase-config.json")
    }
    #[cfg(not(target_os = "android"))]
    {
        std::path::PathBuf::from(r"C:\StorePOS\supabase-config.json")
    }
}
/// Re-ask for a few rows below our bookmark when pulling, in case two uploads
/// finished in a different order than they were numbered. Harmless repeats.
const PULL_OVERLAP: i64 = 25;
const PAGE: usize = 1000;
const PUSH_BATCH: usize = 200;
/// How often this PC tells the cloud it is alive, for the admin's PC list.
const HEARTBEAT: Duration = Duration::from_secs(10 * 60);

// ---- Queueing (called by every write command) ------------------------------

/// Note that a row changed and must be uploaded. Runs inside the caller's
/// transaction, so the change and its queue entry are saved together or not
/// at all. That is how "never lose a transaction" holds even through a power cut.
pub fn enqueue(conn: &Connection, table: &str, id: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO outbox (table_name, record_id, queued_at_utc) VALUES (?1, ?2, ?3)
         ON CONFLICT(table_name, record_id) DO UPDATE
           SET gen = gen + 1, attempts = 0, last_error = NULL, queued_at_utc = excluded.queued_at_utc",
        params![table, id, now_utc()],
    )
    .map_err(|e| format!("Could not queue the change for cloud sync: {e}"))?;
    Ok(())
}

// ---- Refused changes: wait longer between tries (QA finding F-013) ----------
//
// When the cloud says "no" to a row (it breaks a rule there, such as two sales
// sharing one receipt number), asking again 5 seconds later gets the same no.
// So a refused row waits longer before each new try: 1, 5, 15 minutes, then
// once an hour for ever. It is NEVER given up on and NEVER deleted: the brief
// says a transaction must never be lost. New and edited rows (attempts = 0)
// never wait, so a stuck row can never hold up a new sale.
//
// After NEEDS_ATTENTION_AFTER refusals the row stops counting as "waiting" and
// is shown to an admin as "needs attention" instead, with the reason. A short
// cloud hiccup costs one refusal and clears itself within a minute or two, so
// it never raises that alarm.

/// Refusals before a change is shown as "needs attention".
pub const NEEDS_ATTENTION_AFTER: i64 = 3;

/// Minutes to wait after the Nth refusal before trying again.
const RETRY_WAIT_MINUTES: [i64; 4] = [1, 5, 15, 60];

/// Timestamps are fixed-width "YYYY-MM-DDTHH:MM:SSZ" (see util::now_utc), so
/// they compare correctly as plain text.
fn utc_text(t: chrono::DateTime<chrono::Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// The SQL that picks rows due to be sent now, with its five values.
///
/// The last clause catches a PC whose clock was moved BACK after a refusal:
/// its "last tried" then sits in the future, and without this the row would
/// wait until the clock caught up, possibly days.
///
/// Only tables this version syncs count. A row for a table it does not know
/// (queued by a newer version before a downgrade) is never sent, so counting
/// it as due would restart a round every 5 seconds for ever.
fn due_filter(now: chrono::DateTime<chrono::Utc>) -> (String, [String; 5]) {
    let ago = |m: i64| utc_text(now - chrono::Duration::minutes(m));
    // TABLES is a fixed list of plain names in this file, never user input.
    let known = TABLES
        .iter()
        .map(|t| format!("'{t}'"))
        .collect::<Vec<_>>()
        .join(",");
    (
        format!(
            "(table_name IN ({known}) AND
             (attempts = 0 OR last_tried_at_utc IS NULL
              OR (attempts = 1 AND last_tried_at_utc <= ?1)
              OR (attempts = 2 AND last_tried_at_utc <= ?2)
              OR (attempts = 3 AND last_tried_at_utc <= ?3)
              OR (attempts >= 4 AND last_tried_at_utc <= ?4)
              OR last_tried_at_utc > ?5))"
        ),
        [
            ago(RETRY_WAIT_MINUTES[0]),
            ago(RETRY_WAIT_MINUTES[1]),
            ago(RETRY_WAIT_MINUTES[2]),
            ago(RETRY_WAIT_MINUTES[3]),
            utc_text(now),
        ],
    )
}

/// "Waiting": changes not yet uploaded that are not stuck. This is the number
/// in the status bar, and it returns to 0 once everything sendable has gone,
/// even if some refused rows remain (those are counted separately).
pub fn count_pending(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM outbox WHERE attempts < ?1",
        params![NEEDS_ATTENTION_AFTER],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// Changes the cloud has refused NEEDS_ATTENTION_AFTER times or more.
pub fn count_needs_attention(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM outbox WHERE attempts >= ?1",
        params![NEEDS_ATTENTION_AFTER],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// Rows that should be sent on the next round, ignoring the "Sync now" override.
/// The background loop only starts a quick round when this is above 0, which
/// is what stops a refused row from causing a round every 5 seconds.
pub fn count_due(conn: &Connection, now: chrono::DateTime<chrono::Utc>) -> i64 {
    let (filter, args) = due_filter(now);
    conn.query_row(
        &format!("SELECT COUNT(*) FROM outbox WHERE {filter}"),
        rusqlite::params_from_iter(args.iter()),
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// The rows to upload this round, fresh ones first. With `force` (someone
/// pressed "Sync now") refused rows are tried too, however recently.
///
/// Choosing in SQL, not after loading, matters: the load is capped at 5000, and
/// a pile of old refused rows must never fill that cap and crowd out new sales.
fn load_due(
    conn: &Connection,
    force: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> rusqlite::Result<Vec<Pending>> {
    let (filter, args) = due_filter(now);
    let sql = format!(
        "SELECT seq, gen, table_name, record_id FROM outbox
         WHERE ?6 = 1 OR {filter}
         ORDER BY attempts > 0, seq
         LIMIT 5000"
    );
    let mut values: Vec<SqlValue> = args.into_iter().map(SqlValue::Text).collect();
    values.push(SqlValue::Integer(force as i64));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values.iter()), |r| {
            Ok(Pending {
                seq: r.get(0)?,
                gen: r.get(1)?,
                table: r.get(2)?,
                id: r.get(3)?,
            })
        })?
        .filter_map(Result::ok)
        .filter(|p| TABLES.contains(&p.table.as_str()))
        .collect();
    Ok(rows)
}

/// Record one refusal. Only touches the entry if the row has not changed since
/// it was read: an edit made meanwhile re-queued it as fresh (attempts = 0),
/// and that fresh change deserves an immediate try, not a wait.
fn mark_refused(
    conn: &Connection,
    seq: i64,
    gen: i64,
    msg: &str,
    now: chrono::DateTime<chrono::Utc>,
) {
    let _ = conn.execute(
        "UPDATE outbox SET attempts = attempts + 1, last_tried_at_utc = ?1, last_error = ?2
         WHERE seq = ?3 AND gen = ?4",
        params![utc_text(now), msg, seq, gen],
    );
}

/// Make refused rows due again at once ("Try again now" on the admin list).
/// Their refusal count is kept, so they stay on the list until one succeeds.
/// Empty `seqs` means every refused row. Returns how many were marked.
pub fn mark_for_retry(conn: &Connection, seqs: &[i64]) -> rusqlite::Result<usize> {
    if seqs.is_empty() {
        return conn.execute(
            "UPDATE outbox SET last_tried_at_utc = NULL WHERE attempts > 0",
            [],
        );
    }
    let mut n = 0;
    for seq in seqs {
        n += conn.execute(
            "UPDATE outbox SET last_tried_at_utc = NULL WHERE seq = ?1 AND attempts > 0",
            params![seq],
        )?;
    }
    Ok(n)
}

// ---- Small settings helpers -------------------------------------------------

pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM app_settings WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn delete_setting(conn: &Connection, key: &str) {
    let _ = conn.execute("DELETE FROM app_settings WHERE key = ?1", params![key]);
}

pub fn current_env(conn: &Connection) -> String {
    // The test shop never syncs, whatever its settings say, and nor does the
    // real shop while it is running on a test shop's data (see mode.rs).
    if crate::mode::cloud_block_reason().is_some() {
        return "off".into();
    }
    get_setting(conn, "sync_env").unwrap_or_else(|| "off".into())
}

pub fn interval_minutes(conn: &Connection) -> u64 {
    get_setting(conn, "sync_interval_minutes")
        .and_then(|v| v.parse().ok())
        .filter(|m| (1..=5).contains(m))
        .unwrap_or(2)
}

pub fn this_device_id(conn: &Connection) -> String {
    get_setting(conn, "this_device_id").unwrap_or_default()
}

// ---- Which Supabase project -------------------------------------------------

#[derive(Deserialize, Clone)]
pub struct EnvConfig {
    pub url: String,
    pub anon_key: String,
}

#[derive(Deserialize)]
struct ConfigFile {
    live: Option<EnvConfig>,
    test: Option<EnvConfig>,
}

/// Cloud addresses and publishable keys built into the app (see build.rs).
/// None when the build machine had no settings file.
const EMBEDDED_CONFIG: Option<&str> = option_env!("STOREPOS_EMBEDDED_CLOUD_CONFIG");

/// The project address and publishable key for "test" or "live".
///
/// A file at C:\StorePOS\supabase-config.json wins when present, so a PC can be
/// pointed somewhere else for testing. Otherwise the addresses built into the
/// app are used, which is what an installed PC normally relies on.
pub fn env_config(env: &str) -> Result<EnvConfig, String> {
    // Every cloud request needs this address first, so refusing here is the
    // one lock that covers sync, sign-in, joining a store, snapshots, all of it.
    if let Some(reason) = crate::mode::cloud_block_reason() {
        return Err(reason.into());
    }
    let path = config_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => EMBEDDED_CONFIG.map(str::to_string).ok_or_else(|| {
            format!(
                "This copy of the app has no cloud settings built in, and {} is missing.",
                path.display()
            )
        })?,
    };
    let file: ConfigFile = serde_json::from_str(&text).map_err(|_| {
        format!(
            "The cloud settings file ({}) is not readable.",
            path.display()
        )
    })?;
    let cfg = match env {
        "live" => file.live,
        "test" => file.test,
        _ => None,
    }
    .ok_or_else(|| format!("The cloud settings file has no \"{env}\" section."))?;

    // Accept the address with or without a trailing "/rest/v1/".
    let url = cfg
        .url
        .trim()
        .trim_end_matches('/')
        .trim_end_matches("/rest/v1")
        .to_string();
    if url.is_empty() || cfg.anon_key.trim().is_empty() {
        return Err(format!("The \"{env}\" cloud address or key is empty."));
    }
    Ok(EnvConfig {
        url,
        anon_key: cfg.anon_key.trim().to_string(),
    })
}

// ---- Shared state shown in the status bar ------------------------------------

#[derive(Default)]
pub struct SyncState {
    /// None = not tried yet (or sync is off / not signed in).
    pub online: Option<bool>,
    pub last_error: Option<String>,
    running: bool,
    /// (env, access token, expires at). Kept in memory only.
    token: Option<(String, String, Instant)>,
    /// Goes up every time the sign-in is forgotten (sign-out, project switch,
    /// new store, restore). A reply from the cloud that was asked for before
    /// the number changed is thrown away instead of saved, so a slow reply can
    /// never bring back a sign-in that was just removed.
    sign_in_generation: u64,
    last_heartbeat: Option<Instant>,
    /// The last round met a cloud-side failure (busy, 5xx). Quick rounds pause
    /// until a full round succeeds, so an outage is retried every 1 to 5
    /// minutes (the Settings interval), not every 5 seconds.
    cloud_busy: bool,
}

pub struct SyncShared(pub Mutex<SyncState>);

impl SyncShared {
    pub fn new() -> Self {
        SyncShared(Mutex::new(SyncState::default()))
    }

    /// Drop the in-memory cloud pass, and make any sign-in or refresh reply
    /// still on its way be thrown away when it arrives.
    pub fn forget_token(&self) {
        let mut s = self.0.lock().unwrap();
        s.token = None;
        s.sign_in_generation = s.sign_in_generation.wrapping_add(1);
    }

    fn generation(&self) -> u64 {
        self.0.lock().unwrap().sign_in_generation
    }
}

// ---- Errors ------------------------------------------------------------------

pub enum SyncErr {
    Offline,
    NotSignedIn,
    /// The cloud itself is struggling (HTTP 5xx, 429 too many requests, 408
    /// timeout). Not the row's fault, so it is NOT counted as a refusal: the
    /// round just stops and every row keeps its place (F-013 review).
    Busy(String),
    Other(String),
}

impl SyncErr {
    pub fn message(&self) -> String {
        match self {
            SyncErr::Offline => {
                "No internet connection. Sales are saved on this PC and will upload automatically.".into()
            }
            SyncErr::NotSignedIn => {
                "This PC is not signed in to the cloud. An admin can sign in under Settings → Cloud sync.".into()
            }
            SyncErr::Busy(m) | SyncErr::Other(m) => m.clone(),
        }
    }
}

fn net_err(e: reqwest::Error) -> SyncErr {
    if e.is_connect() || e.is_timeout() || e.is_request() {
        SyncErr::Offline
    } else {
        // The raw error can hold the cloud's web address and library jargon:
        // keep it in the log, show a plain sentence (it now reaches the tablet
        // screen, T7-06).
        eprintln!("cloud request failed: {e}");
        SyncErr::Other("The cloud did not answer properly just now. Nothing is lost: changes stay on this device and upload on the next try.".into())
    }
}

/// Turn a cloud error response into one plain sentence.
async fn http_err(resp: reqwest::Response) -> SyncErr {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    http_err_from(status, &body)
}

fn http_err_from(status: reqwest::StatusCode, body: &str) -> SyncErr {
    if status.as_u16() == 401 {
        return SyncErr::NotSignedIn;
    }
    if status.is_server_error() || matches!(status.as_u16(), 408 | 429) {
        return SyncErr::Busy(format!(
            "The cloud is busy or having a problem (HTTP {}). Nothing is lost: changes stay on this PC and upload once it recovers.",
            status.as_u16()
        ));
    }
    // The app knows a table the cloud does not have yet: its setup file needs
    // running again. Say so plainly rather than quoting a database error.
    if body.contains("PGRST205") {
        return SyncErr::Other(
            "The cloud is missing a table this version of Store POS uses. Run supabase/schema.sql again in the Supabase SQL Editor."
                .into(),
        );
    }
    // Two different sales carry one receipt number. The cloud keeps both PCs'
    // sales, but refuses the clashing one, so say what caused it and what to do.
    if body.contains("sales_receipt_number_unique") {
        let which = clashing_receipt_number(body)
            .map(|n| format!(" numbered {n}"))
            .unwrap_or_default();
        return SyncErr::Other(format!(
            "The cloud already has a different sale{which}, so this one could not be uploaded. The sale is safe on this PC. Two PCs are giving out the same receipt numbers: either both were given the same receipt prefix, or one PC's backup was restored onto the other. Give one of them a different receipt prefix in Settings so new sales stop clashing, then ask for help with the sales already refused."
        ));
    }
    // A number outside the safe limits (finding F7-15): the cloud's range
    // checks (supabase/schema.sql, constraints named "<table>_<column>_range")
    // refuse it. 23514 is Postgres' "check constraint failed" code. Only the
    // error's own code and message are read: its "details" echo the refused
    // row, so a name or GCash reference could otherwise match by chance.
    let parsed = serde_json::from_str::<Value>(body).ok();
    let field = |k: &str| {
        parsed
            .as_ref()
            .and_then(|v| v.get(k))
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    if field("code") == "23514" && field("message").contains("_range\"") {
        // The rule's name, for whoever helps: the text between the last quotes.
        let rule = field("message").rsplit('"').nth(1).unwrap_or_default();
        // An edit counter out of range is not something anyone can fix by hand.
        if rule.ends_with("_version_range") {
            return SyncErr::Other(format!(
                "The cloud refused a change with an impossible edit number. The change is safe on this PC. Ask for help. (Rule: {rule})"
            ));
        }
        return SyncErr::Other(format!(
            "The cloud refused a number outside the safe limits (for example a price over ₱1,000,000, more than 9,999 of one item, or amounts that do not add up). The change is safe on this PC. If it is an item, fix the number in Inventory, then press Try again. If it is a sale or a stock change, keep it and ask for help: those are never edited. (Rule: {rule})"
        ));
    }
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("message")
                .or_else(|| v.get("msg"))
                .or_else(|| v.get("error_description"))
                .and_then(|m| m.as_str().map(str::to_string))
        })
        .unwrap_or_else(|| body.chars().take(200).collect());
    SyncErr::Other(format!(
        "The cloud refused a change (HTTP {}): {detail}",
        status.as_u16()
    ))
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        .build()
        .expect("HTTP client must build")
}

// ---- Signing this PC in to the cloud ----------------------------------------

#[derive(Deserialize)]
struct TokenResp {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

async fn token_request(
    http: &reqwest::Client,
    cfg: &EnvConfig,
    grant: &str,
    body: Value,
) -> Result<TokenResp, SyncErr> {
    let resp = http
        .post(format!("{}/auth/v1/token?grant_type={grant}", cfg.url))
        .header("apikey", &cfg.anon_key)
        .json(&body)
        .send()
        .await
        .map_err(net_err)?;
    if resp.status().is_success() {
        return resp
            .json::<TokenResp>()
            .await
            .map_err(|_| SyncErr::Other("The cloud sent an unexpected sign-in reply.".into()));
    }
    // 400 here means a wrong email/password, or a sign-in that was revoked.
    if resp.status().as_u16() == 400 {
        return Err(if grant == "password" {
            SyncErr::Other("The cloud email or password is wrong.".into())
        } else {
            SyncErr::NotSignedIn
        });
    }
    Err(http_err(resp).await)
}

/// Save a sign-in, but only if nothing forgot the sign-in since `generation`
/// was read (see `sign_in_generation`). Both locks are held for the check and
/// the save, database first (the order used everywhere), so a sign-out, setup
/// or restore cannot slip in between. `check` runs on the database under the
/// same locks, for a condition the save depends on. False = thrown away.
fn save_tokens_if_current(
    db: &Db,
    shared: &SyncShared,
    env: &str,
    t: &TokenResp,
    generation: u64,
    email: Option<&str>,
    check: impl FnOnce(&Connection) -> Result<(), String>,
) -> Result<bool, String> {
    let conn = db.0.lock().unwrap();
    let mut s = shared.0.lock().unwrap();
    if s.sign_in_generation != generation {
        return Ok(false);
    }
    check(&conn)?;
    set_setting(&conn, &format!("cloud_refresh_{env}"), &t.refresh_token)
        .map_err(|e| format!("Could not save the cloud sign-in: {e}"))?;
    if let Some(email) = email {
        set_setting(&conn, &format!("cloud_email_{env}"), email)
            .map_err(|e| format!("Could not save the cloud sign-in: {e}"))?;
        // A brand-new sign-in: a refresh of the OLD one still on its way must
        // neither overwrite it nor, if it fails, delete it.
        s.sign_in_generation = s.sign_in_generation.wrapping_add(1);
    }
    let expires = Instant::now() + Duration::from_secs(t.expires_in.saturating_sub(60));
    s.token = Some((env.to_string(), t.access_token.clone(), expires));
    Ok(true)
}

/// A sign-in the cloud has accepted but that is NOT saved on this device yet.
/// The caller checks the account first (which store it holds, linking it) with
/// `cloud()`, and only then calls `save`. Until then the background sync cannot
/// use it, and if a check fails nothing needs undoing: dropping it is enough.
pub struct PendingSignIn {
    env: String,
    email: String,
    tokens: TokenResp,
    generation: u64,
}

/// Ask the cloud to sign in with an account the owner created in the Supabase
/// dashboard. Nothing is saved yet (see PendingSignIn). Only a long-lived
/// refresh token is ever kept, never the password.
pub async fn start_sign_in(
    shared: &SyncShared,
    env: &str,
    email: &str,
    password: &str,
) -> Result<PendingSignIn, String> {
    let cfg = env_config(env)?;
    let generation = shared.generation();
    let tokens = token_request(
        &http_client(),
        &cfg,
        "password",
        json!({ "email": email.trim(), "password": password }),
    )
    .await
    .map_err(|e| e.message())?;
    Ok(PendingSignIn {
        env: env.to_string(),
        email: email.trim().to_string(),
        tokens,
        generation,
    })
}

impl PendingSignIn {
    /// A connection using this sign-in, for the checks before it is saved.
    pub fn cloud(&self) -> Result<Cloud, String> {
        Ok(Cloud {
            cfg: env_config(&self.env)?,
            http: http_client(),
            token: self.tokens.access_token.clone(),
        })
    }

    /// Save it on this device. Refused if the sign-in was forgotten while the
    /// cloud was answering (someone signed out, switched project, set up a new
    /// store or restored a backup), or if `check` fails.
    pub fn save(
        self,
        db: &Db,
        shared: &SyncShared,
        check: impl FnOnce(&Connection) -> Result<(), String>,
    ) -> Result<(), String> {
        let saved = save_tokens_if_current(
            db,
            shared,
            &self.env,
            &self.tokens,
            self.generation,
            Some(&self.email),
            check,
        )?;
        if saved {
            Ok(())
        } else {
            Err("The cloud sign-in was not saved, because this device's setup or cloud settings changed while it was signing in. Please try again.".into())
        }
    }
}

pub fn sign_out(db: &Db, shared: &SyncShared, env: &str) {
    let conn = db.0.lock().unwrap();
    delete_setting(&conn, &format!("cloud_refresh_{env}"));
    delete_setting(&conn, &format!("cloud_email_{env}"));
    shared.forget_token();
}

/// A valid access token, refreshing it with the stored refresh token if needed.
async fn access_token(
    db: &Db,
    shared: &SyncShared,
    env: &str,
    cfg: &EnvConfig,
    http: &reqwest::Client,
) -> Result<String, SyncErr> {
    let generation = {
        let s = shared.0.lock().unwrap();
        if let Some((e, tok, exp)) = &s.token {
            if e == env && Instant::now() < *exp {
                return Ok(tok.clone());
            }
        }
        s.sign_in_generation
    };
    let refresh = {
        let conn = db.0.lock().unwrap();
        get_setting(&conn, &format!("cloud_refresh_{env}"))
    }
    .ok_or(SyncErr::NotSignedIn)?;

    match token_request(
        http,
        cfg,
        "refresh_token",
        json!({ "refresh_token": refresh }),
    )
    .await
    {
        Ok(t) => {
            // Refreshing replaces the saved refresh token too. If the sign-in
            // was forgotten meanwhile, saving it would bring it back.
            if save_tokens_if_current(db, shared, env, &t, generation, None, |_| Ok(()))
                .map_err(SyncErr::Other)?
            {
                Ok(t.access_token)
            } else {
                Err(SyncErr::Other(
                    "The cloud sign-in changed just now. The next try uses the current one.".into(),
                ))
            }
        }
        Err(SyncErr::NotSignedIn) => {
            // The sign-in was revoked or expired for good; ask an admin to sign
            // in again. Unless it changed meanwhile: then the saved one is a
            // newer sign-in and must stay.
            // Also only if the saved key is still the one this call used: two
            // refreshes can overlap, and the cloud then refuses the second
            // with the old key, after the first already saved the new one.
            let conn = db.0.lock().unwrap();
            let key = format!("cloud_refresh_{env}");
            if shared.generation() == generation
                && get_setting(&conn, &key).as_deref() == Some(refresh.as_str())
            {
                delete_setting(&conn, &key);
            }
            Err(SyncErr::NotSignedIn)
        }
        Err(e) => Err(e),
    }
}

/// A signed-in connection to one Supabase project.
pub struct Cloud {
    cfg: EnvConfig,
    http: reqwest::Client,
    token: String,
}

impl Cloud {
    pub async fn connect(db: &Db, shared: &SyncShared, env: &str) -> Result<Cloud, SyncErr> {
        let cfg = env_config(env).map_err(SyncErr::Other)?;
        let http = http_client();
        let token = access_token(db, shared, env, &cfg, &http).await?;
        Ok(Cloud { cfg, http, token })
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .get(format!("{}/rest/v1/{path}", self.cfg.url))
            .header("apikey", &self.cfg.anon_key)
            .bearer_auth(&self.token)
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}/rest/v1/{path}", self.cfg.url))
            .header("apikey", &self.cfg.anon_key)
            .bearer_auth(&self.token)
    }

    /// Call one of the database functions defined in supabase/schema.sql.
    pub async fn rpc<T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
        args: Value,
    ) -> Result<T, SyncErr> {
        let resp = self
            .post(&format!("rpc/{name}"))
            .json(&args)
            .send()
            .await
            .map_err(net_err)?;
        if !resp.status().is_success() {
            return Err(http_err(resp).await);
        }
        let text = resp.text().await.map_err(net_err)?;
        // Functions returning nothing reply with an empty body.
        serde_json::from_str(if text.trim().is_empty() {
            "null"
        } else {
            &text
        })
        .map_err(|_| SyncErr::Other(format!("Unexpected reply from cloud function {name}.")))
    }

    pub async fn select(&self, query: &str) -> Result<Vec<Map<String, Value>>, SyncErr> {
        let resp = self.get(query).send().await.map_err(net_err)?;
        if !resp.status().is_success() {
            return Err(http_err(resp).await);
        }
        resp.json()
            .await
            .map_err(|_| SyncErr::Other("The cloud sent rows this PC could not read.".into()))
    }
}

// ---- Row <-> JSON ------------------------------------------------------------

fn to_json(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::from(i),
        ValueRef::Real(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(_) => Value::Null,
    }
}

fn to_sql(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(*b as i64),
        Value::Number(n) => n
            .as_i64()
            .map(SqlValue::Integer)
            .or_else(|| n.as_f64().map(SqlValue::Real))
            .unwrap_or(SqlValue::Null),
        Value::String(s) => SqlValue::Text(s.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

/// One local row as a JSON object. `table` always comes from TABLES.
fn read_row(
    conn: &Connection,
    table: &str,
    id: &str,
) -> rusqlite::Result<Option<Map<String, Value>>> {
    let mut stmt = conn.prepare(&format!("SELECT * FROM {table} WHERE id = ?1"))?;
    let names: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
    stmt.query_row([id], |r| {
        let mut m = Map::new();
        for (i, n) in names.iter().enumerate() {
            m.insert(n.clone(), to_json(r.get_ref(i)?));
        }
        Ok(m)
    })
    .optional()
}

fn local_columns(conn: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(cols)
}

/// Copy one cloud row into the local database, following the rules at the
/// top of this file. Only columns this PC knows about are used, so a PC on an
/// older app version still syncs with newer ones.
fn apply_row(
    conn: &Connection,
    table: &str,
    row: &Map<String, Value>,
    cols: &[String],
    this_device: &str,
) -> rusqlite::Result<()> {
    let Some(id) = row.get("id").and_then(|v| v.as_str()) else {
        return Ok(());
    };

    let pending: bool = conn
        .prepare_cached("SELECT 1 FROM outbox WHERE table_name = ?1 AND record_id = ?2")?
        .exists(params![table, id])?;
    if pending {
        return Ok(());
    }

    if table == "devices" && id == this_device {
        if let Some(seq) = row.get("next_receipt_seq").and_then(|v| v.as_i64()) {
            conn.execute(
                "UPDATE devices SET next_receipt_seq = MAX(next_receipt_seq, ?1) WHERE id = ?2",
                params![seq, id],
            )?;
        }
        return Ok(());
    }

    let keys: Vec<&String> = cols
        .iter()
        .filter(|c| row.contains_key(c.as_str()))
        .collect();
    let col_list = keys
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let marks = (1..=keys.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let values: Vec<SqlValue> = keys.iter().map(|c| to_sql(&row[c.as_str()])).collect();

    let sql = if is_append_only(table) {
        format!("INSERT OR IGNORE INTO {table} ({col_list}) VALUES ({marks})")
    } else {
        let sets = keys
            .iter()
            .filter(|c| c.as_str() != "id")
            .map(|c| format!("\"{c}\" = excluded.\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let guard = if is_versioned(table) {
            format!(" WHERE excluded.version >= {table}.version")
        } else {
            String::new()
        };
        // ON CONFLICT DO UPDATE, never INSERT OR REPLACE: REPLACE deletes the
        // old row first, which would break every sale pointing at it.
        format!("INSERT INTO {table} ({col_list}) VALUES ({marks}) ON CONFLICT(id) DO UPDATE SET {sets}{guard}")
    };
    conn.execute(&sql, rusqlite::params_from_iter(values.iter()))?;
    Ok(())
}

// ---- Push --------------------------------------------------------------------

struct Pending {
    seq: i64,
    gen: i64,
    table: String,
    id: String,
}

/// Upload queued rows that are due. Returns how many went up, plus the first
/// rejection message if the cloud refused any (those stay queued and are
/// retried later, on the timetable above). `force` = "Sync now": try every
/// queued row, refused ones included.
async fn push(db: &Db, cloud: &Cloud, force: bool) -> Result<(usize, Option<String>), SyncErr> {
    let mut pending: Vec<Pending> = {
        let conn = db.0.lock().unwrap();
        load_due(&conn, force, chrono::Utc::now()).map_err(|e| SyncErr::Other(e.to_string()))?
    };
    pending.sort_by_key(|p| (table_rank(&p.table), p.seq));

    let mut sent = 0;
    let mut rejection: Option<String> = None;

    for table in TABLES {
        let group: Vec<&Pending> = pending.iter().filter(|p| p.table == table).collect();
        for chunk in group.chunks(push_batch(table)) {
            // Read the rows as they are right now.
            let mut batch: Vec<(&Pending, Map<String, Value>)> = Vec::new();
            {
                let conn = db.0.lock().unwrap();
                for p in chunk {
                    match read_row(&conn, table, &p.id) {
                        Ok(Some(row)) => batch.push((p, row)),
                        // Row gone (cannot normally happen): nothing to send.
                        Ok(None) => {
                            let _ =
                                conn.execute("DELETE FROM outbox WHERE seq = ?1", params![p.seq]);
                        }
                        // A read error (database busy, a bad value) is NOT
                        // "gone": keep the entry, try again next round. Deleting
                        // here could silently drop a sale from the upload list.
                        Err(_) => {}
                    }
                }
            }
            if batch.is_empty() {
                continue;
            }

            let rows: Vec<&Map<String, Value>> = batch.iter().map(|(_, r)| r).collect();
            match upload(cloud, table, &rows).await {
                Ok(()) => {
                    sent += batch.len();
                    clear_sent(db, batch.iter().map(|(p, _)| *p));
                }
                Err(SyncErr::Other(_)) => {
                    // One bad row must not hold back the rest: retry one by one.
                    for (p, row) in &batch {
                        match upload(cloud, table, &[row]).await {
                            Ok(()) => {
                                sent += 1;
                                clear_sent(db, std::iter::once(*p));
                            }
                            Err(SyncErr::Other(msg)) => {
                                let conn = db.0.lock().unwrap();
                                mark_refused(&conn, p.seq, p.gen, &msg, chrono::Utc::now());
                                rejection.get_or_insert(msg);
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }
    Ok((sent, rejection))
}

async fn upload(cloud: &Cloud, table: &str, rows: &[&Map<String, Value>]) -> Result<(), SyncErr> {
    // Events are write-once in the cloud: a retry of one already there is
    // simply skipped. Everything else is "insert, or update if it exists".
    let resolution = if is_append_only(table) {
        "ignore-duplicates"
    } else {
        "merge-duplicates"
    };
    let mut rows: Vec<Map<String, Value>> = rows.iter().map(|r| (*r).clone()).collect();

    // A newer app may know a column the cloud does not have yet (its schema
    // update has not been run). Rather than refuse the whole row, leave that
    // column out and send the rest; the column catches up once the cloud is
    // updated and the row next changes. Bounded, so it can never loop.
    for _ in 0..8 {
        let resp = cloud
            .post(&format!("{table}?on_conflict=id"))
            .header("Prefer", format!("resolution={resolution},return=minimal"))
            .json(&rows)
            .send()
            .await
            .map_err(net_err)?;
        if resp.status().is_success() {
            return Ok(());
        }
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        match unknown_cloud_column(&body) {
            Some(col) if rows.iter().any(|r| r.contains_key(&col)) => {
                for r in &mut rows {
                    r.remove(&col);
                }
            }
            _ => return Err(http_err_from(status, &body)),
        }
    }
    Err(SyncErr::Other(format!(
        "The cloud's {table} table is missing several columns. Run supabase/schema.sql again."
    )))
}

/// Pull the clashing receipt number out of a Postgres duplicate-key error, whose
/// details read: Key (store_id, receipt_number)=(store-1, PC1-000460) already exists.
fn clashing_receipt_number(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let details = v.get("details").and_then(Value::as_str)?;
    let start = details.find(")=(")? + 3;
    let len = details[start..].find(')')?;
    let number = details[start..start + len].rsplit(", ").next()?.trim();
    (!number.is_empty()).then(|| number.to_string())
}

/// "Could not find the 'app_version' column of 'devices' in the schema cache"
/// (PostgREST error PGRST204) → Some("app_version").
fn unknown_cloud_column(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    if v.get("code").and_then(Value::as_str) != Some("PGRST204") {
        return None;
    }
    let msg = v.get("message").and_then(Value::as_str)?;
    let start = msg.find("the '")? + 5;
    let len = msg[start..].find('\'')?;
    Some(msg[start..start + len].to_string())
}

/// Clear queue entries, but only those not changed again since being read.
fn clear_sent<'a>(db: &Db, sent: impl Iterator<Item = &'a Pending>) {
    let conn = db.0.lock().unwrap();
    for p in sent {
        let _ = conn.execute(
            "DELETE FROM outbox WHERE seq = ?1 AND gen = ?2",
            params![p.seq, p.gen],
        );
    }
}

// ---- Pull --------------------------------------------------------------------

#[derive(Deserialize)]
struct Head {
    table_name: String,
    head: i64,
}

/// Download rows other PCs uploaded. A cheap "what's newest" check comes
/// first, so a quiet store downloads almost nothing.
async fn pull(db: &Db, cloud: &Cloud) -> Result<(usize, Option<String>), SyncErr> {
    let heads: Vec<Head> = cloud.rpc("sync_heads", json!({})).await?;
    let heads: HashMap<String, i64> = heads.into_iter().map(|h| (h.table_name, h.head)).collect();
    let this_device = {
        let conn = db.0.lock().unwrap();
        this_device_id(&conn)
    };

    let mut received = 0;
    let mut problem: Option<String> = None;

    for table in TABLES {
        let head = heads.get(table).copied().unwrap_or(0);
        let (start, cols) = {
            let conn = db.0.lock().unwrap();
            let cursor: i64 = conn
                .query_row(
                    "SELECT server_seq FROM sync_cursors WHERE table_name = ?1",
                    params![table],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            (
                cursor,
                local_columns(&conn, table).map_err(|e| SyncErr::Other(e.to_string()))?,
            )
        };
        if head <= start {
            continue;
        }

        let page = page_size(table);
        let mut cursor = start;
        let mut from = (start - PULL_OVERLAP).max(0);
        'pages: loop {
            // Capped at the head seen above, so children never arrive ahead of
            // parents that were uploaded after that check.
            let rows = cloud
                .select(&format!(
                    "{table}?select=*&server_seq=gt.{from}&server_seq=lte.{head}&order=server_seq.asc&limit={page}"
                ))
                .await?;
            if rows.is_empty() {
                break;
            }

            let conn = db.0.lock().unwrap();
            let _ = conn.execute_batch("BEGIN");
            for row in &rows {
                let seq = row
                    .get("server_seq")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(from);
                if let Err(e) = apply_row(&conn, table, row, &cols, &this_device) {
                    // Keep the bookmark just below this row so it is retried next
                    // time instead of being skipped for good.
                    cursor = cursor.max(seq - 1);
                    problem.get_or_insert(format!(
                        "A change from another PC could not be saved here ({table}): {e}"
                    ));
                    let _ = conn.execute_batch("COMMIT");
                    save_cursor(&conn, table, cursor);
                    break 'pages;
                }
                if seq > start {
                    received += 1;
                }
                cursor = cursor.max(seq);
                from = seq;
            }
            let _ = conn.execute_batch("COMMIT");
            save_cursor(&conn, table, cursor);
            if rows.len() < page {
                break;
            }
        }
    }
    Ok((received, problem))
}

fn save_cursor(conn: &Connection, table: &str, seq: i64) {
    let _ = conn.execute(
        "INSERT INTO sync_cursors (table_name, server_seq) VALUES (?1, ?2)
         ON CONFLICT(table_name) DO UPDATE SET server_seq = excluded.server_seq",
        params![table, seq],
    );
}

// ---- One sync round ----------------------------------------------------------

/// Push, then pull. Never panics and never blocks selling: everything here
/// works on copies and holds the database lock only briefly.
///
/// `force` = a person pressed "Sync now" (or an admin action that should
/// happen at once): refused rows are retried too, ignoring their wait.
pub async fn run_cycle(db: &Db, shared: &SyncShared, force: bool) {
    {
        let mut s = shared.0.lock().unwrap();
        if s.running {
            return; // the timer and "Sync now" can overlap; one round at a time
        }
        s.running = true;
    }

    let env = {
        let conn = db.0.lock().unwrap();
        current_env(&conn)
    };
    let outcome = if env == "off" {
        None
    } else {
        Some(cycle(db, shared, &env, force).await)
    };

    let mut s = shared.0.lock().unwrap();
    s.running = false;
    match outcome {
        None => {
            s.online = None;
            s.last_error = None;
            s.cloud_busy = false;
        }
        Some(Ok(problem)) => {
            s.online = Some(true);
            s.last_error = problem;
            s.cloud_busy = false;
        }
        Some(Err(e)) => {
            s.online = match e {
                SyncErr::Offline => Some(false),
                SyncErr::NotSignedIn => None,
                SyncErr::Busy(_) | SyncErr::Other(_) => Some(true),
            };
            s.cloud_busy = matches!(e, SyncErr::Busy(_));
            if matches!(e, SyncErr::NotSignedIn) {
                s.token = None;
            }
            s.last_error = Some(e.message());
        }
    }
}

async fn cycle(
    db: &Db,
    shared: &SyncShared,
    env: &str,
    force: bool,
) -> Result<Option<String>, SyncErr> {
    let cloud = Cloud::connect(db, shared, env).await?;
    let (pushed, push_problem) = push(db, &cloud, force).await?;
    let (pulled, pull_problem) = pull(db, &cloud).await?;
    if pulled > 0 {
        if let Some(app) = APP.get() {
            use tauri::Emitter;
            let _ = app.emit(DATA_CHANGED_EVENT, pulled);
        }
    }

    let conn = db.0.lock().unwrap();
    // "Last synced" means the round got through: everything sendable went up
    // and other PCs' changes came down. A row the cloud refuses does NOT hold
    // it back any more (F-013): that row is shown on its own as "needs
    // attention", so the day-without-sync warning keeps meaning what it says.
    if pull_problem.is_none() {
        let _ = set_setting(&conn, "last_sync_ok_utc", &now_utc());
    }
    let problem = push_problem.or(pull_problem);
    if pushed > 0 || pulled > 0 || problem.is_some() {
        let _ = conn.execute(
            "INSERT INTO sync_log (id, synced_at_utc, pushed_count, pulled_count, error_message)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                crate::util::new_id(),
                now_utc(),
                pushed as i64,
                pulled as i64,
                problem
            ],
        );
        let _ = conn.execute(
            "DELETE FROM sync_log WHERE id NOT IN (SELECT id FROM sync_log ORDER BY synced_at_utc DESC LIMIT 200)",
            [],
        );
    }

    // Tell the other PCs this one is alive (the cloud stamps the time).
    let mut s = shared.0.lock().unwrap();
    if s.last_heartbeat.is_none_or(|t| t.elapsed() >= HEARTBEAT) {
        let device = this_device_id(&conn);
        if enqueue(&conn, "devices", &device).is_ok() {
            s.last_heartbeat = Some(Instant::now());
        }
    }
    Ok(problem)
}

/// True when this PC has nothing of its own yet: no sales, no items, nobody
/// who can log in. Only such a PC may join a store from the cloud.
pub(crate) fn is_fresh(conn: &Connection) -> bool {
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(1);
    count("SELECT COUNT(*) FROM sales") == 0
        && count("SELECT COUNT(*) FROM items") == 0
        && count("SELECT COUNT(*) FROM users WHERE pin_hash IS NOT NULL") == 0
}

/// A brand-new PC that has signed in to the cloud but has not joined a store
/// yet. The background sync must leave it alone: a round now would download the
/// whole store into the empty PC, and "Join" would then refuse (F-016). Joining
/// writes `store_joined`, which lifts this, so retries after a failed first
/// download still happen by themselves.
pub(crate) fn waiting_to_join(conn: &Connection) -> bool {
    get_setting(conn, "store_joined").is_none() && is_fresh(conn)
}

/// Runs for as long as the app is open. Uploads new changes within about five
/// seconds while online. A full check (and, when offline, a retry) runs every
/// 1 to 5 minutes, as set in Settings.
pub async fn background_loop(handle: tauri::AppHandle) {
    use tauri::Manager;
    let mut last_full: Option<Instant> = None;
    loop {
        let db = handle.state::<Db>();
        let shared = handle.state::<SyncShared>();
        // Only rows that are DUE count here. Counting every queued row made a
        // single refused row start a full round every 5 seconds, for ever.
        let (interval, due, waiting) = {
            let conn = db.0.lock().unwrap();
            (
                Duration::from_secs(interval_minutes(&conn) * 60),
                count_due(&conn, chrono::Utc::now()),
                waiting_to_join(&conn),
            )
        };
        let (online, cloud_busy) = {
            let s = shared.0.lock().unwrap();
            (s.online == Some(true), s.cloud_busy)
        };
        let full_due = last_full.is_none_or(|t| t.elapsed() >= interval);

        // A locked app (no license code yet) never talks to the cloud. Nothing
        // is lost: changes stay queued and go up once the code is entered.
        let unlocked = crate::license::is_unlocked();
        if unlocked && !waiting && (full_due || (due > 0 && online && !cloud_busy)) {
            run_cycle(&db, &shared, false).await;
            if full_due {
                last_full = Some(Instant::now());
            }
        }
        // Once a day: the local copy of this PC's database, and then the
        // cloud's own daily snapshots saved beside it, so the snapshot
        // history outlives the cloud's 30-day window.
        if let Some(_made) = crate::backup::auto_backup_if_due(&db) {
            // On the tablet, a copy also goes to Documents/StorePOS, where it
            // survives uninstalling the app (T7-11). Never fatal: the copy in
            // the app's own folder is already written.
            #[cfg(target_os = "android")]
            if let Ok(path) = &_made {
                if let Err(e) = crate::tablet_backup::share_to_documents(&handle, path).await {
                    eprintln!("could not copy today's backup to Documents: {e}");
                }
            }
            // The local backup above is made even while the app is locked.
            if unlocked {
                match crate::commands::sync::save_snapshots_to_disk(&db, &shared).await {
                    Ok(0) => {}
                    Ok(n) => println!("saved {n} cloud snapshot(s) to the backup folder"),
                    // Offline, or the folder is not writable: tomorrow's run
                    // picks up whatever was missed, so this is never fatal.
                    Err(e) => eprintln!("could not save cloud snapshots to disk: {e}"),
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- clashing_receipt_number ------------------------------------------
    //
    // When two PCs hand out the same receipt number, the cloud refuses the
    // second sale and sends back a duplicate-key error. The only thing worth
    // pulling out of that error is the receipt number, so the message can tell
    // the owner which sale to look at. Guessing wrong is worse than saying
    // nothing, so every odd shape must come back as None -- and none of them
    // may panic, because the number is cut out of the string by byte position.

    /// 1. The normal error body Postgres sends.
    #[test]
    fn clashing_receipt_number_reads_the_number_out_of_a_duplicate_key_error() {
        let body = r#"{"code":"23505","details":"Key (store_id, receipt_number)=(store-1, PC1-000460) already exists."}"#;
        assert_eq!(
            clashing_receipt_number(body),
            Some("PC1-000460".to_string())
        );
    }

    /// 2. A store name with a comma in it ("Cruz Store, Inc.") must not split
    /// the pair in the wrong place: the receipt number is the LAST part.
    #[test]
    fn clashing_receipt_number_handles_a_store_id_containing_a_comma() {
        let body = r#"{"details":"Key (store_id, receipt_number)=(Cruz Store, Inc., PC1-000460) already exists."}"#;
        assert_eq!(
            clashing_receipt_number(body),
            Some("PC1-000460".to_string())
        );
    }

    /// 3. The cloud can also answer with plain text or HTML, not JSON.
    #[test]
    fn clashing_receipt_number_returns_none_for_a_body_that_is_not_json() {
        assert_eq!(clashing_receipt_number("502 Bad Gateway"), None);
        assert_eq!(clashing_receipt_number(""), None);
        assert_eq!(
            clashing_receipt_number("<html>gateway timeout</html>"),
            None
        );
    }

    /// 4. Valid JSON, but no details field to read.
    #[test]
    fn clashing_receipt_number_returns_none_when_the_error_has_no_details() {
        assert_eq!(
            clashing_receipt_number(r#"{"message":"duplicate key value"}"#),
            None
        );
        assert_eq!(clashing_receipt_number(r#"{"details":null}"#), None);
        assert_eq!(clashing_receipt_number(r#"{"details":123}"#), None);
    }

    /// 5. A details string in a shape we do not recognise: say nothing rather
    /// than quote a fragment of the error as if it were a receipt number.
    #[test]
    fn clashing_receipt_number_returns_none_for_details_in_an_unexpected_shape() {
        // No "key=(value)" part at all.
        assert_eq!(
            clashing_receipt_number(r#"{"details":"something went wrong"}"#),
            None
        );
        // Opened but never closed.
        assert_eq!(
            clashing_receipt_number(r#"{"details":"Key (a, b)=(store-1, PC1-000460"}"#),
            None
        );
        // Empty where the number should be.
        assert_eq!(
            clashing_receipt_number(
                r#"{"details":"Key (store_id, receipt_number)=(store-1, ) already exists."}"#
            ),
            None
        );
        assert_eq!(clashing_receipt_number(r#"{"details":")=()"}"#), None);
    }

    /// 6. The number is cut out by byte position, so a non-English character
    /// anywhere in the message must not split a character in half and crash.
    /// A panic here would take down the sync loop over a wording detail.
    #[test]
    fn clashing_receipt_number_never_panics_on_multi_byte_characters() {
        let body = r#"{"details":"Key (store_id, receipt_number)=(Tiéndâ ☕, PC1-000460) already exists."}"#;
        assert_eq!(
            clashing_receipt_number(body),
            Some("PC1-000460".to_string())
        );

        // Odd placements that must come back as None, not a crash.
        assert_eq!(clashing_receipt_number(r#"{"details":"☕)=(☕"}"#), None);
        assert_eq!(
            clashing_receipt_number(r#"{"details":"Key ()=(ñ)"}"#),
            Some("ñ".to_string())
        );
    }

    // ---- Refused changes: back-off, counts, retry (QA finding F-013) --------
    //
    // A row the cloud refuses must wait 1, 5, 15, then 60 minutes between
    // tries, must stop counting as "waiting" after 3 refusals, and must never
    // hold up a fresh change (a new sale). Refusals are simulated by writing
    // attempts / last_tried_at_utc straight into the outbox; `now` is fixed so
    // every boundary is exact to the second.

    use crate::testing::TestDb;
    use chrono::{DateTime, TimeZone, Utc};

    fn fixed_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 18, 10, 0, 0).unwrap()
    }

    fn secs(n: i64) -> chrono::Duration {
        chrono::Duration::seconds(n)
    }

    /// A migrated store with an empty outbox, so every row a test sees is its own.
    fn empty_outbox() -> TestDb {
        let t = TestDb::new();
        t.conn.execute("DELETE FROM outbox", []).unwrap();
        t
    }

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

    /// Pretend the cloud has refused this row `attempts` times, last at `tried`.
    fn set_refused(conn: &Connection, seq: i64, attempts: i64, tried: Option<DateTime<Utc>>) {
        conn.execute(
            "UPDATE outbox SET attempts = ?2, last_tried_at_utc = ?3, last_error = 'refused' WHERE seq = ?1",
            params![seq, attempts, tried.map(utc_text)],
        )
        .unwrap();
    }

    fn due_seqs(conn: &Connection, force: bool, now: DateTime<Utc>) -> Vec<i64> {
        load_due(conn, force, now)
            .unwrap()
            .into_iter()
            .map(|p| p.seq)
            .collect()
    }

    fn row_state(conn: &Connection, seq: i64) -> (i64, i64, Option<String>, Option<String>) {
        conn.query_row(
            "SELECT attempts, gen, last_tried_at_utc, last_error FROM outbox WHERE seq = ?1",
            params![seq],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
    }

    /// Bulk-insert refused rows straight into the outbox (fast: one transaction).
    fn insert_refused_rows(conn: &Connection, n: usize, attempts: i64, tried: DateTime<Utc>) {
        conn.execute_batch("BEGIN").unwrap();
        {
            let mut stmt = conn
                .prepare(
                    "INSERT INTO outbox (table_name, record_id, queued_at_utc, attempts, last_tried_at_utc, last_error)
                     VALUES ('items', ?1, '2026-11-01T00:00:00Z', ?2, ?3, 'refused')",
                )
                .unwrap();
            for i in 0..n {
                stmt.execute(params![format!("stuck-{i}"), attempts, utc_text(tried)])
                    .unwrap();
            }
        }
        conn.execute_batch("COMMIT").unwrap();
    }

    /// 1. The timetable: 1st refusal waits 1 min, 2nd 5, 3rd 15, 4th and later
    /// 60. One second short of the wait is not due; exactly at it is due.
    #[test]
    fn refused_row_waits_1_5_15_then_60_minutes_and_the_boundary_counts_as_due() {
        for (attempts, wait_min) in [(1, 1), (2, 5), (3, 15), (4, 60), (9, 60)] {
            let t = empty_outbox();
            let refused_at = fixed_now();
            let seq = queue(&t.conn, "items", "item-1");
            set_refused(&t.conn, seq, attempts, Some(refused_at));
            let wait = chrono::Duration::minutes(wait_min);

            let early = refused_at + wait - secs(1);
            assert_eq!(
                count_due(&t.conn, early),
                0,
                "attempts={attempts}: due 1s before {wait_min} min"
            );
            assert!(
                due_seqs(&t.conn, false, early).is_empty(),
                "attempts={attempts}: loaded 1s early"
            );

            let on_time = refused_at + wait;
            assert_eq!(
                count_due(&t.conn, on_time),
                1,
                "attempts={attempts}: not due at exactly {wait_min} min"
            );
            assert_eq!(
                due_seqs(&t.conn, false, on_time),
                vec![seq],
                "attempts={attempts}"
            );

            // Right after the refusal it is certainly not due.
            assert_eq!(
                count_due(&t.conn, refused_at),
                0,
                "attempts={attempts}: due straight after a refusal"
            );
        }
    }

    /// 2a. A pile of refused rows that are NOT due must not hide a new sale.
    #[test]
    fn fresh_row_is_due_even_behind_thousands_of_waiting_refused_rows() {
        let t = empty_outbox();
        let now = fixed_now();
        insert_refused_rows(&t.conn, 5001, 4, now);
        let fresh = queue(&t.conn, "sales", "new-sale");

        assert_eq!(
            due_seqs(&t.conn, false, now),
            vec![fresh],
            "only the fresh row is due"
        );
        assert_eq!(count_due(&t.conn, now), 1);
    }

    /// 2b. Even when more than 5000 refused rows ARE due, the fresh row is sent
    /// first and so is never cut off by the 5000-row cap.
    #[test]
    fn fresh_row_is_inside_the_5000_cap_even_when_more_than_5000_refused_rows_are_due() {
        let t = empty_outbox();
        let now = fixed_now();
        insert_refused_rows(&t.conn, 5001, 4, now - chrono::Duration::hours(2));
        let fresh = queue(&t.conn, "sales", "new-sale");

        let due = due_seqs(&t.conn, false, now);
        assert_eq!(due.len(), 5000, "capped at 5000");
        assert_eq!(due[0], fresh, "the fresh row goes first");
        // The rest follow in queue order.
        assert!(
            due[1..].windows(2).all(|w| w[0] < w[1]),
            "refused rows in seq order"
        );
        assert_eq!(count_due(&t.conn, now), 5002, "count_due is not capped");
    }

    /// 3. "Sync now" (force) tries refused rows however recently they failed,
    /// still fresh first.
    #[test]
    fn force_returns_refused_rows_that_are_not_due_yet() {
        let t = empty_outbox();
        let now = fixed_now();
        let a = queue(&t.conn, "items", "a");
        let b = queue(&t.conn, "items", "b");
        let fresh = queue(&t.conn, "sales", "s");
        set_refused(&t.conn, a, 1, Some(now));
        set_refused(&t.conn, b, 5, Some(now));

        assert_eq!(due_seqs(&t.conn, false, now), vec![fresh]);
        assert_eq!(due_seqs(&t.conn, true, now), vec![fresh, a, b]);
    }

    /// 4. A PC clock put BACK after a refusal leaves "last tried" in the future.
    /// The row must be tried now, not after the clock catches up (days later).
    #[test]
    fn refused_row_tried_in_the_future_is_due_after_the_clock_moves_back() {
        let t = empty_outbox();
        let now = fixed_now();
        let a = queue(&t.conn, "items", "a");
        let b = queue(&t.conn, "items", "b");
        set_refused(&t.conn, a, 1, Some(now + secs(1)));
        set_refused(&t.conn, b, 6, Some(now + chrono::Duration::days(3)));

        assert_eq!(due_seqs(&t.conn, false, now), vec![a, b]);
        assert_eq!(count_due(&t.conn, now), 2);
    }

    /// A refused row whose "last tried" was cleared (mark_for_retry) is due.
    #[test]
    fn refused_row_with_no_last_tried_time_is_due() {
        let t = empty_outbox();
        let a = queue(&t.conn, "items", "a");
        set_refused(&t.conn, a, 7, None);
        assert_eq!(due_seqs(&t.conn, false, fixed_now()), vec![a]);
    }

    /// Rows for a table this version does not sync are skipped, not sent.
    #[test]
    fn load_due_skips_tables_that_are_not_synced() {
        let t = empty_outbox();
        let a = queue(&t.conn, "items", "a");
        queue(&t.conn, "held_transactions", "h");
        assert_eq!(due_seqs(&t.conn, true, fixed_now()), vec![a]);
        // And it must not count as due either, or the background loop would
        // start a round every 5 seconds for a row it can never send.
        assert_eq!(count_due(&t.conn, fixed_now()), 1);
    }

    /// A struggling cloud (5xx, 429, 408) is not the row's fault, so it must
    /// not be charged as a refusal; a real "no" (400, 403, 409) must be.
    #[test]
    fn cloud_trouble_is_busy_but_a_rule_breach_is_a_refusal() {
        use reqwest::StatusCode;
        for code in [500u16, 502, 503, 504, 429, 408] {
            let e = http_err_from(StatusCode::from_u16(code).unwrap(), "{}");
            assert!(matches!(e, SyncErr::Busy(_)), "HTTP {code} should be Busy");
        }
        for code in [400u16, 403, 404, 409, 422] {
            let e = http_err_from(StatusCode::from_u16(code).unwrap(), r#"{"message":"nope"}"#);
            assert!(
                matches!(e, SyncErr::Other(_)),
                "HTTP {code} should be a refusal"
            );
        }
        assert!(matches!(
            http_err_from(StatusCode::UNAUTHORIZED, "{}"),
            SyncErr::NotSignedIn
        ));
        // The receipt clash keeps its specific, helpful message.
        let clash = http_err_from(
            StatusCode::CONFLICT,
            r#"{"message":"duplicate key value violates unique constraint \"sales_receipt_number_unique\""}"#,
        );
        assert!(matches!(clash, SyncErr::Other(ref m) if m.contains("receipt prefix")));
    }

    /// F7-15: the cloud's range checks refuse an impossible number. The admin
    /// sees a plain message, and it is still a refusal (kept, never dropped).
    #[test]
    fn a_range_check_refusal_gets_a_plain_message() {
        use reqwest::StatusCode;
        let body = r#"{"code":"23514","details":null,"hint":null,"message":"new row for relation \"items\" violates check constraint \"items_price_centavos_range\""}"#;
        let e = http_err_from(StatusCode::BAD_REQUEST, body);
        assert!(
            matches!(e, SyncErr::Other(ref m) if m.contains("outside the safe limits") && m.contains("safe on this PC"))
        );
        assert!(
            matches!(e, SyncErr::Other(ref m) if m.ends_with("(Rule: items_price_centavos_range)"))
        );
        let ver = r#"{"code":"23514","message":"new row for relation \"users\" violates check constraint \"users_version_range\""}"#;
        let e = http_err_from(StatusCode::BAD_REQUEST, ver);
        assert!(
            matches!(e, SyncErr::Other(ref m) if m.contains("impossible edit number") && !m.contains("Inventory"))
        );
        // Some other check failing (not one of ours) keeps the cloud's own words.
        let other = r#"{"code":"23514","message":"new row for relation \"sales\" violates check constraint \"sales_status_check\""}"#;
        let e = http_err_from(StatusCode::BAD_REQUEST, other);
        assert!(matches!(e, SyncErr::Other(ref m) if m.contains("sales_status_check")));
        // ...even when the echoed row happens to contain "23514" and "_range".
        let tricky = r#"{"code":"23514","details":"Failing row contains (s1, ref 123514, note my_range).","message":"new row for relation \"sales\" violates check constraint \"sales_status_check\""}"#;
        let e = http_err_from(StatusCode::BAD_REQUEST, tricky);
        assert!(
            matches!(e, SyncErr::Other(ref m) if m.contains("sales_status_check") && !m.contains("safe limits"))
        );
    }

    /// 5. "Waiting" is fewer than 3 refusals; 3 or more is "needs attention".
    #[test]
    fn pending_and_needs_attention_split_at_three_refusals() {
        let t = empty_outbox();
        for (i, attempts) in [0, 1, 2, 3, 5].into_iter().enumerate() {
            let seq = queue(&t.conn, "items", &format!("r{i}"));
            if attempts > 0 {
                set_refused(&t.conn, seq, attempts, Some(fixed_now()));
            }
        }
        assert_eq!(count_pending(&t.conn), 3);
        assert_eq!(count_needs_attention(&t.conn), 2);
    }

    /// 6a. A refusal adds one to the count and stamps the time and reason.
    #[test]
    fn mark_refused_counts_the_refusal_and_stamps_time_and_reason() {
        let t = empty_outbox();
        let now = fixed_now();
        let seq = queue(&t.conn, "items", "a");
        let (_, gen, _, _) = row_state(&t.conn, seq);

        mark_refused(&t.conn, seq, gen, "duplicate barcode", now);
        assert_eq!(
            row_state(&t.conn, seq),
            (
                1,
                gen,
                Some("2026-11-18T10:00:00Z".to_string()),
                Some("duplicate barcode".to_string())
            )
        );

        mark_refused(&t.conn, seq, gen, "still a duplicate", now + secs(60));
        assert_eq!(
            row_state(&t.conn, seq),
            (
                2,
                gen,
                Some("2026-11-18T10:01:00Z".to_string()),
                Some("still a duplicate".to_string())
            )
        );
    }

    /// 6b. If the row was edited (re-queued) while its upload was in flight,
    /// the refusal belongs to the OLD copy: the fresh one must stay fresh.
    #[test]
    fn mark_refused_with_a_stale_gen_leaves_the_requeued_row_fresh() {
        let t = empty_outbox();
        let now = fixed_now();
        let seq = queue(&t.conn, "items", "a");
        let (_, gen_read, _, _) = row_state(&t.conn, seq);

        // The item is edited while the upload is out: enqueue bumps gen.
        assert_eq!(queue(&t.conn, "items", "a"), seq, "same queue entry");
        mark_refused(&t.conn, seq, gen_read, "refused old copy", now);

        let (attempts, gen, tried, err) = row_state(&t.conn, seq);
        assert_eq!(attempts, 0, "the edit must stay fresh");
        assert_eq!(gen, gen_read + 1);
        assert_eq!(tried, None);
        assert_eq!(err, None);
        assert_eq!(count_due(&t.conn, now), 1);
    }

    /// 7. Editing a stuck row re-queues it as fresh: due now, "waiting" again.
    #[test]
    fn enqueue_on_a_refused_row_makes_it_fresh_again() {
        let t = empty_outbox();
        let now = fixed_now();
        let seq = queue(&t.conn, "items", "a");
        set_refused(&t.conn, seq, 4, Some(now));
        let (_, gen_before, _, _) = row_state(&t.conn, seq);
        assert_eq!(count_needs_attention(&t.conn), 1);
        assert_eq!(count_due(&t.conn, now), 0);

        enqueue(&t.conn, "items", "a").unwrap();

        let (attempts, gen, _, err) = row_state(&t.conn, seq);
        assert_eq!(attempts, 0);
        assert_eq!(gen, gen_before + 1);
        assert_eq!(err, None, "the old reason no longer applies");
        assert_eq!(count_needs_attention(&t.conn), 0);
        assert_eq!(count_pending(&t.conn), 1);
        assert_eq!(due_seqs(&t.conn, false, now), vec![seq]);
    }

    /// 8. "Try again now": chosen rows are due at once but keep their refusal
    /// count (so they stay on the admin's list until one actually succeeds).
    #[test]
    fn mark_for_retry_makes_chosen_rows_due_now_and_keeps_their_count() {
        let t = empty_outbox();
        let now = fixed_now();
        let a = queue(&t.conn, "items", "a");
        let b = queue(&t.conn, "items", "b");
        let c = queue(&t.conn, "items", "c");
        let fresh = queue(&t.conn, "items", "d");
        set_refused(&t.conn, a, 3, Some(now));
        set_refused(&t.conn, b, 5, Some(now));
        set_refused(&t.conn, c, 1, Some(now));
        // A fresh row that was re-queued after a refusal keeps an old stamp.
        t.conn
            .execute(
                "UPDATE outbox SET last_tried_at_utc = '2026-11-01T00:00:00Z' WHERE seq = ?1",
                params![fresh],
            )
            .unwrap();

        assert_eq!(mark_for_retry(&t.conn, &[a]).unwrap(), 1);
        assert_eq!(
            due_seqs(&t.conn, false, now),
            vec![fresh, a],
            "a is due, b and c still wait"
        );
        assert_eq!(row_state(&t.conn, a).0, 3, "refusal count kept");
        assert_eq!(count_needs_attention(&t.conn), 2, "still needs attention");

        // Fresh rows and unknown seqs are not touched or counted.
        assert_eq!(mark_for_retry(&t.conn, &[fresh, 999_999]).unwrap(), 0);
        assert_eq!(
            row_state(&t.conn, fresh).2.as_deref(),
            Some("2026-11-01T00:00:00Z")
        );

        // Empty list = every refused row (a, b, c), fresh untouched.
        assert_eq!(mark_for_retry(&t.conn, &[]).unwrap(), 3);
        assert_eq!(due_seqs(&t.conn, false, now), vec![fresh, a, b, c]);
        assert_eq!(
            row_state(&t.conn, fresh).2.as_deref(),
            Some("2026-11-01T00:00:00Z")
        );
        assert_eq!(row_state(&t.conn, b).0, 5);
        assert_eq!(row_state(&t.conn, c).0, 1);
        assert_eq!(count_pending(&t.conn), 2);
        assert_eq!(count_needs_attention(&t.conn), 2);
    }

    // ---- PCs on different app versions (ticket S5-18) -----------------------
    //
    // During a staged update some PCs run the new version and some the old
    // one, and both read and write the same cloud rows. A row from a NEWER PC
    // can carry columns this PC has never heard of; a row from an OLDER PC can
    // lack columns this PC has. Neither may fail, blank a value, or let an
    // older edit win over a newer one.
    //
    // Not covered here (Postgres behaviour, not ours): the upload uses
    // PostgREST "resolution=merge-duplicates", which only updates the columns
    // present in the payload. That is what stops an older PC's upload from
    // blanking a newer column in the cloud; the tests below only prove the
    // older PC never puts such a column in its payload.

    /// Apply one cloud row exactly the way `pull` does: with this PC's own
    /// column list and this PC's device id.
    fn apply(t: &TestDb, table: &str, row: &Value) -> rusqlite::Result<()> {
        let cols = local_columns(&t.conn, table).unwrap();
        apply_row(
            &t.conn,
            table,
            row.as_object().expect("row is a JSON object"),
            &cols,
            &t.device_id,
        )
    }

    /// The fields of a local item that these tests care about.
    #[derive(Debug, PartialEq)]
    struct ItemNow {
        name: String,
        price_centavos: i64,
        version: i64,
        low_stock_threshold: i64,
        archived: i64,
        category: String,
    }

    fn item_now(conn: &Connection, id: &str) -> ItemNow {
        conn.query_row(
            "SELECT name, price_centavos, version, low_stock_threshold, archived, category FROM items WHERE id = ?1",
            params![id],
            |r| {
                Ok(ItemNow {
                    name: r.get(0)?,
                    price_centavos: r.get(1)?,
                    version: r.get(2)?,
                    low_stock_threshold: r.get(3)?,
                    archived: r.get(4)?,
                    category: r.get(5)?,
                })
            },
        )
        .unwrap()
    }

    /// A local item at a given version with a low-stock threshold set, which
    /// stands in for "a column the older PC does not know about".
    fn local_item(t: &TestDb, version: i64, threshold: i64) -> String {
        let id = t.add_item("Kopiko Brown", 1_200, 900);
        t.conn
            .execute(
                "UPDATE items SET version = ?2, low_stock_threshold = ?3, category = 'Coffee' WHERE id = ?1",
                params![id, version, threshold],
            )
            .unwrap();
        id
    }

    fn movement_count(conn: &Connection, id: &str) -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn stock_of(conn: &Connection, item_id: &str) -> i64 {
        conn.query_row(
            "SELECT stock FROM item_stock WHERE item_id = ?1",
            params![item_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// 1. A newer PC's item arrives with a column this PC's schema does not
    /// have ("shelf_location"), plus the cloud's own "server_seq". It applies
    /// with no error -- both as a brand-new item and as an edit -- the known
    /// fields land, and the unknown key is simply left out.
    #[test]
    fn newer_pcs_item_with_an_unknown_column_applies_and_the_unknown_key_is_ignored() {
        let t = empty_outbox();
        assert!(
            !local_columns(&t.conn, "items")
                .unwrap()
                .iter()
                .any(|c| c == "shelf_location"),
            "the test needs a column this schema really does not have"
        );

        // Brand-new item.
        let new_id = crate::util::new_id();
        let row = json!({
            "id": new_id, "store_id": t.store_id, "name": "Bear Brand 300g",
            "barcode": "4800361002233", "sku": null, "category": "Milk",
            "price_centavos": 15_750, "cost_centavos": 13_000,
            "low_stock_threshold": 4, "archived": 0, "version": 1,
            "shelf_location": "Aisle 3", "server_seq": 812
        });
        apply(&t, "items", &row).expect("an unknown column must not stop the row");
        assert_eq!(
            item_now(&t.conn, &new_id),
            ItemNow {
                name: "Bear Brand 300g".into(),
                price_centavos: 15_750,
                version: 1,
                low_stock_threshold: 4,
                archived: 0,
                category: "Milk".into(),
            }
        );

        // Edit of an item this PC already has.
        let id = local_item(&t, 2, 6);
        let edit = json!({
            "id": id, "store_id": t.store_id, "name": "Kopiko Brown 3-in-1",
            "category": "Coffee", "price_centavos": 1_350, "cost_centavos": 950,
            "low_stock_threshold": 10, "archived": 0, "version": 3,
            "shelf_location": "Counter rack", "server_seq": 813
        });
        apply(&t, "items", &edit).expect("an unknown column must not stop the edit");
        let now = item_now(&t.conn, &id);
        assert_eq!(now.name, "Kopiko Brown 3-in-1");
        assert_eq!(now.price_centavos, 1_350);
        assert_eq!(now.version, 3);
        assert_eq!(now.low_stock_threshold, 10);
    }

    /// 2a. An older PC's edit arrives without a column this PC has (here
    /// low_stock_threshold plays "the column the old version never heard of").
    /// The edit lands, and the missing column KEEPS this PC's value -- it is
    /// not reset to NULL or to its default.
    #[test]
    fn older_pcs_item_edit_missing_a_column_keeps_the_local_value_of_that_column() {
        let t = empty_outbox();
        let id = local_item(&t, 1, 7);

        let old_pc_edit = json!({
            "id": id, "store_id": t.store_id, "name": "Kopiko Brown (new pack)",
            "barcode": null, "sku": null, "category": "Coffee",
            "price_centavos": 1_300, "cost_centavos": 900,
            "archived": 0, "version": 2, "server_seq": 900
        });
        apply(&t, "items", &old_pc_edit).expect("a missing column must not stop the edit");

        let now = item_now(&t.conn, &id);
        assert_eq!(now.name, "Kopiko Brown (new pack)");
        assert_eq!(now.price_centavos, 1_300);
        assert_eq!(now.version, 2);
        assert_eq!(
            now.low_stock_threshold, 7,
            "the column the old PC does not know keeps its local value"
        );
    }

    /// 2b. An older PC's brand-new item arrives without that column: the
    /// column gets the schema default (0), and the item is saved.
    #[test]
    fn older_pcs_new_item_missing_columns_gets_the_schema_defaults() {
        let t = empty_outbox();
        let id = crate::util::new_id();
        let row = json!({
            "id": id, "store_id": t.store_id, "name": "Skyflakes 250g",
            "price_centavos": 4_500, "version": 1, "server_seq": 901
        });
        apply(&t, "items", &row).expect("a row with only the required fields must save");

        assert_eq!(
            item_now(&t.conn, &id),
            ItemNow {
                name: "Skyflakes 250g".into(),
                price_centavos: 4_500,
                version: 1,
                low_stock_threshold: 0,
                archived: 0,
                category: String::new(),
            }
        );
        let cost: i64 = t
            .conn
            .query_row(
                "SELECT cost_centavos FROM items WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(cost, 0);
    }

    /// 3. The version guard holds whatever columns the row carries. An older
    /// row (lower version) never overwrites a newer local edit -- not with an
    /// extra unknown column, not with a column missing. A row at a higher
    /// version does land, and still keeps the column it lacks.
    #[test]
    fn older_version_item_never_overwrites_a_newer_local_edit_whatever_columns_it_has() {
        let t = empty_outbox();
        let id = local_item(&t, 5, 7);
        let before = item_now(&t.conn, &id);

        // Version 4 from a newer PC, carrying an unknown column.
        let stale_with_extra = json!({
            "id": id, "store_id": t.store_id, "name": "STALE NAME", "category": "Old",
            "price_centavos": 1, "cost_centavos": 1, "low_stock_threshold": 99,
            "archived": 1, "version": 4, "shelf_location": "Back room", "server_seq": 950
        });
        apply(&t, "items", &stale_with_extra).unwrap();
        assert_eq!(
            item_now(&t.conn, &id),
            before,
            "a lower version with an extra column must change nothing"
        );

        // Version 4 from an older PC, lacking low_stock_threshold.
        let stale_missing = json!({
            "id": id, "store_id": t.store_id, "name": "STALE NAME", "category": "Old",
            "price_centavos": 1, "cost_centavos": 1, "archived": 1, "version": 4, "server_seq": 951
        });
        apply(&t, "items", &stale_missing).unwrap();
        assert_eq!(
            item_now(&t.conn, &id),
            before,
            "a lower version with a missing column must change nothing"
        );

        // Version 6 from an older PC, lacking low_stock_threshold: it wins,
        // and the column it does not know is still kept.
        let newer_missing = json!({
            "id": id, "store_id": t.store_id, "name": "Kopiko Brown v6", "category": "Coffee",
            "price_centavos": 1_400, "cost_centavos": 900, "archived": 0, "version": 6, "server_seq": 952
        });
        apply(&t, "items", &newer_missing).unwrap();
        let now = item_now(&t.conn, &id);
        assert_eq!(now.name, "Kopiko Brown v6");
        assert_eq!(now.price_centavos, 1_400);
        assert_eq!(now.version, 6);
        assert_eq!(now.low_stock_threshold, 7);
    }

    /// 3a. Two PCs on different versions both edit the same item starting
    /// from version 3, so both are now at version 4. The cloud keeps one of
    /// them. When that copy arrives at the PC whose edit was not kept, it must
    /// win (a tie at the SAME version goes to the cloud), or the two PCs would
    /// show different prices for good. The column the older PC does not know
    /// is still kept.
    #[test]
    fn same_version_item_from_the_cloud_wins_so_both_pcs_end_up_agreeing() {
        let t = empty_outbox();
        let id = local_item(&t, 4, 7);
        t.conn
            .execute(
                "UPDATE items SET price_centavos = 1_250 WHERE id = ?1",
                params![id],
            )
            .unwrap();

        let cloud_kept = json!({
            "id": id, "store_id": t.store_id, "name": "Kopiko Brown", "category": "Coffee",
            "price_centavos": 1_300, "cost_centavos": 900, "archived": 0, "version": 4, "server_seq": 955
        });
        apply(&t, "items", &cloud_kept).unwrap();
        let now = item_now(&t.conn, &id);
        assert_eq!(
            now.price_centavos, 1_300,
            "the cloud's copy wins a same-version tie"
        );
        assert_eq!(now.version, 4);
        assert_eq!(now.low_stock_threshold, 7);
    }

    /// 3b. While this PC still has its own edit waiting to upload, a cloud
    /// copy of that item is left alone, even a higher version with extra
    /// columns: ours goes up next and the cloud decides.
    #[test]
    fn item_with_an_unsent_local_edit_ignores_the_cloud_copy_even_from_a_newer_pc() {
        let t = empty_outbox();
        let id = local_item(&t, 2, 7);
        enqueue(&t.conn, "items", &id).unwrap();
        let before = item_now(&t.conn, &id);

        let row = json!({
            "id": id, "store_id": t.store_id, "name": "From the cloud", "category": "Coffee",
            "price_centavos": 9_999, "version": 9, "shelf_location": "Aisle 1", "server_seq": 960
        });
        apply(&t, "items", &row).unwrap();
        assert_eq!(item_now(&t.conn, &id), before);
    }

    /// 4. An event (stock movement) from a newer PC with an unknown column is
    /// added once. A retry of the same event -- even one that somehow carries
    /// a different number -- is ignored: no duplicate, no error, stock counted
    /// once.
    #[test]
    fn newer_pcs_stock_movement_with_an_unknown_column_is_added_once_and_a_retry_is_ignored() {
        let t = empty_outbox();
        let item = t.add_item("Lucky Me Pancit Canton", 1_600, 1_200);
        t.add_stock(item.as_str(), 10);

        let mv_id = crate::util::new_id();
        let row = json!({
            "id": mv_id, "store_id": t.store_id, "item_id": item, "device_id": t.device_id,
            "quantity_change": -3, "movement_type": "sale", "reason": null,
            "sale_id": null, "created_by": null, "created_at_utc": "2026-11-18T02:00:00Z",
            "batch_code": "B-2026-11", "server_seq": 4_001
        });
        apply(&t, "stock_movements", &row).expect("an unknown column must not stop the event");
        assert_eq!(movement_count(&t.conn, &mv_id), 1);
        assert_eq!(stock_of(&t.conn, &item), 7);

        // The same event again (the pull overlaps pages on purpose).
        apply(&t, "stock_movements", &row).expect("a repeat must be quietly skipped");
        // And a tampered repeat: events are write-once, so it changes nothing.
        let mut changed = row.clone();
        changed["quantity_change"] = json!(-300);
        apply(&t, "stock_movements", &changed).expect("a repeat must be quietly skipped");

        assert_eq!(movement_count(&t.conn, &mv_id), 1, "no duplicate event");
        assert_eq!(
            stock_of(&t.conn, &item),
            7,
            "stock counted once, with the original number"
        );
    }

    /// 5. What this PC uploads for an item is exactly its own columns: every
    /// one of them, and nothing else. So an older PC can never send a key it
    /// does not know, and so cannot blank a newer column in the cloud (the
    /// cloud's merge only touches the keys that are sent).
    #[test]
    fn uploaded_item_holds_exactly_this_pcs_own_columns() {
        let t = empty_outbox();
        let id = local_item(&t, 3, 7);

        let row = read_row(&t.conn, "items", &id)
            .unwrap()
            .expect("the item exists");
        let mut sent: Vec<String> = row.keys().cloned().collect();
        let mut known = local_columns(&t.conn, "items").unwrap();
        sent.sort();
        known.sort();
        assert_eq!(sent, known);
        assert!(
            !row.contains_key("server_seq"),
            "the cloud's own counter is never sent up"
        );
        assert_eq!(row["low_stock_threshold"], json!(7));
        assert_eq!(row["version"], json!(3));
        assert_eq!(row["price_centavos"], json!(1_200));

        // An item that is not there gives nothing to send, not an error.
        assert!(read_row(&t.conn, "items", "no-such-item")
            .unwrap()
            .is_none());
    }

    /// 5b. Round trip between versions: what one PC uploads, another PC can
    /// apply as-is. A newer PC's copy, with an extra column, lands on this PC
    /// and the two copies agree on every column this PC knows.
    #[test]
    fn an_uploaded_item_plus_an_extra_column_applies_cleanly_on_another_pc() {
        let sender = empty_outbox();
        let id = local_item(&sender, 4, 3);
        let mut row = read_row(&sender.conn, "items", &id).unwrap().unwrap();
        row.insert("shelf_location".into(), json!("Aisle 2"));
        row.insert("server_seq".into(), json!(77));

        // A second PC of the same store: give it a store row with the sender's id.
        let receiver = empty_outbox();
        receiver
            .conn
            .execute(
                "INSERT INTO stores (id, name) VALUES (?1, 'Test Store')",
                params![sender.store_id],
            )
            .unwrap();
        apply(&receiver, "items", &Value::Object(row)).expect("applies cleanly");

        let mine = read_row(&receiver.conn, "items", &id).unwrap().unwrap();
        let theirs = read_row(&sender.conn, "items", &id).unwrap().unwrap();
        assert_eq!(mine, theirs);
    }

    // ---- The cloud schema covers every synced table --------------------------

    #[test]
    fn every_synced_table_is_wired_into_the_cloud_schema() {
        let schema = include_str!("../../supabase/schema.sql");

        // Each `foreach t in array array[...] loop ... end loop` in the file:
        // the table names, and the loop body that says what is done to them.
        let loops: Vec<(Vec<String>, &str)> = schema
            .split("foreach t in array array[")
            .skip(1)
            .map(|chunk| {
                let close = chunk.find(']').expect("the table list closes");
                let names = chunk[..close]
                    .split(',')
                    .map(|n| n.trim().trim_matches('\'').to_string())
                    .collect();
                let body_end = chunk.find("end loop").expect("the loop ends");
                (names, &chunk[close..body_end])
            })
            .collect();
        let tables_where = |what: &str| -> Vec<String> {
            loops
                .iter()
                .filter(|(_, body)| body.contains(what))
                .flat_map(|(names, _)| names.clone())
                .collect()
        };
        let seq_tables = tables_where("execute function stamp_server_seq()");
        let no_delete_tables = tables_where("execute function refuse_delete()");
        let newest_tables = tables_where("execute function keep_newest_version()");
        let policy_tables = tables_where("create policy \"store members\"");
        assert!(
            !seq_tables.is_empty()
                && !no_delete_tables.is_empty()
                && !newest_tables.is_empty()
                && !policy_tables.is_empty()
        );

        for t in TABLES {
            let t_s = t.to_string();
            assert!(
                schema.contains(&format!("create table if not exists {t} (")),
                "{t}: no cloud table"
            );
            assert!(
                schema.contains(&format!(" from {t}\n")),
                "{t}: missing from sync_heads()"
            );
            assert!(
                schema
                    .lines()
                    .any(|l| l.starts_with(&format!("alter table {t} "))
                        && l.ends_with("enable row level security;")),
                "{t}: row-level security is not switched on"
            );
            assert!(seq_tables.contains(&t_s), "{t}: no server_seq trigger");
            assert!(
                no_delete_tables.contains(&t_s),
                "{t}: deletes are not refused"
            );
            // stores and sale_lines have store policies of their own, written out by hand.
            if t != "stores" && t != "sale_lines" {
                assert!(
                    policy_tables.contains(&t_s),
                    "{t}: no store-membership policy"
                );
            } else {
                assert!(
                    schema.contains(&format!("create policy \"store members\" on {t} ")),
                    "{t}: no store policy"
                );
            }
            if is_versioned(t) {
                assert!(
                    newest_tables.contains(&t_s),
                    "{t}: the cloud does not keep the newest version"
                );
            }
        }
    }

    // ---- waiting_to_join (F-016) -------------------------------------------
    //
    // A brand-new PC that has signed in to the cloud must not be filled by the
    // background sync before the person presses "Join".

    #[test]
    fn a_new_pc_that_has_not_joined_is_left_alone_by_the_background_sync() {
        let db = crate::testing::TestDb::new();
        assert!(
            waiting_to_join(&db.conn),
            "empty PC, no joined mark: hold the sync"
        );
    }

    #[test]
    fn joining_a_store_lets_the_background_sync_run_even_before_anything_downloads() {
        let db = crate::testing::TestDb::new();
        set_setting(&db.conn, "store_joined", "1").unwrap();
        assert!(is_fresh(&db.conn), "nothing has come down yet");
        assert!(
            !waiting_to_join(&db.conn),
            "but the join is done, so a failed first download can be retried"
        );
    }

    #[test]
    fn a_pc_with_staff_items_or_sales_is_never_held_back() {
        // A running shop: has a member of staff who can log in.
        let staff = crate::testing::TestDb::new();
        let id = staff.add_user("amy", "Amy", "admin");
        staff
            .conn
            .execute("UPDATE users SET pin_hash = 'x' WHERE id = ?1", params![id])
            .unwrap();
        assert!(!waiting_to_join(&staff.conn), "a PC with staff must sync");

        // Items alone (for example a restored backup) also count as a set-up PC.
        let items = crate::testing::TestDb::new();
        items.add_item("Soap", 1000, 500);
        assert!(!waiting_to_join(&items.conn), "a PC with items must sync");

        // Sales alone, too.
        let sales = crate::testing::TestDb::new();
        let cashier = sales.add_user("bo", "Bo", "cashier");
        sales.add_sale(crate::testing::sale(&cashier, 100));
        assert!(!waiting_to_join(&sales.conn), "a PC with sales must sync");
    }

    // ---- A late cloud reply never brings a sign-in back ---------------------
    //
    // A sign-in or refresh reply asked for before the sign-in was forgotten
    // (sign-out, project switch, new store, restore) must be thrown away.

    fn sign_in_fixture() -> (Db, SyncShared) {
        let db = crate::testing::TestDb::new();
        (Db(std::sync::Mutex::new(db.conn)), SyncShared::new())
    }

    fn reply(refresh: &str) -> TokenResp {
        TokenResp {
            access_token: format!("access-{refresh}"),
            refresh_token: refresh.to_string(),
            expires_in: 3600,
        }
    }

    fn saved(db: &Db, key: &str) -> Option<String> {
        get_setting(&db.0.lock().unwrap(), key)
    }

    #[test]
    fn a_reply_saves_when_nothing_changed_meanwhile() {
        let (db, shared) = sign_in_fixture();
        let generation = shared.generation();
        let ok = save_tokens_if_current(&db, &shared, "test", &reply("r1"), generation, Some("a@b.c"), |_| Ok(()));
        assert_eq!(ok, Ok(true));
        assert_eq!(saved(&db, "cloud_refresh_test").as_deref(), Some("r1"));
        assert_eq!(saved(&db, "cloud_email_test").as_deref(), Some("a@b.c"));
        assert!(shared.0.lock().unwrap().token.is_some());
    }

    #[test]
    fn a_reply_that_arrives_after_the_sign_in_was_forgotten_is_thrown_away() {
        let (db, shared) = sign_in_fixture();
        let generation = shared.generation();
        // e.g. "New store" finished, or an admin signed out, while the cloud was answering.
        shared.forget_token();
        let ok = save_tokens_if_current(&db, &shared, "test", &reply("late"), generation, Some("a@b.c"), |_| Ok(()));
        assert_eq!(ok, Ok(false));
        assert_eq!(saved(&db, "cloud_refresh_test"), None);
        assert_eq!(saved(&db, "cloud_email_test"), None);
        assert!(shared.0.lock().unwrap().token.is_none());
    }

    #[test]
    fn a_late_refresh_cannot_overwrite_a_new_sign_in() {
        let (db, shared) = sign_in_fixture();
        let refresh_started = shared.generation();
        // A brand-new sign-in is saved while an old refresh is still on its way.
        let now = shared.generation();
        save_tokens_if_current(&db, &shared, "test", &reply("new"), now, Some("a@b.c"), |_| Ok(())).unwrap();
        let ok = save_tokens_if_current(&db, &shared, "test", &reply("old"), refresh_started, None, |_| Ok(()));
        assert_eq!(ok, Ok(false));
        assert_eq!(saved(&db, "cloud_refresh_test").as_deref(), Some("new"));
    }

    #[test]
    fn a_failed_check_saves_nothing() {
        let (db, shared) = sign_in_fixture();
        let generation = shared.generation();
        let ok = save_tokens_if_current(&db, &shared, "test", &reply("r1"), generation, Some("a@b.c"), |_| {
            Err("This PC already has its own data".into())
        });
        assert!(ok.is_err());
        assert_eq!(saved(&db, "cloud_refresh_test"), None);
        assert_eq!(saved(&db, "cloud_email_test"), None);
        assert!(shared.0.lock().unwrap().token.is_none());
    }

    #[test]
    fn a_pending_sign_in_is_refused_after_a_restore_or_setup() {
        let (db, shared) = sign_in_fixture();
        let pending = PendingSignIn {
            env: "test".into(),
            email: "a@b.c".into(),
            tokens: reply("r1"),
            generation: shared.generation(),
        };
        shared.forget_token(); // what first_run_setup, restore and sign-out do
        let err = pending.save(&db, &shared, |_| Ok(())).unwrap_err();
        assert!(err.contains("not saved"), "{err}");
        assert_eq!(saved(&db, "cloud_refresh_test"), None);
    }
}
