// Everything the TEST shop shows that the real shop never does:
//   * the banner across the top of every screen;
//   * the sample sign-ins on the login screen;
//   * the "Fill with sample shop" / "Reset test shop" panel (first-run screen
//     and Settings).
// The engine refuses all of these outside test mode; hiding them in the real
// shop is just tidiness.

import { useEffect, useState } from "react";
import { listLoginUsers, sampleLogins, testShopReset } from "../api";
import { SampleLogin } from "../types";
import { useStrayTestData, useTestMode } from "../testMode";
import { useToast } from "./ui";
import { deviceWord, isTablet } from "../platform";

/** The unmissable strip. No strip = the real shop. */
export function TestModeBar() {
  const on = useTestMode();
  const stray = useStrayTestData();
  if (stray) {
    // The real shop is running on a test shop's file. Red, because this one
    // needs acting on: the engine has locked the cloud until it is fixed.
    return (
      <div className="test-mode-bar stray" role="alert">
        This {deviceWord()} has TEST-SHOP data, not your real shop. Cloud sync is off. Restore a real backup in Settings → Backups.
      </div>
    );
  }
  if (!on) return null;
  return (
    <div className="test-mode-bar" role="status">
      TEST SHOP — not your real shop. Nothing here reaches the cloud or your real data.
    </div>
  );
}

/** Who can sign in to the sample shop, and with which PIN. */
export function SampleLoginsHint() {
  const on = useTestMode();
  const [logins, setLogins] = useState<SampleLogin[]>([]);
  useEffect(() => {
    if (!on) return;
    // Only the sample staff who really are in this test shop: an empty test
    // shop, or one set up by hand, has its own people and PINs.
    Promise.all([sampleLogins(), listLoginUsers()])
      .then(([sample, present]) => {
        const names = new Set(present.map((u) => u.display_name));
        setLogins(sample.filter((l) => names.has(l.display_name)));
      })
      .catch(() => setLogins([]));
  }, [on]);
  if (!on || logins.length === 0) return null;
  return (
    <div className="sample-logins">
      <strong>Sample shop sign-ins</strong>
      <ul>
        {logins.map((l) => (
          <li key={l.username}>
            {l.display_name} ({l.role}) — PIN <code>{l.pin}</code>
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * Wipe the test shop, and optionally fill it with three months of made-up
 * trading. The app reloads afterwards so every screen starts clean.
 * `actorId` is null on the first-run screen, where nobody can sign in yet.
 */
export function TestShopPanel({ actorId }: { actorId: string | null }) {
  const toast = useToast();
  const [busy, setBusy] = useState<null | "fill" | "empty">(null);
  const [confirming, setConfirming] = useState<null | "fill" | "empty">(null);

  const run = async (fill: boolean) => {
    setBusy(fill ? "fill" : "empty");
    try {
      const summary = await testShopReset(actorId, fill);
      toast(
        summary
          ? `Sample shop ready: ${summary.sales.toLocaleString()} sales from ${summary.first_day} to ${summary.last_day}.`
          : "Test shop cleared."
      );
      // Give the message a moment to be seen, then start every screen afresh.
      setTimeout(() => window.location.reload(), 900);
    } catch (e) {
      toast(String(e), "error");
      setBusy(null);
    }
  };

  const ask = (what: "fill" | "empty") =>
    // On the first-run screen there is nothing to lose, so no question.
    actorId === null ? void run(what === "fill") : setConfirming(what);

  return (
    <div className="test-shop-panel">
      <h3>Test shop</h3>
      <p className="muted">
        {isTablet() ? (
          // No Windows path on the tablet: the practice shop lives in the app's own folder.
          "This is a separate practice shop on this tablet. Sell, void, restock and restore here as much as you like: your real shop and the cloud are never touched."
        ) : (
          <>
            This is a separate practice shop in <code>C:\StorePOS-TEST</code>. Sell, void, restock and restore here as much as
            you like: your real shop and the cloud are never touched.
          </>
        )}
      </p>
      <p className="muted">
        The sample shop is about three months of made-up trading on three pretend counters: voids, discounts, GCash,
        late-night sales, items running low and one sold below zero, and a cashier who has left.
      </p>
      {confirming ? (
        <div className="confirm-row">
          <span>
            {confirming === "fill"
              ? "Wipe everything in the test shop and fill it with the sample shop?"
              : "Wipe everything in the test shop and start empty?"}
          </span>
          <button className="btn" onClick={() => setConfirming(null)} disabled={busy !== null}>
            Cancel
          </button>
          <button className="btn btn-danger" onClick={() => void run(confirming === "fill")} disabled={busy !== null}>
            {busy ? "Working…" : "Yes, wipe the test shop"}
          </button>
        </div>
      ) : (
        <div className="btn-row">
          <button className="btn btn-primary" onClick={() => ask("fill")} disabled={busy !== null}>
            {busy === "fill" ? "Building the sample shop…" : "Fill with sample shop"}
          </button>
          {actorId !== null && (
            <button className="btn btn-danger" onClick={() => ask("empty")} disabled={busy !== null}>
              {busy === "empty" ? "Clearing…" : "Reset to an empty test shop"}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
