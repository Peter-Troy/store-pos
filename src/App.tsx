// App shell. Four states: the license code (a Windows PC without one),
// first-run setup, the login screen, or the app itself. Nothing but the login screen is reachable without a session, and
// the tabs a cashier sees are limited to the till.
//
// Hiding tabs is only a convenience. The engine re-checks the person's role
// on every sensitive command, so a cashier cannot reach admin actions even if
// the screen somehow offered them.

import { useCallback, useEffect, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent } from "react";
import { appVersion, changePin, getSettings, getTheme, licenseStatus, logout, mySalesToday, setupStatus, startupState } from "./api";
import { ThemeChoice, applyTheme, isThemeChoice, savedChoice } from "./theme";
import { Modal, useToast } from "./components/ui";
import { NewPinFields, newPinProblem } from "./components/NewPinFields";
import { fmtMoney } from "./money";
import { LicenseStatus, LogoutReason, MySalesToday, Session, Settings } from "./types";
import ActivityScreen from "./screens/ActivityScreen";
import AnalyticsScreen from "./screens/AnalyticsScreen";
import CashierScreen from "./screens/CashierScreen";
import FirstRunScreen from "./screens/FirstRunScreen";
import InventoryScreen from "./screens/InventoryScreen";
import LicenseScreen from "./screens/LicenseScreen";
import LoginScreen from "./screens/LoginScreen";
import SettingsScreen, { SettingsPane } from "./screens/SettingsScreen";
import StaffScreen from "./screens/StaffScreen";
import SyncBar from "./components/SyncBar";
import { setTestMode } from "./testMode";
import { deviceWord } from "./platform";
import { listen } from "@tauri-apps/api/event";

type Tab = "cashier" | "inventory" | "analytics" | "activity" | "staff" | "settings";

// A barcode scanner is a keyboard: it types into whatever has focus. Anything
// that takes focus away from the till's scan box must hand it back, or the next
// scan is typed into nothing and the cashier sees no reaction at all.
function focusScanInput() {
  document.querySelector<HTMLInputElement>("[data-scan-input]")?.focus();
}

