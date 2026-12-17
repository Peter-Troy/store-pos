// What a backup file holds, shown in the "Restore this backup?" questions
// before anyone presses the restore button (F7-24). The engine runs the same
// safety checks as the restore itself, so a damaged, newer, changed or
// foreign file is refused here, and the restore button stays off.

import { useEffect, useState } from "react";
import { backupPreview } from "../api";
import { BackupPreview as Preview } from "../types";
import { deviceWord } from "../platform";

/** "2026-11-23" → "23 Nov 2026" (the date only; no time zone sums). */
function day(d: string | null): string {
  if (!d) return "";
  const [y, m, dd] = d.split("-").map(Number);
  const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  return y && m && dd ? `${dd} ${months[m - 1]} ${y}` : d;
}

export default function BackupPreview({
  actorId,
  fileName,
  onReady,
}: {
  actorId: string | null;
  fileName: string;
  /** Told once the file is checked: true = safe to offer the restore button. */
  onReady: (ok: boolean) => void;
}) {
  const [preview, setPreview] = useState<Preview | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setPreview(null);
    setProblem(null);
    onReady(false);
    backupPreview(actorId, fileName)
      .then((p) => {
        if (!live) return;
        setPreview(p);
        onReady(true);
      })
      .catch((e) => {
        if (!live) return;
        setProblem(String(e));
        onReady(false);
      });
    return () => {
      live = false;
      onReady(false); // never carry "ready" over to the next file, even for one frame
    };
    // onReady is a state setter or a stable callback; the file decides.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [actorId, fileName]);

  if (problem) return <p className="alert-row alert-danger">{problem}</p>;
  if (!preview) return <p className="muted">Checking the backup file…</p>;

  const active = preview.staff.filter((s) => s.active);
  const inactive = preview.staff.length - active.length;
  const staffText =
    active.length === 0
      ? "No staff yet"
      : active.map((s) => `${s.name}${s.role === "admin" ? " (admin)" : ""}`).join(", ") +
        (inactive > 0 ? ` · ${inactive} no longer active` : "");

  return (
    <div className="backup-preview">
      <div className="backup-preview-title">What is in this backup</div>
      <dl>
        <dt>Store</dt>
        <dd>
          {preview.store_name}
          {preview.test_shop && " (TEST shop)"}
        </dd>
        <dt>From</dt>
        <dd>
          {preview.device_name} ({preview.receipt_prefix}){" "}
          <span className={preview.same_device ? "muted" : "backup-preview-other"}>
            {preview.same_device ? `· this ${deviceWord()}'s own backup` : "· another PC or tablet"}
          </span>
        </dd>
        <dt>Sales</dt>
        <dd>
          {preview.sales === 0
            ? "No sales"
            : `${preview.sales.toLocaleString("en-PH")}, ${day(preview.first_sale_day)} to ${day(preview.last_sale_day)}`}
        </dd>
        <dt>Staff</dt>
        <dd>{staffText}</dd>
        {preview.app_version && (
          <>
            <dt>Version</dt>
            <dd>Store POS {preview.app_version}</dd>
          </>
        )}
      </dl>
    </div>
  );
}
