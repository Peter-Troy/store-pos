// Makes the owner's 10 secret license codes. Already done (2026-12-15); run it
// again only to replace ALL of them, after moving the old file away, and then
// put the new lines into src-tauri/src/license.rs. Guide: docs/license-codes.md.
//
//   node scripts/make-secret-codes.mjs
//
// The codes go ONLY into %USERPROFILE%\StorePOS-keys\secret-codes.txt. They
// are never shown here, and the app holds only public keys worked out from
// them, which can check a code but not reveal one.

import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

// Same letters and the same rules as src-tauri/src/license.rs; a test there
// checks that the two agree.
const ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const HOW_MANY = 10;

/** 19 random characters and a last one worked out from them, so the app can
 *  tell a typing mistake from a wrong code. */
function newCode() {
  const first = Array.from({ length: 19 }, () => crypto.randomInt(32));
  const check = first.reduce((sum, v, i) => sum + v * (2 * i + 1), 0) % 32;
  return [...first, check].map((v) => ALPHABET[v]).join("");
}

/** The public key the app uses to recognise this code. */
export function publicKeyFor(code) {
  const seed = crypto.createHash("sha256").update(`storepos-secret-code-v1|${code}`).digest();
  const der = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]);
  const key = crypto.createPrivateKey({ key: der, format: "der", type: "pkcs8" });
  return Buffer.from(crypto.createPublicKey(key).export({ format: "jwk" }).x, "base64url").toString("hex");
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const dir = process.env.STOREPOS_KEY_DIR || path.join(os.homedir(), "StorePOS-keys");
  const file = path.join(dir, "secret-codes.txt");
  if (fs.existsSync(file)) {
    console.error(`\nStopped: ${file} already exists. Nothing was changed.\n`);
    process.exit(1);
  }
  const codes = Array.from({ length: HOW_MANY }, newCode);
  const lines = codes.map((c, i) => `${String(i + 1).padStart(2)}.   ${c.match(/.{5}/g).join("-")}`);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(
    file,
    [
      "STORE POS - MY 10 SECRET LICENSE CODES",
      "",
      "KEEP THIS PRIVATE. Anyone who has one of these codes can use Store POS for free.",
      "Print this page or write the codes down, and keep them at home.",
      "Type the code yourself on each PC. Never send one by chat.",
      "",
      "Any one of them unlocks any PC. Small letters and missing dashes are fine.",
      "",
      ...lines,
      "",
    ].join("\r\n"),
    { flag: "wx" }
  );
  console.log(`${HOW_MANY} codes saved in ${file}\n\nPublic keys for license.rs (not secret):`);
  for (const c of codes) console.log(`    "${publicKeyFor(c)}",`);
}