export default function App() {
  const toast = useToast();
  /// Nothing below may call the engine until it says it is ready: on Android
  /// the screen can be up before the database is open.
  const [engineReady, setEngineReady] = useState(false);
  /// This PC's license. Until it is unlocked the engine refuses everything
  /// else, so nothing else may be asked for either.
  const [license, setLicense] = useState<LicenseStatus | null>(null);
  const unlocked = license?.unlocked === true;
  const [needsSetup, setNeedsSetup] = useState<boolean | null>(null);
  /// Android (Step 7): the engine could not start (for example, the database
  /// would not open). Windows shows a message box instead and never gets here.
  const [startupError, setStartupError] = useState<string | null>(null);
  const [session, setSession] = useState<Session | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [tab, setTab] = useState<Tab>("cashier");
  /// Set when something outside Settings asks for one of its panes (the
  /// status bar's "needs attention" link). `n` makes a repeat click count.
  const [settingsPaneReq, setSettingsPaneReq] = useState<{ pane: SettingsPane; n: number } | null>(null);
  const [pinModal, setPinModal] = useState(false);
  const [accountModal, setAccountModal] = useState(false);
  /// Settings reports when it is holding edits that have not been saved, and
  /// `leaving` holds what the person was trying to do while they are asked
  /// about it.
  const [settingsDirty, setSettingsDirty] = useState(false);
  const [leaving, setLeaving] = useState<{ go: () => void } | null>(null);
  const [salesModal, setSalesModal] = useState(false);
  /// Set when Analytics sends the admin to an item, so Inventory opens already
  /// searching for it. Cleared by the Inventory tab itself, or the search would
  /// still be there the next time the tab is opened by hand.
  const [inventorySearch, setInventorySearch] = useState("");
  const [inventoryArchived, setInventoryArchived] = useState(false);
  /// Bumped when something asks for Analytics set to today, so the screen
  /// starts on Today instead of its usual Last 7 days. A counter, not a flag:
  /// asking twice in a row has to work the second time too.
  const [analyticsToday, setAnalyticsToday] = useState(0);
  const [syncEnv, setSyncEnv] = useState<string>("off");

  // Light or dark, per PC. index.html has already applied the remembered copy
  // before the first paint; this confirms it against the database (the real
  // store) and keeps watching Windows while the choice is "Match Windows".
  const [theme, setTheme] = useState<ThemeChoice>(savedChoice);
  useEffect(() => applyTheme(theme), [theme]);
  useEffect(() => {
    if (!unlocked) return;
    getTheme()
      .then((t) => isThemeChoice(t) && setTheme(t))
      .catch(() => {
        /* keep the remembered copy */
      });
  }, [unlocked]);

  // Wait for the engine. "Starting…" stays on screen for as long as it takes
  // (a database upgrade can be slow), so there is deliberately no give-up time.
  useEffect(() => {
    let stopped = false;
    let timer: number | undefined;
    const ask = () => {
      startupState()
        .then((s) => {
          if (stopped) return;
          if (s.state === "ready") setEngineReady(true);
          // If the engine could not start, it says why; show that instead of
          // leaving "Starting…" on screen for ever.
          else if (s.state === "failed") setStartupError(s.problem);
          else timer = window.setTimeout(ask, 150);
        })
        .catch((e) => {
          if (!stopped) toast(String(e), "error");
        });
    };
    ask();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [toast]);

  useEffect(() => {
    if (!engineReady) return;
    licenseStatus().then(setLicense).catch((e) => toast(String(e), "error"));
  }, [engineReady, toast]);

  // Only one copy of the app runs at a time. Clicking the OTHER shortcut
  // (the real shop while the test shop is open, or the reverse) just brings
  // this window forward; the engine tells us, so the click is not mistaken
  // for having worked.
  useEffect(() => {
    const off = listen<boolean>("other-shop-refused", (e) => {
      toast(
        e.payload
          ? "The test shop cannot open while the real shop is open. Close this window first, then use the TEST shortcut."
          : "The real shop cannot open while the test shop is open. Close this window first, then open Store POS again.",
        "error"
      );
    });
    return () => {
      off.then((stop) => stop()).catch(() => {});
    };
  }, [toast]);

  const loadSettings = useCallback(() => {
    getSettings().then(setSettings).catch(() => setSettings(null));
  }, []);

  useEffect(() => {
    if (!unlocked) return;
    setupStatus()
      .then((s) => {
        // Before anything renders past "Starting…", so no screen ever shows
        // without its test banner.
        setTestMode(s.test_mode, s.test_data_in_real_shop);
        setNeedsSetup(s.needs_setup);
        setSettings((cur) =>
          cur ?? {
            store_name: s.store_name,
            device_name: s.device_name,
            receipt_prefix: s.receipt_prefix,
            paper_width: "58",
            printer_name: "",
            idle_lock_minutes: "15",
            sync_interval_minutes: "2",
            backup_dir: "",
          }
        );
      })
      .catch((e) => toast(String(e), "error"));
    loadSettings();
  }, [unlocked, loadSettings, toast]);

  const signOut = useCallback(
    async (reason: LogoutReason) => {
      if (!session) return;
      try {
        await logout(session.session_id, reason);
      } catch (e) {
        // Locking the person out still has to happen — that part is this
        // screen's job and it works whatever the engine said. But the error
        // must not vanish: this bare catch hid a real bug for two days (the
        // database refused the reason "manual_lock", so every Lock screen left
        // its session open and nothing on screen ever said so).
        toast(`Signed out, but the record did not close cleanly: ${e}`, "error");
      }
      setSession(null);
      setTab("cashier");
      // Nothing one person asked for should still be waiting for the next.
      setAnalyticsToday(0);
      setInventorySearch("");
      setInventoryArchived(false);
      setSettingsPaneReq(null);
      // Drop any half-answered "leave without saving?" question. The idle lock
      // can fire while it is on screen, and it would otherwise still be there
      // after the next person logs in, holding an action aimed at a session
      // that has already ended.
      setLeaving(null);
      if (reason === "idle_lock") toast("Locked after being left idle.");
      // A deliberate lock keeps the cart; say so, or it looks like a logout.
      if (reason === "manual_lock") toast("Locked. Your cart is kept — sign in to carry on.");
    },
    [session, toast]
  );

  // ---- Idle lock ----------------------------------------------------------
  // A till left unattended should not stay signed in. 0 minutes turns it off.
  const lastActivity = useRef<number>(Date.now());
  useEffect(() => {
    const bump = () => { lastActivity.current = Date.now(); };
    const events = ["mousedown", "keydown", "touchstart", "wheel"] as const;
    events.forEach((e) => window.addEventListener(e, bump, true));
    return () => events.forEach((e) => window.removeEventListener(e, bump, true));
  }, []);

  useEffect(() => {
    const minutes = parseInt(settings?.idle_lock_minutes ?? "15", 10);
    if (!session || !Number.isFinite(minutes) || minutes <= 0) return;
    const timer = setInterval(() => {
      if (Date.now() - lastActivity.current > minutes * 60_000) {
        void signOut("idle_lock");
      }
    }, 15_000);
    return () => clearInterval(timer);
  }, [session, settings?.idle_lock_minutes, signOut]);

  // ---- Which screen -------------------------------------------------------
  if (startupError) {
    // The engine sends "plain sentence\n\ntechnical reason". The sentence is
    // for the person at the till; the technical part is for whoever fixes it.
    const [plain, ...rest] = startupError.split("\n\n");
    const details = rest.join("\n\n").trim();
    return (
      <div className="login-screen">
        <div className="login-card" role="alert">
          <h1>Store POS could not start</h1>
          <p>{plain}</p>
          <p>
            Swipe Store POS away from the recent apps list, then open it again. If this keeps happening, tell whoever set
            up this tablet.
          </p>
          {details && (
            <p className="muted" style={{ fontSize: 14, whiteSpace: "pre-line" }}>
              Details: {details}
            </p>
          )}
        </div>
      </div>
    );
  }

  if (license && !unlocked) {
    return <LicenseScreen status={license} onUnlocked={setLicense} />;
  }

  if (needsSetup === null) {
    return <div className="login-screen"><div className="login-card"><p className="muted">Starting…</p></div></div>;
  }

  if (needsSetup) {
    return (
      <FirstRunScreen
        onDone={(s) => {
          setNeedsSetup(false);
          setSession(s);
          loadSettings();
          toast(`Welcome, ${s.display_name}.`);
        }}
      />
    );
  }

  if (!session) {
    return (
      <LoginScreen
        storeName={settings?.store_name ?? "Store POS"}
        deviceName={settings?.device_name ?? ""}
        onSignedIn={(s) => {
          setSession(s);
          lastActivity.current = Date.now();
          loadSettings();
        }}
      />
    );
  }

  const isAdmin = session.role === "admin";

  /// Anything that would take the person off Settings goes through here. With
  /// nothing unsaved it just happens; otherwise they are asked first, because
  /// typing a new store name and losing it to a stray click is infuriating.
  const leaveSettings = (go: () => void) => {
    if (tab === "settings" && settingsDirty) setLeaving({ go });
    else go();
  };

  /// Clicking the tab you are already on is not leaving, so it must not ask.
  /// (It used to, and answering "leave" then cleared the warning flag while
  /// the edits were still there, quietly switching the guard off.)
  const goTab = (next: Tab) => {
    if (next === tab) return;
    leaveSettings(() => {
      setSettingsPaneReq(null); // a plain tab click opens Settings at its usual pane
      setTab(next);
    });
  };

  /// Status bar → "N need attention" → Settings, Cloud sync pane, where the
  /// list of refused changes lives (admins only; cashiers are told to ask one).
  const openSyncAttention = () => {
    setSettingsPaneReq({ pane: "cloud", n: Date.now() });
    if (tab !== "settings") setTab("settings");
  };

  return (
    <div className="app">
      {/* Unmissable while on the test cloud project, so test sales are never mistaken for real ones. */}
      {syncEnv === "test" && (
        <div className="test-strip">TEST MODE: sales on this {deviceWord()} go to the test cloud project</div>
      )}
      <header className="topbar">
        <div className="brand">{settings?.store_name ?? "Store POS"}</div>
        <nav className="tabs">
          <button className={tab === "cashier" ? "tab active" : "tab"} onClick={() => goTab("cashier")}>
            Cashier
          </button>
          {isAdmin && (
            <>
              <button
                className={tab === "inventory" ? "tab active" : "tab"}
                onClick={() => {
                  setInventorySearch("");
                  setInventoryArchived(false);
                  goTab("inventory");
                }}
              >
                Inventory
              </button>
              <button
                className={tab === "analytics" ? "tab active" : "tab"}
                onClick={() => {
                  // Opening Analytics by hand means the usual period, not
                  // whatever Inventory last asked for. Without this the screen
                  // opened on Today for the rest of the session.
                  setAnalyticsToday(0);
                  goTab("analytics");
                }}
              >
                Analytics
              </button>
              <button className={tab === "activity" ? "tab active" : "tab"} onClick={() => goTab("activity")}>
                Activity
              </button>
              <button className={tab === "staff" ? "tab active" : "tab"} onClick={() => goTab("staff")}>
                Staff
              </button>
              <button className={tab === "settings" ? "tab active" : "tab"} onClick={() => goTab("settings")}>
                Settings
              </button>
            </>
          )}
        </nav>
        <div className="topbar-right">
          <SyncBar onEnv={setSyncEnv} isAdmin={isAdmin} onOpenAttention={openSyncAttention} />
          <UserMenu
            session={session}
            deviceName={settings?.device_name ?? ""}
            onAccount={() => setAccountModal(true)}
            onMySales={() => setSalesModal(true)}
            onChangePin={() => setPinModal(true)}
            onLock={() => leaveSettings(() => void signOut("manual_lock"))}
            onLogout={() => leaveSettings(() => void signOut("logout"))}
          />
        </div>
      </header>

      <main className="screen">
        {tab === "cashier" && <CashierScreen session={session} />}
        {tab === "inventory" && isAdmin && (
          <InventoryScreen
            session={session}
            initialSearch={inventorySearch}
            initialShowArchived={inventoryArchived}
            onTodaysSales={() => {
              setAnalyticsToday((n) => n + 1);
              goTab("analytics");
            }}
          />
        )}
        {tab === "analytics" && isAdmin && (
          <AnalyticsScreen
            session={session}
            startOnToday={analyticsToday}
            onOpenItem={(name, archived) => {
              setInventorySearch(name);
              setInventoryArchived(archived);
              goTab("inventory");
            }}
          />
        )}
        {tab === "activity" && isAdmin && <ActivityScreen session={session} />}
        {tab === "staff" && isAdmin && <StaffScreen session={session} />}
        {tab === "settings" && isAdmin && (
          <SettingsScreen
            session={session}
            onSaved={loadSettings}
            theme={theme}
            onTheme={setTheme}
            onDirty={setSettingsDirty}
            paneRequest={settingsPaneReq}
          />
        )}
      </main>

      {pinModal && (
        <ChangePinModal
          session={session}
          onClose={() => {
            setPinModal(false);
            focusScanInput();
          }}
        />
      )}
      {accountModal && (
        <AccountModal
          session={session}
          deviceName={settings?.device_name ?? ""}
          storeName={settings?.store_name ?? ""}
          onClose={() => {
            setAccountModal(false);
            focusScanInput();
          }}
        />
      )}
      {leaving && tab === "settings" && (
        <Modal title="Leave without saving?" onClose={() => setLeaving(null)}>
          <p>
            Your changes in Settings have not been saved yet. Leaving now throws them away.
          </p>
          <div className="modal-actions">
            <button className="btn" onClick={() => setLeaving(null)}>Keep editing</button>
            <button
              className="btn btn-danger"
              onClick={() => {
                const { go } = leaving;
                setLeaving(null);
                // The flag is NOT cleared here: Settings clears it itself when
                // it unmounts. Clearing it from the outside would switch the
                // guard off in any case where the screen stays on screen.
                go();
              }}
            >
              Leave without saving
            </button>
          </div>
        </Modal>
      )}
      {salesModal && (
        <MySalesModal
          session={session}
          onClose={() => {
            setSalesModal(false);
            focusScanInput();
          }}
        />
      )}
    </div>
  );
}

/// The name badge in the top bar, and the menu it opens. Everything here is
/// about the person signed in on this PC, so a cashier sees the same list as
/// an admin — nothing in it reaches another person's data.
function UserMenu({
  session,
  deviceName,
  onAccount,
  onMySales,
  onChangePin,
  onLock,
  onLogout,
}: {
  session: Session;
  deviceName: string;
  onAccount: () => void;
  onMySales: () => void;
  onChangePin: () => void;
  onLock: () => void;
  onLogout: () => void;
}) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);

  // Close on a click anywhere else, or on Escape, so the menu can never sit
  // open over the till and swallow a barcode scan.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (wrap.current && !wrap.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        focusScanInput();
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const pick = (run: () => void) => () => {
    setOpen(false);
    run();
  };

  // Clicking the badge or an item must not move focus off the scan box, or a
  // scan made with the menu open would be typed into a button — and its
  // trailing Enter would press that button.
  const keepFocus = (e: ReactMouseEvent) => e.preventDefault();

  return (
    <div className="user-menu" ref={wrap}>
      <button
        className={open ? "who who-open" : "who"}
        onClick={() => setOpen((v) => !v)}
        onMouseDown={keepFocus}
        aria-haspopup="menu"
        aria-expanded={open}
        title="Your account"
      >
        {session.display_name}
        <span className="who-role">
          {session.role} · {deviceName}
        </span>
      </button>
      {open && (
        <div className="user-menu-pop" role="menu">
          <button className="user-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onAccount)}>
            Account details
          </button>
          <button className="user-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onMySales)}>
            My sales today
          </button>
          <button className="user-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onChangePin)}>
            Change my PIN
          </button>
          <div className="user-menu-sep" />
          <button className="user-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onLock)}>
            Lock screen
          </button>
          <button className="user-menu-item" role="menuitem" onMouseDown={keepFocus} onClick={pick(onLogout)}>
            Log out
          </button>
        </div>
      )}
    </div>
  );
}

