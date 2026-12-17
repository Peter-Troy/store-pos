// Settings → Cloud sync, PCs, Backups. Admin only (the engine re-checks).

import { useCallback, useEffect, useState } from "react";
import {
  cloudSignIn, cloudSignOut, exportBackup, listBackups, listDevices, listSnapshots, pickBackupFile,
  restoreBackup, restoreItemsFromSnapshot, saveBackupAs, setSyncEnv, snapshotItemChanges, syncStatus,
} from "../api";
import { BackupFile, DeviceStatus, ItemChange, Session, SyncEnv, SyncStatus } from "../types";
import { Modal, useToast } from "./ui";
import { timeAgo } from "./SyncBar";
import { PER_PAGE, Pager, usePaged } from "./Pager";
import RefusedChanges from "./RefusedChanges";
import BackupPreview from "./BackupPreview";
import { deviceWord, isTablet } from "../platform";
import { useTestMode } from "../testMode";

/// Which half of this to show. Settings puts them on separate pages of its
/// side menu, but they share one load of the status, so they stay one
/// component rather than two that would each fetch the same thing.
export type CloudSection = "cloud" | "backups";

export default function CloudSettings({
  session,
  section,
}: {
  session: Session;
  section: CloudSection;
}) {
  const toast = useToast();
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [devices, setDevices] = useState<DeviceStatus[]>([]);
  const [backups, setBackups] = useState<BackupFile[]>([]);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirmLive, setConfirmLive] = useState(false);
  const [restoring, setRestoring] = useState<BackupFile | null>(null);
  /** The file in the restore question passed the engine's checks (F7-24). */
  const [restoreOk, setRestoreOk] = useState(false);
  const [restoreBusy, setRestoreBusy] = useState(false);
  // The TEST app keeps its tablet backups in Documents/StorePOS-TEST (T7-11).
  const testMode = useTestMode();
  const [snapshotOpen, setSnapshotOpen] = useState(false);
  // The list used to be silently cut at 20, hiding older copies entirely.
  const pagedBackups = usePaged(backups, PER_PAGE.dialog, backups.length);

  const refresh = useCallback(() => {
    syncStatus().then(setStatus).catch((e) => toast(String(e), "error"));
    listDevices().then(setDevices).catch(() => setDevices([]));
    listBackups().then(setBackups).catch(() => setBackups([]));
  }, [toast]);
  useEffect(refresh, [refresh]);

  const changeEnv = async (env: SyncEnv) => {
    try {
      await setSyncEnv(session.user_id, env);
      refresh();
    } catch (e) {
      toast(String(e), "error");
    }
  };

  // A blank pane would look broken. The toast has already said what failed.
  if (!status) return <p className="muted">Could not read the cloud status. Try Settings again.</p>;

  return (
    <>
      {section === "cloud" && (
        <>
      <h3>Cloud sync</h3>
      <p className="muted">
        Every sale is saved on this {deviceWord()} first, so the counter keeps working with no internet. When
        online, changes upload within seconds and other PCs' changes arrive every few minutes.
      </p>
      <label className="field">
        Cloud project
        <select
          value={status.env}
          onChange={(e) => {
            const env = e.target.value as SyncEnv;
            if (env === "live") setConfirmLive(true);
            else void changeEnv(env);
          }}
        >
          <option value="off">{`Off: this ${deviceWord()} only`}</option>
          <option value="test">Test: for trying things out</option>
          <option value="live">Live: the real store</option>
        </select>
      </label>

      {status.config_problem && <p className="alert-row alert-danger">{status.config_problem}</p>}

      {status.env !== "off" && !status.config_problem && (
        status.signed_in ? (
          <div className="toolbar">
            <span className="grow">
              This {deviceWord()} is signed in as <strong>{status.cloud_email}</strong>.
            </span>
            <button
              className="btn"
              onClick={async () => {
                try {
                  await cloudSignOut(session.user_id);
                  refresh();
                } catch (e) {
                  toast(String(e), "error");
                }
              }}
            >
              Sign this {deviceWord()} out
            </button>
          </div>
        ) : (
          <>
            <p className="muted">
              Sign in with the cloud account you created in the Supabase dashboard
              (Authentication → Users). The password is not stored on this {deviceWord()}.
            </p>
            <div className="field-row">
              <label className="field">
                Cloud email
                <input value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" />
              </label>
              <label className="field">
                Cloud password
                <input type="password" value={password} onChange={(e) => setPassword(e.target.value)} />
              </label>
            </div>
            <div className="toolbar">
              <button
                className="btn btn-primary"
                disabled={busy || !email.trim() || !password}
                onClick={async () => {
                  setBusy(true);
                  try {
                    const s = await cloudSignIn(session.user_id, status.env, email, password);
                    setPassword("");
                    toast(s.last_error ? `Signed in. ${s.last_error}` : `Signed in. This ${deviceWord()} is now syncing.`);
                    refresh();
                  } catch (e) {
                    toast(String(e), "error");
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                {busy ? "Signing in…" : "Sign in"}
              </button>
            </div>
          </>
        )
      )}

      {/* The tablet's top bar shows no count, so it is here (needed before
          uninstalling or going back a version: docs/release-checklist.md). */}
      {isTablet() && status.env !== "off" && (
        <p className="muted">
          {status.pending === 0
            ? "Nothing waiting to upload."
            : `Waiting to upload: ${status.pending} change${status.pending === 1 ? "" : "s"}.`}
        </p>
      )}

      {status.last_error && status.env !== "off" && (
        <p className="alert-row alert-danger">{status.last_error}</p>
      )}

      {status.env !== "off" && (
        <RefusedChanges session={session} stuck={status.stuck} onChanged={refresh} />
      )}

      {/* On a tablet the list holds PCs and tablets, so it says "counters" there. */}
      <h3>{isTablet() ? "Counters in this store" : "PCs in this store"}</h3>
      <table className="table">
        <thead>
          <tr><th>{isTablet() ? "Counter" : "PC"}</th><th>Receipt prefix</th><th>App version</th><th>Last synced</th></tr>
        </thead>
        <tbody>
          {devices.map((d) => {
            const stale = !d.last_sync_at_utc || Date.now() - new Date(d.last_sync_at_utc).getTime() > 86_400_000;
            return (
              <tr key={d.receipt_prefix + d.name}>
                <td>{d.name}{d.is_this_pc && <span className="badge">this {deviceWord()}</span>}</td>
                <td>{d.receipt_prefix}</td>
                <td>{d.app_version ?? <span className="muted">older than 0.5.0</span>}</td>
                <td>
                  {timeAgo(d.last_sync_at_utc)}
                  {stale && status.env !== "off" && <span className="badge badge-warn">over a day</span>}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
        </>
      )}

      {section === "backups" && (
        <>
      <h3>Backups</h3>
      {isTablet() ? (
        // T7-11: the app's own folder goes with an uninstall, so a copy goes to Documents too.
        <>
          <p className="muted">
            A full copy of this tablet's data is saved automatically once a day (the newest 14 are kept). A copy also
            goes to the tablet's <strong>Documents/{testMode ? "StorePOS-TEST" : "StorePOS"}</strong> folder, where it stays even if Store POS is
            uninstalled. For extra safety, save a backup somewhere off the tablet now and then (a USB stick, a PC or
            Google Drive) with <strong>Save a backup to…</strong>.
          </p>
          <p className="muted">
            Copies saved outside the app leave out the cloud sign-in, so after restoring one, an admin signs this
            tablet in again under <strong>Cloud sync</strong>. Sales, items, staff and PINs all come back.
          </p>
          <p className="alert-row alert-warn">
            These copies hold every sale and the staff PINs (scrambled, but short). Anyone who can open the tablet's
            files can copy them, so keep the tablet locked and keep backup copies somewhere private.
          </p>
        </>
      ) : (
        <p className="muted">
          A full copy of this PC's data is saved automatically once a day (the newest 14 are kept), into the backup
          folder set under <strong>Store &amp; this PC</strong>. Keep that folder on a USB drive or a synced folder
          for extra safety.
        </p>
      )}
      <p className="muted">
        At the same time, each day's cloud snapshot — your items, staff and PCs as the cloud had them
        that night — is saved into a <strong>snapshots</strong> folder beside those copies. The cloud
        itself only keeps the last 30 days, so this is what lets you look further back.
      </p>
      <div className="toolbar">
        {isTablet() ? (
          <>
            {/* Android's "save as" screen, then its file picker (T7-11). */}
            <button
              className="btn"
              onClick={async () => {
                try {
                  const saved = await saveBackupAs(session.user_id);
                  toast(saved ? "Backup saved." : "Not saved elsewhere. A backup was still made on this tablet.");
                  refresh();
                } catch (e) {
                  toast(String(e), "error");
                }
              }}
            >
              Save a backup to…
            </button>
            <button
              className="btn"
              onClick={async () => {
                try {
                  const picked = await pickBackupFile(session.user_id);
                  if (!picked) return;
                  refresh();
                  // The usual "Restore this backup?" question, naming the file they chose.
                  setRestoring({ file_name: picked.file_name, size_kb: 0, modified_local: `“${picked.shown_name || picked.file_name}”` });
                } catch (e) {
                  toast(String(e), "error");
                }
              }}
            >
              Restore from a backup file…
            </button>
          </>
        ) : (
        <button
          className="btn"
          onClick={async () => {
            try {
              const path = await exportBackup(session.user_id);
              toast(`Backup saved: ${path}`);
              refresh();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Export backup now
        </button>
        )}
        {status.env !== "off" && status.signed_in && (
          <button className="btn" onClick={() => setSnapshotOpen(true)}>
            Restore items from a cloud snapshot…
          </button>
        )}
      </div>
      {backups.length === 0 && <p className="muted">No backup files in the folder yet.</p>}
      {pagedBackups.rows.map((b) => (
        <div key={b.file_name} className="alert-row backup-row">
          <span className="grow">
            {b.modified_local} · {b.file_name} · {b.size_kb} KB
          </span>
          <button className="btn btn-small" onClick={() => setRestoring(b)}>Restore…</button>
        </div>
      ))}
      <Pager paged={pagedBackups} what="backup files" />
        </>
      )}

      {confirmLive && (
        <Modal title="Switch to the live cloud project?" onClose={() => setConfirmLive(false)}>
          <p>
            Live is for the real store. Everything on this {deviceWord()} will be uploaded to it, including any
            practice sales made while testing. If this {deviceWord()} has test data you do not want in the live
            store, restore a clean backup or start fresh first.
          </p>
          <div className="modal-actions">
            <button className="btn" onClick={() => setConfirmLive(false)}>Cancel</button>
            <button
              className="btn btn-primary"
              onClick={() => {
                setConfirmLive(false);
                void changeEnv("live");
              }}
            >
              Switch to live
            </button>
          </div>
        </Modal>
      )}

      {restoring && (
        <Modal title="Restore this backup?" onClose={() => setRestoring(null)}>
          <p>
            This {deviceWord()}'s data will be replaced with the copy from <strong>{restoring.modified_local}</strong>.
            Anything done on this {deviceWord()} after that time and not yet synced will be gone from this {deviceWord()}.
            A copy of the current data is saved first, so this can be undone.
          </p>
          <p className="muted">
            With cloud sync on, everything already uploaded comes back down automatically afterwards.
          </p>
          <BackupPreview actorId={session.user_id} fileName={restoring.file_name} onReady={setRestoreOk} />
          <div className="modal-actions">
            <button className="btn" disabled={restoreBusy} onClick={() => setRestoring(null)}>Cancel</button>
            <button
              className="btn btn-danger"
              disabled={!restoreOk || restoreBusy}
              onClick={async () => {
                setRestoreBusy(true);
                try {
                  await restoreBackup(session.user_id, restoring.file_name);
                  window.location.reload();
                } catch (e) {
                  toast(String(e), "error");
                  setRestoring(null);
                  setRestoreBusy(false);
                }
              }}
            >
              {restoreBusy ? "Restoring…" : "Restore"}
            </button>
          </div>
        </Modal>
      )}

      {snapshotOpen && <SnapshotRestore session={session} onClose={() => setSnapshotOpen(false)} />}
    </>
  );
}

/** Bring chosen items back to how they were on a given day. */
function SnapshotRestore({ session, onClose }: { session: Session; onClose: () => void }) {
  const toast = useToast();
  const [dates, setDates] = useState<string[] | null>(null);
  const [date, setDate] = useState("");
  const [changes, setChanges] = useState<ItemChange[] | null>(null);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const pagedChanges = usePaged(changes ?? [], PER_PAGE.lines, date);

  useEffect(() => {
    listSnapshots(session.user_id)
      .then((d) => {
        setDates(d);
        if (d[0]) setDate(d[0]);
      })
      .catch((e) => toast(String(e), "error"));
  }, [session.user_id, toast]);

  const load = async (d: string) => {
    setChanges(null);
    setPicked(new Set());
    try {
      setChanges(await snapshotItemChanges(session.user_id, d));
    } catch (e) {
      toast(String(e), "error");
    }
  };

  return (
    <Modal title="Restore items from a cloud snapshot" onClose={onClose}>
      <p className="muted">
        The cloud keeps a copy of the item list, prices and staff names for each of the last 30 days.
        Pick a day to see which items are different now, then tick the ones to put back.
        Sales and stock history are never changed by this.
      </p>
      {dates === null && <p className="muted">Loading…</p>}
      {dates?.length === 0 && (
        <p className="muted">No snapshots yet. The first one is taken tonight at 11:55 pm.</p>
      )}
      {dates && dates.length > 0 && (
        <div className="toolbar">
          <select value={date} onChange={(e) => setDate(e.target.value)}>
            {dates.map((d) => <option key={d} value={d}>{d}</option>)}
          </select>
          <button className="btn" onClick={() => load(date)}>Compare with today</button>
        </div>
      )}
      {changes?.length === 0 && <p>Every item is the same as on {date}.</p>}
      {changes && changes.length > 0 && (
        <div className="snapshot-list">
          {pagedChanges.rows.map((c) => (
            <label key={c.item_id} className="snapshot-row">
              <input
                type="checkbox"
                checked={picked.has(c.item_id)}
                onChange={(e) => {
                  const next = new Set(picked);
                  if (e.target.checked) next.add(c.item_id);
                  else next.delete(c.item_id);
                  setPicked(next);
                }}
              />
              <span>
                <strong>{c.name_now}</strong>
                <span className="muted"> · now → on {date}: {c.differences.join("; ")}</span>
              </span>
            </label>
          ))}
        </div>
      )}
      {/* Outside the scrolling box: inside it, "Next" sat below the fold. */}
      {changes && changes.length > 0 && <Pager paged={pagedChanges} what="changed items" />}
      <div className="modal-actions">
        <button className="btn" onClick={onClose}>Close</button>
        <button
          className="btn btn-primary"
          disabled={picked.size === 0}
          onClick={async () => {
            try {
              const n = await restoreItemsFromSnapshot(session.user_id, date, [...picked]);
              toast(`${n} item${n === 1 ? "" : "s"} restored to ${date}.`);
              onClose();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Restore {picked.size || ""} selected
        </button>
      </div>
    </Modal>
  );
}
