// One-time setup, shown on a PC where no admin has a PIN yet.
//
// Three things happen here: the store gets its real name (it prints on every
// receipt), this PC gets its name and receipt prefix, and the owner's admin
// account is created. After this the app always starts at the login screen.

import { useEffect, useState } from "react";
import BackupPreview from "../components/BackupPreview";
import { cloudFindStores, cloudJoinStore, firstRunSetup, listBackups, pickBackupFile, restoreBackup, setupStatus } from "../api";
import { BackupFile, CloudStore, Session, SyncEnv } from "../types";
import { useToast } from "../components/ui";
import { NewPinFields, newPinProblem } from "../components/NewPinFields";
import { PER_PAGE, Pager, usePaged } from "../components/Pager";
import { TestShopPanel } from "../components/TestMode";
import { useTestMode } from "../testMode";
import { deviceWord, isTablet } from "../platform";

export default function FirstRunScreen({ onDone }: { onDone: (s: Session) => void }) {
  const toast = useToast();
  const testMode = useTestMode();
  const [storeName, setStoreName] = useState("");
  const [deviceName, setDeviceName] = useState("Counter 1");
  const [receiptPrefix, setReceiptPrefix] = useState("PC1");
  const [displayName, setDisplayName] = useState("");
  const [username, setUsername] = useState("");
  const [pin, setPin] = useState("");
  const [pin2, setPin2] = useState("");
  const [busy, setBusy] = useState(false);

  // Carry over whatever the PC already had, so re-running setup is not a reset.
  useEffect(() => {
    setupStatus().then((s) => {
      if (s.store_name && s.store_name !== "My Store") setStoreName(s.store_name);
      setDeviceName(s.device_name);
      setReceiptPrefix(s.receipt_prefix);
    });
  }, []);

  const ready =
    storeName.trim() && displayName.trim() && username.trim() &&
    newPinProblem(pin, pin2) === null && !busy;

  const submit = async () => {
    if (!ready) return;
    setBusy(true);
    try {
      const session = await firstRunSetup({
        storeName: storeName.trim(),
        deviceName: deviceName.trim(),
        receiptPrefix: receiptPrefix.trim(),
        displayName: displayName.trim(),
        username: username.trim(),
        pin,
      });
      onDone(session);
    } catch (e) {
      toast(String(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const [mode, setMode] = useState<"new" | "join" | "restore">("new");

  const modeTabs = (
    <div className="setup-modes">
      <button className={mode === "new" ? "tab active" : "tab"} onClick={() => setMode("new")}>
        New store
      </button>
      {/* The test shop never connects to the cloud, so there is nothing to join. */}
      {!testMode && (
        <button className={mode === "join" ? "tab active" : "tab"} onClick={() => setMode("join")}>
          Join a store that already uses Store POS
        </button>
      )}
      <button className={mode === "restore" ? "tab active" : "tab"} onClick={() => setMode("restore")}>
        Restore from a backup file
      </button>
    </div>
  );

  if (mode !== "new") {
    return (
      <div className="login-screen">
        <div className="login-card setup-card">
          <h1>Set up this {deviceWord()}</h1>
          {modeTabs}
          {mode === "join" ? <JoinStore /> : <RestoreFromFile onJoinInstead={() => setMode("join")} />}
        </div>
      </div>
    );
  }

  return (
    <div className="login-screen">
      <div className="login-card setup-card">
        <h1>Set up this {deviceWord()}</h1>
        {/* Quickest way in: a ready-made practice shop. Or set it up by hand below. */}
        {testMode && <TestShopPanel actorId={null} />}
        {modeTabs}
        <p className="muted">
          This happens once. You can change any of it later in Settings.
        </p>

        <h3>Your store</h3>
        <label className="field">
          Store name (printed on every receipt)
          <input
            value={storeName}
            onChange={(e) => setStoreName(e.target.value)}
            placeholder="e.g. Aling Nena Store"
            autoFocus
          />
        </label>

        <h3>This {deviceWord()}</h3>
        <div className="field-row">
          <label className="field">
            What to call this {deviceWord()}
            <input value={deviceName} onChange={(e) => setDeviceName(e.target.value)} />
          </label>
          <label className="field">
            Receipt prefix
            <input
              value={receiptPrefix}
              onChange={(e) => setReceiptPrefix(e.target.value.toUpperCase())}
              maxLength={6}
            />
          </label>
        </div>
        <p className="muted">
          Receipts from this {deviceWord()} will be numbered {receiptPrefix || "PC1"}-000001,
          {" "}{receiptPrefix || "PC1"}-000002, and so on. Every PC needs a different
          prefix so two receipts can never share a number.
        </p>

        <h3>Your admin account</h3>
        <div className="field-row">
          <label className="field">
            Your name
            <input
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
              placeholder="e.g. Nena"
            />
          </label>
          <label className="field">
            Username (for logging in)
            <input
              value={username}
              onChange={(e) => setUsername(e.target.value.toLowerCase())}
              placeholder="e.g. nena"
            />
          </label>
        </div>
        <NewPinFields pin={pin} pin2={pin2} onPin={setPin} onPin2={setPin2} />

        <p className="alert-row alert-warn">
          Keep this PIN safe. It is what protects voids, prices and staff accounts.
          If you forget it and no other admin exists on this {deviceWord()}, the only way back
          in is restoring from a backup.
        </p>

        <div className="modal-actions">
          <button className="btn btn-primary btn-big" disabled={!ready} onClick={submit}>
            {busy ? "Setting up…" : "Finish setup and start"}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * A second (third, …) PC joining the store. It downloads the store's staff,
 * items and history from the cloud; staff then log in with their usual PINs.
 */
function JoinStore() {
  const toast = useToast();
  const [env, setEnv] = useState<SyncEnv>("test");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [stores, setStores] = useState<CloudStore[] | null>(null);
  const [storeId, setStoreId] = useState("");
  const [deviceName, setDeviceName] = useState("Counter 2");
  const [prefix, setPrefix] = useState("PC2");
  const [busy, setBusy] = useState(false);

  const store = stores?.find((s) => s.id === storeId);

  return (
    <>
      <p className="muted">
        For a new {deviceWord()} in a store whose first PC is already set up and signed in to the cloud. You need
        internet for this step only; after that this {deviceWord()} sells offline like any other.
      </p>
      {!stores && (
        <>
          <label className="field">
            Cloud project
            <select value={env} onChange={(e) => setEnv(e.target.value as SyncEnv)}>
              <option value="test">Test</option>
              <option value="live">Live</option>
            </select>
          </label>
          <div className="field-row">
            <label className="field">
              Cloud email
              <input value={email} onChange={(e) => setEmail(e.target.value)} autoFocus autoComplete="off" />
            </label>
            <label className="field">
              Cloud password
              <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} />
            </label>
          </div>
          <div className="modal-actions">
            <button
              className="btn btn-primary btn-big"
              disabled={busy || !email.trim() || !password}
              onClick={async () => {
                setBusy(true);
                try {
                  const found = await cloudFindStores(env, email, password);
                  setStores(found);
                  setStoreId(found[0].id);
                  setPassword("");
                } catch (e) {
                  toast(String(e), "error");
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "Checking…" : "Find my store"}
            </button>
          </div>
        </>
      )}

      {stores && (
        <>
          <label className="field">
            Store
            <select value={storeId} onChange={(e) => setStoreId(e.target.value)}>
              {stores.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
            </select>
          </label>
          <div className="field-row">
            <label className="field">
              What to call this {deviceWord()}
              <input value={deviceName} onChange={(e) => setDeviceName(e.target.value)} />
            </label>
            <label className="field">
              Receipt prefix (different from every other PC)
              <input value={prefix} onChange={(e) => setPrefix(e.target.value.toUpperCase())} maxLength={6} />
            </label>
          </div>
          <div className="modal-actions">
            <button
              className="btn btn-primary btn-big"
              disabled={busy || !store || !deviceName.trim() || !prefix.trim()}
              onClick={async () => {
                if (!store) return;
                setBusy(true);
                try {
                  await cloudJoinStore({
                    env,
                    storeId: store.id,
                    storeName: store.name,
                    deviceName: deviceName.trim(),
                    receiptPrefix: prefix.trim(),
                  });
                  window.location.reload(); // now goes straight to the login screen
                } catch (e) {
                  toast(String(e), "error");
                  setBusy(false);
                }
              }}
            >
              {busy ? "Downloading the store…" : `Join ${store?.name ?? "store"}`}
            </button>
          </div>
        </>
      )}
    </>
  );
}

/**
 * Bring back a PC whose data was lost, from one of ITS OWN backup files.
 *
 * A backup file holds the whole of one PC's data, including which PC it is:
 * its name, its receipt prefix and its next receipt number. Restoring it here
 * makes THIS PC that PC. That is right when the old PC is gone. It is wrong
 * when the other PC is still selling, because both would then hand out the
 * same receipt numbers and show as one PC in "PCs in this store".
 *
 * So we ask before restoring, and send the second case to "Join a store",
 * which gives this PC its own name and its own receipt prefix.
 */
function RestoreFromFile({ onJoinInstead }: { onJoinInstead: () => void }) {
  const toast = useToast();
  const [files, setFiles] = useState<BackupFile[] | null>(null);
  // The folder can hold any number of copies, and this is the screen someone
  // reaches after losing their data — it must not hide any of them.
  const pagedFiles = usePaged(files ?? [], PER_PAGE.dialog, files?.length);
  const [busy, setBusy] = useState(false);
  /** The file that was picked, waiting on the "is this PC replacing it?" answer. */
  const [picked, setPicked] = useState<BackupFile | null>(null);
  /** They answered that the other PC still works: restoring is the wrong tool. */
  const [stillInUse, setStillInUse] = useState(false);
  /** The tablet: the name a file had where it was picked (T7-11), shown instead of our copy's name. */
  const [pickedLabel, setPickedLabel] = useState<string | null>(null);
  /** The picked file passed the engine's checks (F7-24); until then, no Yes. */
  const [pickedOk, setPickedOk] = useState(false);

  /** The tablet: Android's file picker. The chosen file joins the list below and goes
   *  straight to the usual question, exactly as if it had been tapped there. */
  const chooseFile = async () => {
    try {
      const p = await pickBackupFile(null);
      if (!p) return;
      setFiles(await listBackups());
      setPickedLabel(p.shown_name || null);
      setPicked({ file_name: p.file_name, size_kb: 0, modified_local: "" });
    } catch (e) {
      toast(String(e), "error");
    }
  };

  useEffect(() => {
    listBackups().then(setFiles).catch((e) => toast(String(e), "error"));
  }, [toast]);

  const restore = async (f: BackupFile) => {
    setBusy(true);
    try {
      await restoreBackup(null, f.file_name);
      window.location.reload();
    } catch (e) {
      toast(String(e), "error");
      setBusy(false);
    }
  };

  // ---- They told us the other PC is still in use ---------------------------
  if (stillInUse) {
    return (
      <>
        <p className="alert-row alert-warn">
          Then this file should not be restored here. Both PCs would have the same name
          and would print the same receipt numbers, so two different sales could end up
          sharing one receipt number.
        </p>
        <p>
          To add another PC to a store that is already running, use <strong>Join a store</strong>.
          This {deviceWord()} gets its own name and its own receipt prefix, and downloads the store's
          items, staff and history from the cloud.
        </p>
        <div className="modal-actions">
          <button className="btn" onClick={() => { setStillInUse(false); setPicked(null); setPickedLabel(null); }}>
            Back
          </button>
          <button className="btn btn-primary btn-big" onClick={onJoinInstead}>
            Go to Join a store
          </button>
        </div>
      </>
    );
  }

  // ---- The question, asked once a file is picked ---------------------------
  if (picked) {
    return (
      <>
        <h3>Is this {deviceWord()} replacing the {isTablet() ? "PC or tablet" : "PC"} that backup came from?</h3>
        <p>
          A backup file holds everything about one PC, including which PC it is: its name
          and its receipt numbers. Restoring <strong>{pickedLabel ?? picked.file_name}</strong> here makes
          this {deviceWord()} take over that identity.
        </p>
        <p className="muted">
          Choose <strong>Yes</strong> only if that PC is broken, lost or switched off for good.
          Restoring replaces everything on this {deviceWord()}.
        </p>
        {isTablet() && (
          <p className="muted">
            A backup saved outside the app has no cloud sign-in in it, so afterwards an admin signs this tablet in
            again under Settings → Cloud sync. Sales, items, staff and PINs all come back.
          </p>
        )}
        <BackupPreview actorId={null} fileName={picked.file_name} onReady={setPickedOk} />
        <div className="modal-actions modal-actions-stack">
          <button className="btn btn-primary btn-big" disabled={busy || !pickedOk} onClick={() => setStillInUse(true)}>
            No — that PC still works
          </button>
          <button className="btn btn-danger btn-big" disabled={busy || !pickedOk} onClick={() => restore(picked)}>
            {busy ? "Restoring…" : "Yes — that PC is gone"}
          </button>
          <button className="btn" disabled={busy} onClick={() => { setPicked(null); setPickedLabel(null); }}>
            Cancel
          </button>
        </div>
      </>
    );
  }

  // ---- The list of backup files -------------------------------------------
  return (
    <>
      <p className="muted">
        {isTablet() ? (
          // T7-11: after a reinstall the app's own folder is empty; the copies in
          // Documents/StorePOS are reached through Android's file picker.
          "Use this to bring this tablet back from one of its own backup files, after its data was lost. Tap Choose a backup file and pick one: the tablet keeps copies in Documents/StorePOS, and you may also have saved one on a USB stick, a PC or Google Drive. Backups already on this tablet are listed below."
        ) : (
          <>
            Use this to bring a PC back from one of its own backup files, after its data was
            lost. Files in C:\StorePOS\backups are listed below; if the file is on a
            USB drive, copy it into that folder first, then come back to this screen.
          </>
        )}
      </p>
      <p className="alert-row alert-warn">
        Adding a <strong>new</strong> {deviceWord()} to a store that is already running? Use
        {" "}<strong>Join a store</strong> instead. Restoring another working PC's backup
        would give both PCs the same name and the same receipt numbers.
      </p>
      {isTablet() && (
        <div className="toolbar">
          <button className="btn btn-primary btn-big" onClick={chooseFile}>Choose a backup file…</button>
        </div>
      )}
      {files?.length === 0 && (
        <p className={isTablet() ? "muted" : "alert-row alert-warn"}>
          {isTablet() ? "No backup files on this tablet yet." : "No backup files found in that folder."}
        </p>
      )}
      {pagedFiles.rows.map((f) => (
        <div key={f.file_name} className="alert-row backup-row">
          <span className="grow">{f.modified_local} · {f.file_name} · {f.size_kb} KB</span>
          <button className="btn btn-small" onClick={() => setPicked(f)}>
            Restore this
          </button>
        </div>
      ))}
      <Pager paged={pagedFiles} what="backup files" />
    </>
  );
}
