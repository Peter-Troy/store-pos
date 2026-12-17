// The license (owner's decisions, 2026-12-15): no code, no app.
//
// The owner has 10 secret codes and types one on each PC when installing
// Store POS. Any of them unlocks any PC. Guide: docs/license-codes.md.
//
//   * The secret code is NEVER saved. It is used once, to sign a license for
//     this one PC, and then forgotten. Only that license is kept, so nothing on
//     a customer's PC shows the code, and the license is no use on another PC.
//   * The app holds only a public key for each code. It can recognise a code
//     but cannot show one or make a license without one.
//   * The license is kept in C:\StorePOS\license.txt, beside the data folder and
//     NOT in the database, so restoring a backup or joining a store never
//     brings in another PC's license or loses this one.
//   * It is checked when the app opens. An unlocked app is never locked again
//     while it runs, so a sale in progress is safe.
//   * The lock is `gate` below: ONE place in front of every command, so a new
//     command is locked without anyone having to remember it.
//
// This stops casual copying. It cannot stop a skilled person who changes the
// app itself; nothing that runs on their PC can.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// The public key of each secret code, in the order of the owner's list. NOT
/// secret. Made by scripts/make-secret-codes.mjs.
///
/// Removing or changing a line LOCKS every PC that was unlocked with that code.
/// If a code leaks, keep its line here (so paid-up PCs go on working) and
/// refuse that code in `make_license` instead (docs/license-codes.md says what
/// that does and does not stop).
const CODE_KEYS: [&str; 10] = [
    "c595a789d124efbf080020e8ab8cff665edc021abbeec359d65ff289f7a4624a",
    "5ee9d04b8f5fb84342a7264df7e1bb5d83105c56e309ce6f410d0ee4eed4836d",
    "b1c4424ff0e26284413aba290080876734ac6cddcaf26dab01a7843ed7383f0c",
    "14f2a42782388f7202a63b7c641d0cf930bae1b7ff2eb69c28097b7978c5d1f1",
    "86fa4b1bcdf72137843eb1db65b410ce45d08805651906959fb7eca628428407",
    "4e5cb3e12f16603e55afb4a71aea4c03ca492fc7965c6d406cd92cf91ba441dd",
    "7f08da3d45a28a462aeafe8d709c802deefc76d19c35862cff01f6f1c700bcec",
    "b0b17a346c0f8ec12495f8c2d242fc99d0ac0f0690e0a0285183447cb1f3e16d",
    "72928e704161d636c43cc741751f875daf04e0e179778c0039cc075a75ffbce8",
    "b023e12e063426c4289f9134d79cf7f5f635dd0a4b20a8017bf999aaf5b0bd97",
];

/// What a license's signature covers starts with this, so it can never be
/// mistaken for a signature made for anything else.
const DOMAIN: &[u8] = b"storepos-license-v2\n";

/// Crockford base32: no I, L, O or U, so nothing is mistaken for 1 or 0.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A secret code: 19 random characters and a last one worked out from them.
const SECRET_CODE_LEN: usize = 20;
const PC_ID_LEN: usize = 12;
const SIGNATURE_LEN: usize = 64;
/// Far longer than any real license (about 150 characters).
const MAX_LICENSE_LEN: usize = 4000;

const LOCKED: &str = "Store POS is locked until the license code is entered on this PC.";
const NO_CODE: &str = "Type the license code first.";
const MISTYPED: &str =
    "That license code has a typing mistake. Check each letter and number, then try again.";
const WRONG_CODE: &str = "That license code is not right.";
const OTHER_PC: &str =
    "Store POS was unlocked on a different computer, not this one. Contact your Store POS seller.";
const BAD_LICENSE: &str =
    "This PC's saved license is damaged or out of date. Enter the license code again.";
const NO_PC_ID: &str =
    "Store POS could not recognise this PC. Restart the PC and try again. If it keeps happening, contact your Store POS seller.";

/// The commands that still answer while the app is locked: only what the
/// license screen itself needs. Nothing here reads or changes the shop's data.
const OPEN_WHILE_LOCKED: [&str; 4] = [
    "startup_state",
    "license_status",
    "enter_license",
    "app_version",
];

/// A saved license that passed every check.
#[derive(Debug, Clone, PartialEq)]
struct License {
    /// Which of the owner's codes unlocked this PC, 1 to 10.
    code_number: usize,
    unlocked_on: String,
}

