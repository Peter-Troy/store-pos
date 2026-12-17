// The always-visible sync indicator in the top bar: online or offline, how
// many changes are waiting to upload, when this PC last synced, and a
// "Sync now" button. Warns when a PC has gone a day without syncing.

import { MouseEvent as ReactMouseEvent, ReactNode, useCallback, useEffect, useState } from "react";
import { syncNow, syncStatus } from "../api";
import { SyncStatus } from "../types";
import { deviceWord, isTablet } from "../platform";
import { useToast } from "./ui";

const STALE_HOURS = 24;

/** "just now", "5 min ago", "3 h ago", "2 days ago". */
export function timeAgo(utc: string | null): string {
  if (!utc) return "never";
  const mins = Math.floor((Date.now() - new Date(utc).getTime()) / 60_000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} min ago`;
  const hours = Math.floor(mins / 60);
  if (hours < 48) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} days ago`;
}

export default function SyncBar(props: {
  onEnv?: (env: string) => void;
  /** Admins can open the "Needs attention" list from the status bar. */
  isAdmin?: boolean;
  onOpenAttention?: () => void;
}) {
  const [s, setS] = useState<SyncStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const toast = useToast();
  const tablet = isTablet();

  /** The explanation behind a chip. On the PC it is the hover tooltip, as it
   *  always was. A tablet has no hover, so there a tap on the chip shows the
   *  same words as a message on screen (errors stay up longer than info).
   *  The mouse-down is swallowed so a tap never takes focus off the scan box. */
  const withDetail = (
    className: string,
    detail: string | undefined,
    content: ReactNode,
    kind: "info" | "error" = "error"
  ) =>
    tablet && detail ? (
      <button
        type="button"
        className={className + " sync-tap"}
        onMouseDown={(e: ReactMouseEvent) => e.preventDefault()}
        onClick={() => toast(detail, kind)}
      >
        {content}
      </button>
    ) : (
      <span className={className} title={detail}>
        {content}
      </span>
    );

  // Lets the app shell show its TEST strip without asking the engine twice.
  const env = s?.env;
  const { onEnv } = props;
  useEffect(() => {
    if (env) onEnv?.(env);
  }, [env, onEnv]);

  const refresh = useCallback(() => {
    syncStatus().then(setS).catch(() => {});
  }, []);

  useEffect(() => {
    refresh();
    const timer = setInterval(refresh, 5_000);
    return () => clearInterval(timer);
  }, [refresh]);

  if (!s) return null;

  // The tablet's bar uses very few words; the PC's wording is unchanged.
  const attention = tablet
    ? `${s.stuck} issue${s.stuck === 1 ? "" : "s"}`
    : `${s.stuck} need${s.stuck === 1 ? "s" : ""} attention`;

  // A tablet whose cloud was never used: nothing is "waiting" for anything.
  // A saved account email or an earlier sync means the shop did use the cloud,
  // so a lost sign-in still shows a warning below. So do refused changes.
  const tabletCloudUnused =
    tablet && !s.signed_in && !s.cloud_email && !s.last_sync_ok_utc && s.stuck === 0;

  if (s.env === "off" || (tabletCloudUnused && !s.config_problem)) {
    return withDetail(
      "chip chip-offline",
      tablet
        ? "Sales are saved on this tablet. The cloud is optional: Settings → Cloud sync."
        : "Cloud sync is off. Turn it on in Settings.",
      tablet ? "Local" : "Local only",
      "info"
    );
  }
  if (s.config_problem) {
    return withDetail("chip chip-warn", s.config_problem, tablet ? "No cloud" : "Cloud not set up");
  }
  if (!s.signed_in) {
    return withDetail(
      "chip chip-warn",
      tablet
        ? "Not signed in to the cloud. An admin can sign in under Settings → Cloud sync."
        : "An admin can sign this PC in under Settings → Cloud sync.",
      <>
        {tablet ? "Not uploading" : "Cloud: not signed in"}
        {!tablet && s.pending > 0 ? ` · ${s.pending} waiting` : ""}
        {/* Refused changes are not in "waiting", so name them here too, or a
            PC that lost its cloud sign-in would hide them entirely. */}
        {s.stuck > 0 ? ` · ${attention}` : ""}
      </>
    );
  }

  const stale =
    !s.last_sync_ok_utc ||
    Date.now() - new Date(s.last_sync_ok_utc).getTime() > STALE_HOURS * 3_600_000;
  const label = s.online === false ? "Offline" : s.online ? "Online" : "Connecting…";
  const tone = s.online === false ? "chip-danger" : s.online ? "chip-ok" : "chip-offline";

  return (
    <div className="syncbar">
      {withDetail(`chip ${tone}`, s.last_error ?? undefined, label)}
      {withDetail(
        "syncbar-text",
        // The tablet shows no count in the bar; a tap tells it instead (and
        // Settings → Cloud sync shows it too).
        s.last_error ??
          (tablet && s.pending > 0
            ? `${s.pending} change${s.pending === 1 ? "" : "s"} waiting to upload. They are safe on this tablet.`
            : undefined),
        <>
          {!tablet && s.pending > 0 ? `${s.pending} waiting · ` : ""}
          {/* "never" on its own would not say what never happened. */}
          {tablet && s.last_sync_ok_utc ? "" : "synced "}
          {timeAgo(s.last_sync_ok_utc)}
        </>
      )}
      {/* Changes the cloud keeps refusing. Counted apart from "waiting" so that
          number can still reach 0 (QA finding F-013). They are safe on this PC
          and still retried; someone just needs to look at why. */}
      {s.stuck > 0 &&
        (props.isAdmin && props.onOpenAttention ? (
          <button
            className="syncbar-alert syncbar-alert-btn"
            onClick={props.onOpenAttention}
            title={`The cloud keeps refusing these. They are safe on this ${deviceWord()}. ${isTablet() ? "Tap" : "Click"} to see which ones and why.`}
          >
            {attention}
          </button>
        ) : (
          withDetail(
            "syncbar-alert syncbar-text",
            `The cloud keeps refusing some changes. They are safe on this ${deviceWord()}. Ask an admin to look at Settings → Cloud sync.`,
            <>{attention}</>
          )
        ))}
      {stale &&
        withDetail(
          "chip chip-warn",
          `This ${deviceWord()} has not synced for over a day. Its sales are safe here, but other PCs cannot see them yet.`,
          tablet ? "Sync overdue" : "No sync for a day"
        )}
      <button
        className="btn btn-small"
        disabled={busy}
        // Tablet: a tap must not take the "ready" focus off the scan box (T7-06).
        {...(tablet ? { onMouseDown: (e: { preventDefault: () => void }) => e.preventDefault() } : {})}
        onClick={async () => {
          setBusy(true);
          try {
            setS(await syncNow());
          } finally {
            setBusy(false);
          }
        }}
      >
        {busy ? "Syncing…" : tablet ? "Sync" : "Sync now"}
      </button>
    </div>
  );
}
