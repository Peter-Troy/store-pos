// Settings → Cloud sync → "Needs attention" (QA finding F-013).
//
// Changes the cloud has refused three times or more. They are safe on this PC
// and the engine keeps retrying them (hourly), so nothing is lost; this list is
// here so a person can see WHICH changes and WHY. The only action is "Try again
// now". There is deliberately no "discard": a refused sale is still a real sale.

import { useCallback, useEffect, useState } from "react";
import { listRefusedChanges, retryRefusedChanges } from "../api";
import { RefusedChange, Session } from "../types";
import { useToast } from "./ui";
import { timeAgo } from "./SyncBar";
import { PER_PAGE, Pager, usePaged } from "./Pager";
import { deviceWord } from "../platform";

export default function RefusedChanges({
  session,
  stuck,
  onChanged,
}: {
  session: Session;
  /** The status bar's count, so the list reloads when it changes. */
  stuck: number;
  /** Lets the parent refresh its status after a retry. */
  onChanged: () => void;
}) {
  const toast = useToast();
  const [rows, setRows] = useState<RefusedChange[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null); // which entry, or "all"
  const paged = usePaged(rows ?? [], PER_PAGE.lines);

  const load = useCallback(() => {
    listRefusedChanges(session.user_id)
      .then(setRows)
      .catch((e) => toast(String(e), "error"));
  }, [session.user_id, toast]);
  useEffect(load, [load, stuck]);

  const retry = async (key: string, seqs: number[]) => {
    setBusy(key);
    try {
      const before = rows?.length ?? 0;
      const after = await retryRefusedChanges(session.user_id, seqs);
      setRows(after);
      const fixed = Math.max(0, before - after.length);
      toast(
        fixed > 0
          ? `${fixed} ${fixed === 1 ? "problem" : "problems"} cleared: uploaded to the cloud.`
          : `Not accepted yet. It stays safe on this ${deviceWord()} and will be tried again. The reason shown is the latest.`,
        fixed > 0 ? "info" : "error"
      );
      onChanged();
    } catch (e) {
      toast(String(e), "error");
    } finally {
      setBusy(null);
    }
  };

  if (!rows || rows.length === 0) return null;

  return (
    <>
      <h3>Needs attention</h3>
      <p className="muted">
        The cloud has refused these changes several times. They are <strong>safe on this {deviceWord()}</strong> and are
        still tried again every hour, but the other PCs and the cloud backup do not have them yet. The reason
        says what is wrong. Fix the cause, then press <em>Try again now</em>.
      </p>
      <div className="toolbar">
        <span className="grow muted">
          {rows.length} {rows.length === 1 ? "problem" : "problems"}
        </span>
        <button className="btn" disabled={busy !== null} onClick={() => void retry("all", [])}>
          {busy === "all" ? "Trying…" : "Try all again now"}
        </button>
      </div>
      <table className="table refused-table">
        <thead>
          <tr>
            <th>What</th>
            <th>Why the cloud refused it</th>
            <th className="num">Tries</th>
            <th>Last tried</th>
            <th aria-label="Actions" />
          </tr>
        </thead>
        <tbody>
          {paged.rows.map((r) => {
            const key = String(r.seqs[0]);
            return (
              <tr key={key}>
                <td className="refused-what">
                  <strong>{r.title}</strong>
                  {r.detail && <div className="muted">{r.detail}</div>}
                  {r.parts > 0 && (
                    <div className="muted">
                      and its {r.parts} item {r.parts === 1 ? "line or stock change" : "lines and stock changes"}
                    </div>
                  )}
                  <div className="muted">Waiting since {timeAgo(r.waiting_since_utc)}</div>
                </td>
                <td className="refused-why">{r.reason || <span className="muted">No reason was given.</span>}</td>
                <td className="num">{r.attempts}</td>
                <td className="nowrap">{timeAgo(r.last_tried_at_utc)}</td>
                <td>
                  <button
                    className="btn btn-small"
                    disabled={busy !== null}
                    onClick={() => void retry(key, r.seqs)}
                  >
                    {busy === key ? "Trying…" : "Try again now"}
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <Pager paged={paged} what="problems" />
    </>
  );
}