/// What the screen is told. Its copy is `LicenseStatus` in types.ts.
#[derive(Debug, Clone, Serialize)]
pub struct LicenseStatus {
    /// May the app be used?
    pub unlocked: bool,
    /// False on the tablet, which needs no code yet.
    pub required: bool,
    /// The place of the code in the owner's list, never the code itself.
    pub code_number: Option<usize>,
    pub unlocked_on: Option<String>,
    /// Why a saved license was not accepted, in plain words.
    pub problem: Option<String>,
}

/// The answer worked out when the app opened. None until then, which counts as
/// locked.
static STATUS: Mutex<Option<LicenseStatus>> = Mutex::new(None);

/// A crash elsewhere while this was held must not stop the whole till.
fn status_lock() -> MutexGuard<'static, Option<LicenseStatus>> {
    STATUS.lock().unwrap_or_else(|p| p.into_inner())
}

fn locked_status(problem: Option<String>) -> LicenseStatus {
    LicenseStatus {
        unlocked: false,
        required: true,
        code_number: None,
        unlocked_on: None,
        problem,
    }
}

fn unlocked_status(license: License) -> LicenseStatus {
    LicenseStatus {
        unlocked: true,
        required: true,
        code_number: Some(license.code_number),
        unlocked_on: Some(license.unlocked_on),
        problem: None,
    }
}

/// Windows needs a code, in the real shop AND the test shop (owner,
/// 2026-12-15: a free test shop would be a free till). The tablet does not yet.
/// There is deliberately no switch or setting that turns this off.
fn code_required() -> bool {
    cfg!(windows)
}

/// Where this PC's license is saved: the open shop's own folder.
fn license_file() -> PathBuf {
    crate::mode::root().join("license.txt")
}

/// Where a saved license is looked for. It belongs to the PC, not to a shop, so
/// unlocking the real shop also opens the test shop, and the reverse.
fn license_files() -> [PathBuf; 2] {
    let other = crate::mode::root_for(!crate::mode::is_test());
    [license_file(), other.join("license.txt")]
}

/// Work out whether this PC is licensed. Called once, when the app opens.
pub fn check_at_start() {
    let status = if code_required() {
        status_from_files(&license_files(), &this_pc_ids(), &CODE_KEYS)
    } else {
        LicenseStatus {
            unlocked: true,
            required: false,
            code_number: None,
            unlocked_on: None,
            problem: None,
        }
    };
    *status_lock() = Some(status);
}

/// Any one good license unlocks. Otherwise the open shop's own file does the
/// talking, and the other shop's only if that one has nothing to say.
fn status_from_files(files: &[PathBuf], pc_ids: &[String], keys: &[&str]) -> LicenseStatus {
    let mut locked = locked_status(None);
    for file in files {
        let status = status_from_file(file, pc_ids, keys);
        if status.unlocked {
            return status;
        }
        if locked.problem.is_none() {
            locked = status;
        }
    }
    locked
}

fn status_from_file(file: &Path, pc_ids: &[String], keys: &[&str]) -> LicenseStatus {
    if pc_ids.is_empty() {
        return locked_status(Some(NO_PC_ID.into()));
    }
    let saved = match read_license(file) {
        Ok(Some(saved)) => saved,
        Ok(None) => return locked_status(None),
        Err(e) => {
            return locked_status(Some(format!(
            "This PC's saved license could not be read. Close Store POS and open it again. ({e})"
        )))
        }
    };
    match check_license(&saved, pc_ids, keys) {
        Ok(license) => unlocked_status(license),
        Err(problem) => locked_status(Some(problem)),
    }
}

