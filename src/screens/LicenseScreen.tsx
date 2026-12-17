// Shown before anything else on a PC that has not been unlocked (owner's
// decision, 2026-12-15). Whoever installs Store POS types one of the owner's
// secret codes here, once. No internet is needed.
//
// The code shows as dots, because the customer may be standing right there. It
// is not kept anywhere: the engine uses it once and saves a license for this PC
// instead. This screen is not the lock either; the engine refuses every other
// command until the code is right (src-tauri/src/license.rs).

import { useState } from "react";
import { enterLicense } from "../api";
import { LicenseStatus } from "../types";

export default function LicenseScreen({
  status,
  onUnlocked,
}: {
  status: LicenseStatus;
  onUnlocked: (s: LicenseStatus) => void;
}) {
  const [code, setCode] = useState("");
  const [show, setShow] = useState(false);
  const [busy, setBusy] = useState(false);
  /// Starts with why a saved license was refused (for example, the app was
  /// copied from another computer), then shows what was wrong with the code.
  const [problem, setProblem] = useState(status.problem);

  const submit = async () => {
    if (busy || !code.trim()) return;
    setBusy(true);
    setProblem(null);
    try {
      onUnlocked(await enterLicense(code));
    } catch (e) {
      setProblem(String(e));
      setBusy(false);
    }
  };

  return (
    <div className="login-screen">
      <form
        className="login-card setup-card"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <h1>Enter your license code</h1>
        <p className="muted">
          Store POS is not unlocked on this computer yet. This is done once, by whoever installs Store POS, and it works
          without internet.
        </p>

        <label className="field license-code">
          License code
          <input
            type={show ? "text" : "password"}
            value={code}
            onChange={(e) => setCode(e.target.value)}
            autoFocus
            spellCheck={false}
            autoComplete="off"
          />
        </label>
        <label className="check">
          <input type="checkbox" checked={show} onChange={(e) => setShow(e.target.checked)} />
          Show the code
        </label>

        {problem && <p className="alert-row alert-danger" role="alert">{problem}</p>}

        <div className="modal-actions">
          <button type="submit" className="btn btn-primary btn-big" disabled={busy || !code.trim()}>
            {busy ? "Checking…" : "Unlock Store POS"}
          </button>
        </div>
      </form>
    </div>
  );
}