function AccountModal({
  session,
  deviceName,
  storeName,
  onClose,
}: {
  session: Session;
  deviceName: string;
  storeName: string;
  onClose: () => void;
}) {
  const [version, setVersion] = useState("");
  useEffect(() => {
    appVersion().then(setVersion).catch(() => setVersion(""));
  }, []);

  const rows: [string, string][] = [
    ["Name", session.display_name],
    ["Username", session.username],
    ["Role", session.role === "admin" ? "Admin" : "Cashier"],
    ["Store", storeName],
    [`This ${deviceWord()}`, deviceName],
    ["App version", version || "…"],
  ];

  return (
    <Modal title="Account details" onClose={onClose}>
      <dl className="detail-list">
        {rows.map(([label, value]) => (
          <div className="detail-row" key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <p className="muted">
        To change your name, username or role, ask an admin — those live on the Staff screen.
      </p>
      <div className="modal-actions">
        <button className="btn btn-primary" onClick={onClose}>Close</button>
      </div>
    </Modal>
  );
}

function MySalesModal({ session, onClose }: { session: Session; onClose: () => void }) {
  const [data, setData] = useState<MySalesToday | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    mySalesToday(session.user_id)
      .then(setData)
      .catch((e) => setError(String(e)));
  }, [session.user_id]);

  return (
    <Modal title="My sales today" onClose={onClose}>
      {error && <p className="alert-row alert-danger">{error}</p>}
      {!data && !error && <p className="muted">Loading…</p>}
      {data && (
        <>
          <p className="muted">
            {data.display_name} · {data.local_date}. Your own sales on every PC, not the
            whole store's.
          </p>
          <div className="stat-row">
            <div className="stat">
              <span className="stat-label">Sales</span>
              <strong className="stat-value">{fmtMoney(data.sales_centavos)}</strong>
            </div>
            <div className="stat">
              <span className="stat-label">Transactions</span>
              <strong className="stat-value">{data.sales_count}</strong>
            </div>
          </div>
          <dl className="detail-list">
            <div className="detail-row">
              <dt>Cash</dt>
              <dd>{fmtMoney(data.cash_centavos)}</dd>
            </div>
            <div className="detail-row">
              <dt>GCash</dt>
              <dd>{fmtMoney(data.gcash_centavos)}</dd>
            </div>
            <div className="detail-row">
              <dt>Discounts given</dt>
              <dd>{fmtMoney(data.discount_centavos)}</dd>
            </div>
            <div className="detail-row">
              <dt>Voided</dt>
              <dd>
                {data.voided_count} ({fmtMoney(data.voided_centavos)})
              </dd>
            </div>
          </dl>
          <p className="muted">Voided sales are not counted in the totals above.</p>
        </>
      )}
      <div className="modal-actions">
        <button className="btn btn-primary" onClick={onClose}>Close</button>
      </div>
    </Modal>
  );
}

function ChangePinModal({ session, onClose }: { session: Session; onClose: () => void }) {
  const toast = useToast();
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [next2, setNext2] = useState("");
  // The current PIN may be an older 4- or 5-digit one; only the new one must be 6.
  const ok = current.length >= 4 && newPinProblem(next, next2) === null;

  return (
    <Modal title="Change my PIN" onClose={onClose}>
      <p className="muted">
        Signed in as <strong>{session.display_name}</strong>. Your current PIN is required so a counter
        left unattended cannot be taken over.
      </p>
      <label className="field">
        Current PIN
        <input
          type="password"
          inputMode="numeric"
          value={current}
          onChange={(e) => setCurrent(e.target.value.replace(/\D/g, "").slice(0, 6))}
          autoFocus
        />
      </label>
      <NewPinFields
        pin={next}
        pin2={next2}
        onPin={setNext}
        onPin2={setNext2}
        label="New 6-digit PIN"
      />
      <div className="modal-actions">
        <button className="btn" onClick={onClose}>Cancel</button>
        <button
          className="btn btn-primary"
          disabled={!ok}
          onClick={async () => {
            try {
              await changePin(session.user_id, current, next);
              toast("Your PIN has been changed.");
              onClose();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Change PIN
        </button>
      </div>
    </Modal>
  );
}