/// The saved license, or None when there is no file. Tries a few times: an
/// antivirus can hold a file for a moment just as the app opens, and that must
/// not lock a paid-up shop.
fn read_license(file: &Path) -> std::io::Result<Option<String>> {
    let mut tries = 0;
    loop {
        match std::fs::read(file) {
            Ok(bytes) => return Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if tries >= 15 => return Err(e), // about 3 seconds
            Err(_) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
}

/// Written beside the real file first, pushed onto the disk, then swapped in,
/// so a power cut cannot leave an empty file or half a license behind.
fn save_license(file: &Path, license: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = file.with_extension("tmp");
    let mut out = std::fs::File::create(&temp)?;
    out.write_all(format!("{license}\r\n").as_bytes())?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&temp, file)
}

/// May the app be used right now? The background sync asks too, so a locked
/// app never talks to the cloud.
pub fn is_unlocked() -> bool {
    status_lock().as_ref().is_some_and(|s| s.unlocked)
}

fn may_run(command: &str, unlocked: bool) -> bool {
    unlocked || OPEN_WHILE_LOCKED.contains(&command)
}

/// Stands in front of every engine command (lib.rs). While the app is locked,
/// everything outside OPEN_WHILE_LOCKED is refused, whatever the screen asks.
pub fn gate<F>(
    commands: F,
) -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static
where
    F: Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static,
{
    move |invoke| {
        if may_run(invoke.message.command(), is_unlocked()) {
            commands(invoke)
        } else {
            invoke.resolver.reject(LOCKED);
            true
        }
    }
}

#[tauri::command]
pub fn license_status() -> LicenseStatus {
    status_lock().clone().unwrap_or_else(|| locked_status(None))
}

/// Check the typed secret code and, if it is right, save a license for this PC
/// and unlock. The code itself is not kept, logged or repeated in a message.
#[tauri::command]
pub async fn enter_license(code: String) -> Result<LicenseStatus, String> {
    let mut status = status_lock();
    if let Some(s) = status.as_ref().filter(|s| s.unlocked) {
        return Ok(s.clone());
    }
    let today = crate::util::today_local();
    let now = enter(&code, &this_pc_ids(), &CODE_KEYS, &today, &license_file())?;
    *status = Some(now.clone());
    Ok(now)
}

fn enter(
    code: &str,
    pc_ids: &[String],
    keys: &[&str],
    today: &str,
    file: &Path,
) -> Result<LicenseStatus, String> {
    let pc_id = pc_ids.first().ok_or(NO_PC_ID)?;
    let saved = make_license(code, pc_id, keys, today)?;
    // The same check the app will do tomorrow morning, before trusting it today.
    let license = check_license(&saved, pc_ids, keys)?;
    // Only a license that has been written down unlocks the app. Otherwise it
    // would work today and be locked again at the next start.
    save_license(file, &saved).map_err(|e| {
        format!("The code is right, but the license could not be saved on this PC, so Store POS is still locked. Check that the disk is not full, then try again. ({e})")
    })?;
    Ok(unlocked_status(license))
}

// ---- The secret code -----------------------------------------------------------

/// The signing key that belongs to a secret code. FROZEN, like the PC's ID:
/// changing this makes all 10 of the owner's codes stop working.
/// (make-secret-codes.mjs works it out the same way.)
fn key_from_code(code: &str) -> SigningKey {
    let seed: [u8; 32] = Sha256::new()
        .chain_update(b"storepos-secret-code-v1|")
        .chain_update(code.as_bytes())
        .finalize()
        .into();
    SigningKey::from_bytes(&seed)
}

/// Turn a typed secret code into a license for one PC:
/// base32( signature + "2|<PC ID>|<date>" ).
fn make_license(code: &str, pc_id: &str, keys: &[&str], today: &str) -> Result<String, String> {
    let code = clean(code);
    if code.is_empty() {
        return Err(NO_CODE.into());
    }
    if code.len() != SECRET_CODE_LEN
        || check_character(&code[..SECRET_CODE_LEN - 1]) != code.chars().last()
    {
        return Err(MISTYPED.into());
    }
    let key = key_from_code(&code);
    let public = key.verifying_key();
    if !keys.iter().any(|k| public_key(k) == Some(public)) {
        return Err(WRONG_CODE.into());
    }
    let text = format!("2|{pc_id}|{today}");
    let signature = key.sign(&[DOMAIN, text.as_bytes()].concat());
    Ok(to_base32(
        &[&signature.to_bytes()[..], text.as_bytes()].concat(),
    ))
}

// ---- The saved license -----------------------------------------------------------

/// Was this license made with one of the owner's codes, and for this PC?
/// `pc_ids` is every ID this PC answers to (see `pick_pc_ids`).
fn check_license(saved: &str, pc_ids: &[String], keys: &[&str]) -> Result<License, String> {
    if saved.len() > MAX_LICENSE_LEN {
        return Err(BAD_LICENSE.into());
    }
    let bytes = from_base32(&clean(saved)).ok_or(BAD_LICENSE)?;
    if bytes.len() <= SIGNATURE_LEN {
        return Err(BAD_LICENSE.into());
    }
    let (signature, text) = bytes.split_at(SIGNATURE_LEN);
    let signature = Signature::from_slice(signature).map_err(|_| BAD_LICENSE)?;
    let signed = [DOMAIN, text].concat();
    let code_number = keys
        .iter()
        .position(|k| public_key(k).is_some_and(|k| k.verify_strict(&signed, &signature).is_ok()))
        .ok_or(BAD_LICENSE)?
        + 1;

    // From here on the text is known to be our own.
    let text = std::str::from_utf8(text).map_err(|_| BAD_LICENSE)?;
    let mut parts = text.splitn(3, '|');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("2"), Some(for_pc), Some(unlocked_on)) => {
            if !pc_ids.iter().any(|id| id == for_pc) {
                return Err(OTHER_PC.into());
            }
            Ok(License {
                code_number,
                unlocked_on: unlocked_on.to_string(),
            })
        }
        _ => Err(BAD_LICENSE.into()),
    }
}

