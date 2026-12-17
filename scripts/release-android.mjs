// Build a release of Store POS for the Android tablet (Step 7). Only run when
// the owner asks. The PC's installer is built separately (npm run release).
//
// There is no in-app updater (owner's decision, 2026-12-12): the .apk is
// installed by hand on each tablet. See docs/release-checklist.md ("Tablet releases").
//
//   npm run release:android      version from src-tauri/Cargo.toml;
//                                needs release-notes/<version>.txt
//
// Output, in release/android/<version>/:
//   StorePOS-<version>.apk   the app
//   WHAT-CHANGED.txt         the plain list of changes
//
// One key, from %USERPROFILE%\StorePOS-keys (never the project): Android's own
// signing key, storepos-android.jks (T7-13). Android has no "unsigned" option,
// and installs a new version over the old one only if both carry this same key.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// The public ID of the tablet signing key (docs/release-checklist.md, T7-13).
const ANDROID_CERT_SHA256 = "0bbf2a7d67d8a395cea94b964792f092229224ca4e376357e9f5492afaeca0b4";

function fail(msg) {
  console.error(`\nTablet release stopped: ${msg}\n`);
  process.exit(1);
}

// ---- Key -------------------------------------------------------------------------
const keyDir = path.join(os.homedir(), "StorePOS-keys");
if (!fs.existsSync(path.join(keyDir, "storepos-android.properties")) || !fs.existsSync(path.join(keyDir, "storepos-android.jks"))) {
  fail(`the tablet signing key was not found in ${keyDir}. Copy the StorePOS-keys folder back from its backup (docs/release-checklist.md).`);
}

// ---- Version -----------------------------------------------------------------------
const version = fs
  .readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8")
  .match(/^version\s*=\s*"([^"]+)"/m)?.[1];
if (!version) fail("could not read the version from src-tauri/Cargo.toml.");

const env = { ...process.env, STOREPOS_ANDROID_VERSION: version };
delete env.STOREPOS_ANDROID_TEST;

const outRoot = path.join(root, "release", "android");
// Never two builds under one number, never below one already released: Android
// refuses an update that is not numbered higher than what the tablet has.
const key = (v) => v.split(".").map(Number);
const atLeast = (a, b) => {
  const [x, y] = [key(a), key(b)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i];
  return true;
};
const released = fs.existsSync(outRoot)
  ? fs.readdirSync(outRoot).filter((v) => /^\d+\.\d+\.\d+$/.test(v) && fs.existsSync(path.join(outRoot, v, `StorePOS-${v}.apk`)))
  : [];
const clash = released.find((v) => atLeast(v, version));
if (clash) {
  fail(
    clash === version
      ? `tablet version ${version} has already been released. Raise the version in src-tauri/Cargo.toml first.`
      : `tablet version ${clash} is already released, which is newer than ${version}. Raise the version above ${clash}.`
  );
}
const notesFile = path.join(root, "release-notes", `${version}.txt`);
const notes = fs.existsSync(notesFile) ? fs.readFileSync(notesFile, "utf8").trim() : "";
if (!notes) fail(`write the list of changes for ${version} in ${notesFile} first (one plain line per change).`);

// ---- Build -----------------------------------------------------------------------
// Real tablets are ARM (64-bit, and 32-bit for older ones).
const targets = ["aarch64", "armv7"];
const tauriArgs = ["android", "build", "--apk", "-t", ...targets, "--config", JSON.stringify({ version })];
console.log(`\nBuilding Store POS ${version} for ${targets.join(" + ")}…\n`);
const tauriJs = path.join(root, "node_modules", "@tauri-apps", "cli", "tauri.js");
const built = spawnSync(process.execPath, [tauriJs, ...tauriArgs], { cwd: root, env, stdio: "inherit" });
if (built.status !== 0) fail("the build did not finish (see the messages above).");

const apkBuilt = path.join(root, "src-tauri", "gen", "android", "app", "build", "outputs", "apk", "universal", "release", "app-universal-release.apk");
if (!fs.existsSync(apkBuilt)) fail(`expected ${apkBuilt} after the build.`);

// ---- Check it, with Android's own tools ---------------------------------------------
const sdk = process.env.ANDROID_HOME || path.join(process.env.LOCALAPPDATA ?? "", "Android", "Sdk");
const toolsDir = path.join(sdk, "build-tools");
const newestTools = fs.existsSync(toolsDir)
  ? fs.readdirSync(toolsDir).sort((a, b) => a.localeCompare(b, undefined, { numeric: true })).pop()
  : null;
if (!newestTools) fail(`Android's build tools were not found in ${toolsDir}.`);
const tool = (name) => path.join(toolsDir, newestTools, name);
// A .bat must go through cmd.exe, with every part quoted: the SDK lives under the
// user's folder, whose name can contain spaces.
const run = (cmd, a) =>
  cmd.endsWith(".bat")
    ? spawnSync("cmd.exe", ["/d", "/s", "/c", `"${[cmd, ...a].map((x) => `"${x}"`).join(" ")}"`], {
        encoding: "utf8",
        windowsVerbatimArguments: true,
      })
    : spawnSync(cmd, a, { encoding: "utf8" });

const signers = run(tool("apksigner.bat"), ["verify", "--print-certs", apkBuilt]);
const cert = (signers.stdout ?? "").match(/certificate SHA-256 digest: ([0-9a-f]+)/)?.[1];
if (signers.status !== 0 || cert !== ANDROID_CERT_SHA256) {
  fail(`the app is not signed with the tablet key (found ${cert ?? "no signature"}). Tablets would refuse it.`);
}
const badging = run(tool("aapt2.exe"), ["dump", "badging", apkBuilt]).stdout ?? "";
if (!badging.includes("name='com.storepos.app'") || !badging.includes(`versionName='${version}'`)) {
  fail(`the app does not say it is com.storepos.app version ${version}:\n${badging.split("\n")[0]}`);
}

// ---- Collect -------------------------------------------------------------------------
const outDir = path.join(outRoot, version);
fs.mkdirSync(outDir, { recursive: true });
fs.copyFileSync(apkBuilt, path.join(outDir, `StorePOS-${version}.apk`));
fs.writeFileSync(path.join(outDir, "WHAT-CHANGED.txt"), `Store POS ${version} (tablet)\r\n\r\n${notes.replace(/\r?\n/g, "\r\n")}\r\n`);

console.log(`\nDone. Store POS ${version} for the tablet is in:\n  ${outDir}`);
console.log("Signed with the tablet key (checked). Install it on each tablet by hand: docs/release-checklist.md.\n");
