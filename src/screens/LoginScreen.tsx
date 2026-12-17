// The login screen. Pick your name, type your PIN.
//
// Works with no internet: accounts and their scrambled PINs live in this PC's
// own database. Nothing here ever waits on the cloud.

import { useCallback, useEffect, useState } from "react";
import { appVersion, listLoginUsers, login } from "../api";
import { LoginUser, Session } from "../types";
import { PinPad } from "../components/PinPad";
import { SampleLoginsHint } from "../components/TestMode";
import { deviceWord } from "../platform";

/** "Maria Clara" → "MC", "Peter" → "PE", "Owner (sample)" → "OW".
 *  Only words that start with a letter or a digit count, so a bracket or a
 *  dash is never shown as an initial ("O(" was finding F7-8). */
function initials(name: string): string {
  const words = name.trim().split(/\s+/).filter((w) => /^[\p{L}\p{N}]/u.test(w));
  // Array.from splits by whole characters, so a letter outside the basic
  // range is never cut in half.
  const chars = (w: string) => Array.from(w);
  if (words.length >= 2) return (chars(words[0])[0] + chars(words[1])[0]).toUpperCase();
  return words[0] ? chars(words[0]).slice(0, 2).join("").toUpperCase() : "?";
}

export default function LoginScreen(props: {
  storeName: string;
  deviceName: string;
  onSignedIn: (session: Session) => void;
}) {
  const [users, setUsers] = useState<LoginUser[]>([]);
  const [picked, setPicked] = useState<LoginUser | null>(null);
  const [pin, setPin] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [version, setVersion] = useState("");
  useEffect(() => {
    appVersion().then(setVersion).catch(() => setVersion(""));
  }, []);

  const refresh = useCallback(() => {
    listLoginUsers()
      .then(setUsers)
      .catch((e) => setError(String(e)));
  }, []);
  useEffect(refresh, [refresh]);

  // 4, not 6: PINs set before the 6-digit rule must still be able to log in.
  const submit = async () => {
    if (!picked || pin.length < 4 || busy) return;
    setBusy(true);
    setError(null);
    try {
      const session = await login(picked.id, pin);
      setPin("");
      props.onSignedIn(session);
    } catch (e) {
      setError(String(e));
      setPin(""); // clear the dots so they can simply type again
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="login-screen">
      {/* login-card-pin: the PIN step. On the tablet (landscape) it lays out side
          by side, the pad on the right, so it fits an 8-inch screen (T7-08). */}
      <div className={"login-card" + (picked ? " login-card-pin" : "")}>
        <h1 className="login-store">{props.storeName}</h1>
        <p className="muted login-device">{props.deviceName}</p>
        <SampleLoginsHint />

        {!picked && (
          <>
            <h2 className="login-prompt">Who is at the counter?</h2>
            <div className="login-users">
              {users.map((u) => (
                <button
                  key={u.id}
                  className="login-user"
                  onClick={() => {
                    setPicked(u);
                    setPin("");
                    setError(null);
                  }}
                >
                  <span className={"avatar" + (u.role === "admin" ? " avatar-admin" : "")} aria-hidden="true">
                    {initials(u.display_name)}
                  </span>
                  <span className="login-user-text">
                    <span className="login-user-name">{u.display_name}</span>
                    <span className="login-user-role">{u.role}</span>
                  </span>
                </button>
              ))}
            </div>
            {users.length === 0 && (
              <p className="alert-row alert-danger">
                No account on this {deviceWord()} has a PIN yet. An admin must set one before anyone can log in.
              </p>
            )}
          </>
        )}

        {picked && (
          <>
            <h2 className="login-prompt">
              Hello, {picked.display_name} — type your PIN
            </h2>
            <PinPad value={pin} onChange={setPin} onSubmit={submit} disabled={busy} />
            <div className="login-actions">
              <button
                className="btn"
                onClick={() => {
                  setPicked(null);
                  setPin("");
                  setError(null);
                }}
              >
                Not me
              </button>
              <button
                className="btn btn-primary btn-big"
                disabled={pin.length < 4 || busy}
                onClick={submit}
              >
                {busy ? "Checking…" : "Log in"}
              </button>
            </div>
          </>
        )}

        {error && <p className="alert-row alert-danger login-error">{error}</p>}
        {version && <p className="muted login-version">Store POS {version}</p>}
      </div>
    </div>
  );
}