fn public_key(hex: &str) -> Option<VerifyingKey> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    VerifyingKey::from_bytes(&bytes).ok()
}

/// Capitals only. Spaces, line breaks and dashes are dropped, and the usual
/// look-alikes are put right.
fn clean(typed: &str) -> String {
    typed
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect()
}

/// The last character of a secret code or PC ID, worked out from the others. It
/// catches every single mistyped character. None if a character is not ours.
fn check_character(rest: &str) -> Option<char> {
    let mut sum = 0;
    for (i, c) in rest.bytes().enumerate() {
        sum += ALPHABET.iter().position(|a| *a == c)? * (2 * i + 1);
    }
    Some(ALPHABET[sum % 32] as char)
}

fn to_base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 8 / 5 + 1);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for b in bytes {
        buffer = (buffer << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[(buffer >> bits) as usize & 31] as char);
        }
        buffer &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(ALPHABET[(buffer << (5 - bits)) as usize & 31] as char);
    }
    out
}

fn from_base32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let value = ALPHABET.iter().position(|a| *a == c)? as u32;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---- Which PC is this? ----------------------------------------------------------

/// The ID for one machine fact. It is a one-way scramble, so the real serial
/// numbers are never saved.
fn pc_id_from(kind: &str, value: &[u8]) -> String {
    let digest = Sha256::new()
        .chain_update(b"storepos-pc-v1|")
        .chain_update(kind.as_bytes())
        .chain_update(b"|")
        .chain_update(value)
        .finalize();
    let number = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes"));
    let mut id: String = (0..PC_ID_LEN - 1)
        .map(|i| ALPHABET[(number >> (59 - 5 * i)) as usize & 31] as char)
        .collect();
    id.extend(check_character(&id));
    id
}

/// Every ID this PC answers to, best first. A license is made for the first one:
/// the motherboard's own ID when the maker filled it in (it survives
/// reinstalling Windows), otherwise the ID Windows made when it was installed.
/// A license for EITHER is accepted, so a PC licensed on its Windows ID is not
/// locked when a BIOS update later fills in the motherboard's.
///
/// FROZEN: changing how an ID is worked out (here, `pc_id_from` or
/// `is_placeholder`) gives paid-up PCs a new ID and locks them on their next
/// update. `the_rules_for_a_pc_id_never_change` guards this.
fn pick_pc_ids(board: Option<[u8; 16]>, windows_id: Option<String>) -> Vec<String> {
    let board = board
        .filter(|u| !is_placeholder(u))
        .map(|u| pc_id_from("board", &u));
    let windows = windows_id
        .map(|g| g.trim().to_ascii_lowercase())
        .filter(|g| !g.is_empty())
        .map(|g| pc_id_from("windows", g.as_bytes()));
    board.into_iter().chain(windows).collect()
}

/// Cheap motherboards often ship with the same made-up ID on every board. Two
/// such PCs would share one license, so those IDs are not used.
fn is_placeholder(uuid: &[u8; 16]) -> bool {
    // 03000200-0400-0500-0006-000700080009, the most common one, as stored.
    const COMMON: [u8; 16] = [0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0, 9];
    // The same one from a maker that stored it the other way round.
    const COMMON_SWAPPED: [u8; 16] = [3, 0, 2, 0, 4, 0, 5, 0, 0, 6, 0, 7, 0, 8, 0, 9];
    // 12345678-1234-5678-90AB-CDDEEFAABBCC, both ways round.
    const COUNTING: [u8; 16] = [
        0x78, 0x56, 0x34, 0x12, 0x34, 0x12, 0x78, 0x56, 0x90, 0xAB, 0xCD, 0xDE, 0xEF, 0xAA, 0xBB,
        0xCC,
    ];
    const COUNTING_SWAPPED: [u8; 16] = [
        0x12, 0x34, 0x56, 0x78, 0x12, 0x34, 0x56, 0x78, 0x90, 0xAB, 0xCD, 0xDE, 0xEF, 0xAA, 0xBB,
        0xCC,
    ];
    uuid.iter().all(|b| *b == uuid[0])
        || [COMMON, COMMON_SWAPPED, COUNTING, COUNTING_SWAPPED].contains(uuid)
}

