// Build a release of Store POS: one Windows installer, installed BY HAND on
// each PC (USB stick or AnyDesk). Only run when the owner asks for a new version.
//
// There is no automatic updater and no signing key (owner's decision,
// 2026-12-12). See docs/release-checklist.md for how to install it on a PC.
//
//   npm run release      version from src-tauri/Cargo.toml;
//                        needs release-notes/<version>.txt
//
// Output, in release/<version>/:
//   StorePOS-<version>-setup.exe   the installer: double-click it on each PC
//   WHAT-CHANGED.txt               the plain list of changes, to read before installing

import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function fail(msg) {
  console.error(`\nRelease stopped: ${msg}\n`);
  process.exit(1);
}

// ---- Version ---------------------------------------------------------------------
const version = fs
  .readFileSync(path.join(root, "src-tauri", "Cargo.toml"), "utf8")
  .match(/^version\s*=\s*"([^"]+)"/m)?.[1];
if (!version) fail("could not read the version from src-tauri/Cargo.toml.");

// The version must have been raised: never two different builds under one
// number (nobody could tell from Settings which one a PC has), and never a
// number below one already released.
const relDir = path.join(root, "release");
const vkey = (v) => v.split(".").map(Number);
const atLeast = (a, b) => {
  const [x, y] = [vkey(a), vkey(b)];
  for (let i = 0; i < 3; i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return true;
};
const released = fs.existsSync(relDir)
  ? fs
      .readdirSync(relDir)
      .filter((v) => /^\d+\.\d+\.\d+$/.test(v))
      .filter((v) => fs.existsSync(path.join(relDir, v, `StorePOS-${v}-setup.exe`)))
  : [];
const clash = released.find((v) => atLeast(v, version));
if (clash) {
  fail(
    clash === version
      ? `version ${version} has already been released. Raise the version in src-tauri/Cargo.toml first.`
      : `version ${clash} has already been released, which is newer than ${version}. Raise the version in src-tauri/Cargo.toml above ${clash}.`
  );
}

// The plain-language list of changes, one file per version, so last
// release's list can never ship again.
const notesFile = path.join(root, "release-notes", `${version}.txt`);
const notes = fs.existsSync(notesFile) ? fs.readFileSync(notesFile, "utf8").trim() : "";
if (!notes) fail(`write the list of changes for ${version} in release-notes/${version}.txt first (one plain line per change).`);

// ---- Build -----------------------------------------------------------------------
console.log(`\nBuilding Store POS ${version}…\n`);
const built = spawnSync(process.execPath, [path.join(root, "node_modules", "@tauri-apps", "cli", "tauri.js"), "build"], {
  cwd: root,
  stdio: "inherit",
});
if (built.status !== 0) fail("the build did not finish (see the messages above).");

// ---- Collect the installer ---------------------------------------------------------
const exe = path.join(root, "src-tauri", "target", "release", "bundle", "nsis", `Store POS_${version}_x64-setup.exe`);
if (!fs.existsSync(exe)) fail(`expected ${exe} after the build.`);

const outDir = path.join(relDir, version);
fs.mkdirSync(outDir, { recursive: true });
const fileName = `StorePOS-${version}-setup.exe`;
fs.copyFileSync(exe, path.join(outDir, fileName));
// The installer's fingerprint. The installer is not signed, so this is how
// to check on a store PC that the file arrived whole and is the one built
// here (docs/release-checklist.md, "Check the file").
const sha256 = crypto.createHash("sha256").update(fs.readFileSync(path.join(outDir, fileName))).digest("hex").toUpperCase();
fs.writeFileSync(
  path.join(outDir, "WHAT-CHANGED.txt"),
  `Store POS ${version}\r\n\r\n${notes.replace(/\r?\n/g, "\r\n")}\r\n\r\n` +
    `Installer fingerprint (SHA-256) of ${fileName}:\r\n${sha256}\r\n`
);

console.log(`\nDone. Store POS ${version} is in:\n  ${outDir}\n`);
console.log(`Installer fingerprint (SHA-256): ${sha256}`);
console.log("Install it on each PC by hand (USB stick or AnyDesk), when nothing is on the till.");
console.log("Steps: docs/release-checklist.md");