/// Find the PC's ID inside the motherboard's own description of itself
/// (SMBIOS): a list of records, where record type 1 is "System" and its ID is
/// 16 bytes starting at byte 8. Each record is followed by its texts and ends
/// with two zero bytes.
#[cfg_attr(not(windows), allow(dead_code))]
fn board_uuid(firmware: &[u8]) -> Option<[u8; 16]> {
    let mut rest = firmware.get(8..)?; // Windows puts 8 bytes of its own first
    loop {
        let (kind, len) = (*rest.first()?, *rest.get(1)? as usize);
        if len < 4 || kind == 127 {
            return None; // damaged, or the end-of-list record
        }
        if kind == 1 {
            return if len >= 24 {
                rest.get(8..24)?.try_into().ok()
            } else {
                None
            };
        }
        let texts = rest.get(len..)?;
        let end = texts.windows(2).position(|w| w == [0, 0])?;
        rest = texts.get(end + 2..)?;
    }
}

#[cfg(windows)]
fn this_pc_ids() -> Vec<String> {
    // Asked a few times: one failed read would look like a different PC.
    let firmware = (0..5).find_map(|n| {
        if n > 0 {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        read_firmware()
    });
    pick_pc_ids(
        firmware.as_deref().and_then(board_uuid),
        windows_machine_guid(),
    )
}

#[cfg(not(windows))]
fn this_pc_ids() -> Vec<String> {
    pick_pc_ids(None, None)
}

#[cfg(windows)]
fn read_firmware() -> Option<Vec<u8>> {
    use windows::Win32::System::SystemInformation::{
        GetSystemFirmwareTable, FIRMWARE_TABLE_PROVIDER,
    };
    let smbios = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));
    // SAFETY: asked first with no buffer for the size, then with a buffer of
    // exactly that size, whose length the call is given.
    unsafe {
        let size = GetSystemFirmwareTable(smbios, 0, None) as usize;
        if size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size];
        let got = GetSystemFirmwareTable(smbios, 0, Some(&mut buffer)) as usize;
        (got > 0 && got <= size).then(|| {
            buffer.truncate(got);
            buffer
        })
    }
}

#[cfg(windows)]
fn windows_machine_guid() -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
    };
    let mut buffer = [0u16; 128];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: `size` is the buffer's true size in bytes, and the call never
    // writes more than that.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Cryptography"),
            w!("MachineGuid"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if result.is_err() {
        return None;
    }
    let text = String::from_utf16_lossy(&buffer[..(size as usize / 2).min(buffer.len())]);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A pretend secret code and its public key, worked out by
    // scripts/make-secret-codes.mjs. If that tool and the app ever stop
    // agreeing, or the rules here change, these tests fail.
    const TEST_CODE: &str = "TESTC-0DE23-45678-9ABCS";
    const TEST_KEY: &str = "0009856b9faeaa239925212ef70e70e745162f506b0165652118766bca4a7376";
    const OTHER_KEY: &str = "ea4a6c63e29c520abef5507b132ec5f9954776aebebe7b92421eea691446d22c";
    /// The pretend code is the second one in this pretend list.
    const KEYS: [&str; 2] = [OTHER_KEY, TEST_KEY];
    const DAY: &str = "2026-12-15";

    /// The test PC, and one that is not it.
    fn here() -> Vec<String> {
        vec!["K7QF2M9X4TBK".into()]
    }
    fn elsewhere() -> Vec<String> {
        vec!["7BXZT3QAQPGQ".into()]
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("storepos-license-{}", crate::util::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    fn license_here() -> String {
        make_license(TEST_CODE, &here()[0], &KEYS, DAY).unwrap()
    }

    /// If this fails, do NOT change the expected key: the owner's 10 codes
    /// would all stop working. Put the rule back instead.
    #[test]
    fn the_rules_for_a_secret_code_never_change() {
        let key = key_from_code(&clean(TEST_CODE)).verifying_key();
        assert_eq!(Some(key), public_key(TEST_KEY));
    }

    #[test]
    fn a_secret_code_makes_a_license_that_works_on_this_pc() {
        assert_eq!(
            check_license(&license_here(), &here(), &KEYS),
            Ok(License {
                code_number: 2,
                unlocked_on: DAY.into()
            })
        );
    }

    #[test]
    fn the_same_code_unlocks_another_pc_too_but_the_license_does_not() {
        let there = make_license(TEST_CODE, &elsewhere()[0], &KEYS, DAY).unwrap();
        assert!(check_license(&there, &elsewhere(), &KEYS).is_ok());
        assert_eq!(
            check_license(&there, &here(), &KEYS),
            Err(OTHER_PC.to_string())
        );
        assert_eq!(
            check_license(&license_here(), &elsewhere(), &KEYS),
            Err(OTHER_PC.to_string())
        );
    }

    #[test]
    fn the_secret_code_is_never_written_to_the_pc() {
        let file = temp_file("license.txt");
        enter(TEST_CODE, &here(), &KEYS, DAY, &file).unwrap();
        let secret = clean(TEST_CODE);
        for f in std::fs::read_dir(file.parent().unwrap()).unwrap() {
            let saved = std::fs::read_to_string(f.unwrap().path()).unwrap();
            assert!(!saved.contains(&secret) && !saved.contains(TEST_CODE));
            let inside = from_base32(&clean(&saved)).unwrap();
            assert!(!String::from_utf8_lossy(&inside).contains(&secret));
        }
        // A license is not itself a code: it cannot be typed on another PC.
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(make_license(&saved, &elsewhere()[0], &KEYS, DAY).is_err());
    }

    #[test]
    fn small_letters_spaces_dashes_and_look_alikes_do_not_matter() {
        for typed in [
            "testc0de23456789abcs",
            " TESTC 0DE23 45678 9ABCS ",
            "TESTC-ODE23-45678-9ABCS",
        ] {
            assert!(
                make_license(typed, &here()[0], &KEYS, DAY).is_ok(),
                "{typed}"
            );
        }
    }

    #[test]
    fn every_single_typing_mistake_is_caught_and_said_so() {
        let good = clean(TEST_CODE);
        for at in 0..good.len() {
            for other in ALPHABET {
                let mut typed = good.as_bytes().to_vec();
                if typed[at] == *other {
                    continue;
                }
                typed[at] = *other;
                let typed = String::from_utf8(typed).unwrap();
                assert_eq!(
                    make_license(&typed, &here()[0], &KEYS, DAY),
                    Err(MISTYPED.to_string()),
                    "{typed}"
                );
            }
        }
    }

    #[test]
    fn a_well_formed_code_that_is_not_on_the_list_is_refused() {
        assert_eq!(
            make_license(TEST_CODE, &here()[0], &[OTHER_KEY], DAY),
            Err(WRONG_CODE.to_string())
        );
        // The real app must not accept the pretend code.
        assert_eq!(
            make_license(TEST_CODE, &here()[0], &CODE_KEYS, DAY),
            Err(WRONG_CODE.to_string())
        );
        assert_eq!(
            check_license(&license_here(), &here(), &CODE_KEYS),
            Err(BAD_LICENSE.to_string())
        );
    }

    #[test]
    fn rubbish_is_refused_and_never_crashes() {
        for bad in [
            "",
            " ",
            "hello",
            "U",
            "ñ₱",
            &"0".repeat(5000),
            &"U".repeat(20),
        ] {
            assert!(make_license(bad, &here()[0], &KEYS, DAY).is_err(), "{bad}");
            assert!(check_license(bad, &here(), &KEYS).is_err(), "{bad}");
        }
        assert_eq!(
            make_license(" - ", &here()[0], &KEYS, DAY),
            Err(NO_CODE.to_string())
        );
    }

    #[test]
    fn changing_any_character_of_a_saved_license_breaks_it() {
        let good = license_here();
        for at in 0..good.len() {
            let mut changed = good.as_bytes().to_vec();
            changed[at] = if changed[at] == b'5' { b'6' } else { b'5' };
            let changed = String::from_utf8(changed).unwrap();
            // The very last character carries a few unused bits; those may
            // differ without changing a single byte of the license.
            if from_base32(&changed) == from_base32(&good) {
                continue;
            }
            assert!(
                check_license(&changed, &here(), &KEYS).is_err(),
                "character {at}"
            );
        }
        assert!(check_license(&good[..good.len() - 2], &here(), &KEYS).is_err());
    }

    #[test]
    fn the_ten_keys_inside_the_app_are_real_and_all_different() {
        for (i, k) in CODE_KEYS.iter().enumerate() {
            assert!(public_key(k).is_some(), "key {}", i + 1);
            assert!(!CODE_KEYS[..i].contains(k), "key {} is there twice", i + 1);
        }
        assert!(public_key("xyz").is_none());
    }

    #[test]
    fn base32_comes_back_the_same() {
        for n in 0..70u8 {
            let bytes: Vec<u8> = (0..n).map(|b| b.wrapping_mul(37) ^ n).collect();
            assert_eq!(from_base32(&to_base32(&bytes)), Some(bytes));
        }
    }

    #[test]
    fn a_new_pc_is_locked_with_nothing_to_complain_about() {
        let s = status_from_file(&temp_file("license.txt"), &here(), &KEYS);
        assert!(!s.unlocked && s.required);
        assert_eq!(s.problem, None);
    }

    #[test]
    fn an_unlocked_pc_is_still_unlocked_the_next_time_the_app_opens() {
        let file = temp_file("license.txt");
        assert!(
            enter(TEST_CODE, &here(), &KEYS, DAY, &file)
                .unwrap()
                .unlocked
        );
        let reopened = status_from_file(&file, &here(), &KEYS);
        assert!(reopened.unlocked);
        assert_eq!(reopened.code_number, Some(2));
        assert!(!file.with_extension("tmp").exists());
    }

    #[test]
    fn a_license_file_copied_to_another_pc_does_not_unlock_it() {
        let file = temp_file("license.txt");
        enter(TEST_CODE, &here(), &KEYS, DAY, &file).unwrap();
        let s = status_from_file(&file, &elsewhere(), &KEYS);
        assert!(!s.unlocked);
        assert_eq!(s.problem.as_deref(), Some(OTHER_PC));
    }

    /// 0.9.1 saved a different kind of license. It is not accepted, but the
    /// screen must ask for a code rather than blame another computer.
    #[test]
    fn a_license_from_0_9_1_just_asks_for_the_code_again() {
        let file = temp_file("license.txt");
        std::fs::write(&file, "21E3XPG9QH32A0SQ6P4DG5AX1G8EANE2D01BJVYZCM4HRRYQD6PW1NBFP5CP3GZKPB7MYKQAKN9VAKMN0YV6908NSQ1D0A3G4MQJC29HFH5KEMA6696KJP1MAH14PZ1J60S3CB9H68PK2DBW85P6JVK74176KGXHC4G56X3FE9JG").unwrap();
        let s = status_from_file(&file, &here(), &[OTHER_KEY]);
        assert_eq!(s.problem.as_deref(), Some(BAD_LICENSE));
        assert!(
            enter(TEST_CODE, &here(), &KEYS, DAY, &file)
                .unwrap()
                .unlocked
        );
    }

    #[test]
    fn unlocking_once_opens_both_the_real_shop_and_the_test_shop() {
        let (mine, other) = (temp_file("license.txt"), temp_file("license.txt"));
        let both = [mine.clone(), other.clone()];
        let status = |ids: &[String]| status_from_files(&both, ids, &KEYS);

        let s = status(&here());
        assert!(!s.unlocked && s.problem.is_none(), "nothing saved: locked");

        enter(TEST_CODE, &here(), &KEYS, DAY, &other).unwrap();
        assert!(status(&here()).unlocked, "the other shop's license counts");
        let s = status(&elsewhere());
        assert!(!s.unlocked);
        assert_eq!(s.problem.as_deref(), Some(OTHER_PC), "both copied: refused");

        // A bad file in one place never hides a good one in the other.
        std::fs::write(&mine, "hello").unwrap();
        assert!(status(&here()).unlocked);
        std::fs::remove_file(&other).unwrap();
        assert!(!status(&here()).unlocked);
    }

    #[cfg(windows)]
    #[test]
    fn every_windows_pc_needs_a_code() {
        assert!(code_required());
    }

    #[test]
    fn a_wrong_code_saves_nothing() {
        let file = temp_file("license.txt");
        assert!(enter("hello", &here(), &KEYS, DAY, &file).is_err());
        assert!(enter(TEST_CODE, &here(), &[OTHER_KEY], DAY, &file).is_err());
        assert!(!file.exists());
    }

    #[test]
    fn a_right_code_that_cannot_be_saved_does_not_unlock() {
        // The "folder" is really a file, so nothing can be written inside it.
        let blocker = temp_file("not-a-folder");
        std::fs::write(&blocker, "x").unwrap();
        let problem =
            enter(TEST_CODE, &here(), &KEYS, DAY, &blocker.join("license.txt")).unwrap_err();
        assert!(
            !problem.contains(&clean(TEST_CODE)),
            "never repeat the code"
        );
    }

    #[test]
    fn a_pc_whose_id_cannot_be_read_is_locked_with_a_reason() {
        let file = temp_file("license.txt");
        let s = status_from_file(&file, &[], &KEYS);
        assert!(!s.unlocked);
        assert_eq!(s.problem.as_deref(), Some(NO_PC_ID));
        assert!(enter(TEST_CODE, &[], &KEYS, DAY, &file).is_err());
    }

    #[test]
    fn while_locked_only_the_license_screens_own_commands_run() {
        for open in OPEN_WHILE_LOCKED {
            assert!(may_run(open, false), "{open}");
        }
        for shut in [
            "login",
            "checkout",
            "first_run_setup",
            "cloud_join_store",
            "restore_backup",
            "setup_status",
            "a_command_added_next_year",
        ] {
            assert!(!may_run(shut, false), "{shut} must be locked");
            assert!(may_run(shut, true), "{shut} must work once unlocked");
        }
    }

    // ---- The PC's ID --------------------------------------------------------

    const BOARD: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

    /// A made-up motherboard description: a BIOS record with two texts, then
    /// the System record.
    fn firmware(system_uuid: [u8; 16]) -> Vec<u8> {
        let mut f = vec![0u8; 8];
        f.extend([0, 6, 0, 0, 9, 9]);
        f.extend(b"Maker\0Version\0\0");
        f.extend([1, 27, 1, 0, 1, 2, 3, 4]);
        f.extend(system_uuid);
        f.extend([6, 5, 6]);
        f.extend(b"Maker\0\0");
        f.extend([127, 4, 2, 0, 0, 0]);
        f
    }

    #[test]
    fn the_motherboard_id_is_found_and_damaged_descriptions_never_crash() {
        let whole = firmware(BOARD);
        assert_eq!(board_uuid(&whole), Some(BOARD));
        for cut in 0..whole.len() {
            let _ = board_uuid(&whole[..cut]);
        }
        assert_eq!(board_uuid(&[0; 64]), None);
        assert_eq!(board_uuid(&[255; 64]), None);
    }

    #[test]
    fn a_made_up_motherboard_id_is_not_trusted_and_windows_id_is_used() {
        let windows = || Some("ABCD-1234".to_string());
        let from_windows = pick_pc_ids(None, windows());
        assert_eq!(from_windows.len(), 1);
        for fake in [
            [0u8; 16],
            [255; 16],
            [0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0, 9],
        ] {
            assert_eq!(pick_pc_ids(Some(fake), windows()), from_windows);
        }
        assert!(pick_pc_ids(None, None).is_empty());
        assert!(pick_pc_ids(None, Some("  ".into())).is_empty());
    }

    #[test]
    fn reinstalling_windows_or_updating_the_bios_does_not_lock_a_paid_pc() {
        let before = pick_pc_ids(Some(BOARD), Some("old-windows".into()));
        let reinstalled = pick_pc_ids(Some(BOARD), Some("new-windows".into()));
        assert_eq!(before[0], reinstalled[0], "the motherboard's ID stays");

        let licensed_on_windows_id = pick_pc_ids(None, Some("old-windows".into()));
        assert!(
            before.contains(&licensed_on_windows_id[0]),
            "a BIOS update that fills in the motherboard's ID keeps the old one too"
        );
        // And a license for the second ID really is accepted.
        let ids = [elsewhere(), here()].concat();
        assert!(check_license(&license_here(), &ids, &KEYS).is_ok());
    }

    /// If this fails, do NOT change the expected IDs: every paid-up PC would be
    /// locked by the next update. Put the rule back instead.
    #[test]
    fn the_rules_for_a_pc_id_never_change() {
        assert_eq!(
            pick_pc_ids(
                Some(BOARD),
                Some("0A1B2C3D-0000-1111-2222-333344445555".into())
            ),
            ["7BXZT3QAQPGQ", "M9WQMQFJVCXE"]
        );
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_has_an_id_and_it_stays_the_same() {
        let ids = this_pc_ids();
        assert!(!ids.is_empty());
        assert!(ids.iter().all(|id| id.len() == PC_ID_LEN));
        assert_eq!(this_pc_ids(), ids);
    }
}
