// Settings: store name (for receipts), this PC's name and receipt prefix,
// paper width, printer choice with a test print, the idle lock, and (from
// Step 4) cloud sync, the PC list and backups.

import { useEffect, useState } from "react";
import {
  appVersion, getSettings, getStartWithWindows, listPrinters, saveSettings,
  setStartWithWindows, setTheme, testPrint,
} from "../api";
import { useToast } from "../components/ui";
import CloudSettings from "../components/CloudSettings";
import UpdatesPane from "../components/UpdatesPane";
import { TestShopPanel } from "../components/TestMode";
import { useTestMode } from "../testMode";
import { ThemeChoice } from "../theme";
import { Session, Settings } from "../types";
import { deviceWord, isTablet } from "../platform";

type Pane = "test" | "store" | "appearance" | "printer" | "cloud" | "backups" | "updates";
export type SettingsPane = Pane;

const PANES: [Pane, string][] = [
  ["store", "Store & this PC"],
  ["appearance", "Appearance"],
  ["printer", "Receipt printer"],
  ["cloud", "Cloud sync"],
  ["backups", "Backups"],
  ["updates", "Updates"],
];

/// The sections whose fields wait for the Save button. Appearance, cloud and
/// backups act the moment you touch them, so they never show an unsaved mark.
/// Which fields belong to which section, so the mark beside a section name
/// means that section really is holding something unsaved. Appearance, cloud
/// and backups act the moment they are touched and so never appear here.
const PANE_FIELDS: Partial<Record<Pane, (keyof Settings)[]>> = {
  store: [
    "store_name", "device_name", "receipt_prefix",
    "idle_lock_minutes", "sync_interval_minutes", "backup_dir",
  ],
  printer: ["printer_name", "paper_width"],
};

export default function SettingsScreen(props: {
  session: Session;
  onSaved: () => void;
  theme: ThemeChoice;
  onTheme: (t: ThemeChoice) => void;
  /// Tells the app shell whether leaving this screen would throw work away,
  /// so it can ask first instead of silently losing it.
  onDirty: (dirty: boolean) => void;
  /// Open a given pane, asked for from outside (the status bar's "needs
  /// attention" link). A new `n` means a new request, even for the same pane.
  paneRequest?: { pane: Pane; n: number } | null;
}) {
  const toast = useToast();
  const testMode = useTestMode();
  const [s, setS] = useState<Settings | null>(null);
  /// What was last read from the engine. Comparing against it is what decides
  /// whether there is anything to save, so the Save bar cannot lie.
  const [saved, setSaved] = useState<Settings | null>(null);
  const [printers, setPrinters] = useState<string[]>([]);
  const [version, setVersion] = useState("");
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [pane, setPane] = useState<Pane>(props.paneRequest?.pane ?? "store");
  const requested = props.paneRequest;
  useEffect(() => {
    if (requested) setPane(requested.pane);
  }, [requested]);

  const loadPrinters = () =>
    listPrinters().then(setPrinters).catch((e) => toast(String(e), "error"));

  useEffect(() => {
    getSettings().then((loaded) => {
      setS(loaded);
      setSaved(loaded);
    });
    loadPrinters();
    appVersion().then(setVersion).catch(() => setVersion(""));
    getStartWithWindows().then(setAutostart).catch(() => setAutostart(null));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Worked out before the early return, because hooks must not be skipped.
  const dirty = s !== null && saved !== null && JSON.stringify(s) !== JSON.stringify(saved);
  const { onDirty } = props;
  useEffect(() => onDirty(dirty), [dirty, onDirty]);
  // Leaving for any reason clears the flag, or the warning would follow the
  // app around after this screen is gone.
  useEffect(() => () => onDirty(false), [onDirty]);

  if (!s) return <section className="panel"><p className="muted">Loading…</p></section>;
  const set = (patch: Partial<Settings>) => setS({ ...s, ...patch });
  const paneDirty = (id: Pane) =>
    saved !== null && (PANE_FIELDS[id] ?? []).some((f) => s[f] !== saved[f]);

  const save = async () => {
    try {
      await saveSettings({ ...s, actor_id: props.session.user_id });
      // Read back what the engine actually stored rather than assuming it kept
      // every value as typed. If it tidies something up, the screen shows the
      // tidied value instead of quietly claiming the typed one was saved.
      const stored = await getSettings();
      setS(stored);
      setSaved(stored);
      toast("Settings saved.");
      props.onSaved();
    } catch (e) {
      toast(String(e), "error");
    }
  };

  return (
    <div className="settings-layout">
      <nav className="settings-nav" aria-label="Settings sections">
        {(testMode ? [["test", "Test shop"] as [Pane, string], ...PANES] : PANES).map(([id, label]) => (
          <button
            key={id}
            className={pane === id ? "settings-nav-item on" : "settings-nav-item"}
            aria-current={pane === id ? "page" : undefined}
            onClick={() => setPane(id)}
          >
            {/* The side-menu names are fixed above, so the one that says "this PC"
                is worded here, when it is drawn, for the device it is on. */}
            {id === "store" ? `Store & this ${deviceWord()}` : label}
            {/* Edits are kept while you move between sections, so say which
                section is still holding something unsaved. */}
            {paneDirty(id) && <span className="dot" aria-label="unsaved" />}
          </button>
        ))}
      </nav>

      <section className="panel settings settings-pane">
        {pane === "test" && <TestShopPanel actorId={props.session.user_id} />}
        {pane === "store" && StorePane(s)}
        {pane === "appearance" && AppearancePane()}
        {pane === "printer" && PrinterPane(s)}
        {pane === "cloud" &&
          (testMode ? (
            <>
              <h3>Cloud sync</h3>
              <p className="muted">
                The test shop never connects to the cloud, so nothing made here can reach your real shop or your other
                PCs. Cloud sync is set up from the real shop.
              </p>
            </>
          ) : (
            <CloudSettings session={props.session} section="cloud" />
          ))}
        {pane === "backups" && <CloudSettings session={props.session} section="backups" />}
        {pane === "updates" && <UpdatesPane />}
      </section>

      {/* Only ever on screen when something really is unsaved. */}
      {dirty && (
        <div className="save-bar" role="status">
          <span>Unsaved changes</span>
          <button className="btn" onClick={() => setS(saved)}>Discard</button>
          <button className="btn btn-primary" onClick={save}>Save settings</button>
        </div>
      )}
    </div>
  );

  // The panes are written as plain functions, not components, so that typing
  // in a field never remounts the input and steals the cursor.
  function StorePane(cfg: Settings) {
    return (
      <>
      <h3>Store</h3>
      <label className="field">
        Store name (printed on every receipt)
        <input value={cfg.store_name} onChange={(e) => set({ store_name: e.target.value })} />
      </label>

      <h3>This {deviceWord()}</h3>
      <div className="field-row">
        <label className="field">
          {isTablet() ? "Tablet" : "PC"} name
          <input value={cfg.device_name} onChange={(e) => set({ device_name: e.target.value })} />
        </label>
        <label className="field">
          Receipt prefix (unique to this {deviceWord()})
          <input value={cfg.receipt_prefix} onChange={(e) => set({ receipt_prefix: e.target.value })} />
        </label>
      </div>
      <label className="field">
        Lock the counter after sitting idle for (minutes, 0 = never)
        <input
          inputMode="numeric"
          value={cfg.idle_lock_minutes}
          onChange={(e) => set({ idle_lock_minutes: e.target.value.replace(/\D/g, "") })}
        />
      </label>
      <p className="muted">
        When the lock triggers, whoever is working just types their PIN again. An unfinished cart is
        kept and comes back after login.
      </p>
      <div className="field-row">
        <label className="field">
          Check the cloud / retry when offline every (1 to 5 minutes)
          <select
            value={cfg.sync_interval_minutes}
            onChange={(e) => set({ sync_interval_minutes: e.target.value })}
          >
            {["1", "2", "3", "4", "5"].map((m) => (
              <option key={m} value={m}>{m} min</option>
            ))}
          </select>
        </label>
        {testMode ? (
          // The engine ignores the folder setting in the test shop, so its
          // backups can never land among the real shop's.
          <p className="field muted">
            {isTablet()
              ? "Backups are kept in the test shop's own folder on this tablet."
              : "Backups go to C:\\StorePOS-TEST\\backups in the test shop."}
          </p>
        ) : isTablet() ? (
          // A typed path means little on Android; choosing a folder that survives
          // an uninstall comes with T7-11. Until then the tablet just shows it.
          <p className="field muted">
            Backups are kept in Store POS's own folder on this tablet:{" "}
            <span className="path-text">{cfg.backup_dir}</span>
          </p>
        ) : (
          <label className="field">
            Backup folder
            <input value={cfg.backup_dir} onChange={(e) => set({ backup_dir: e.target.value })} />
          </label>
        )}
      </div>
      {/* Start-up is the real shop's business; the engine refuses it here too.
          Android has no "start with Windows", so the tablet never shows the row. */}
      {!testMode && !isTablet() && <label className="check-row">
        <input
          type="checkbox"
          checked={autostart === true}
          disabled={autostart === null}
          onChange={async (e) => {
            const want = e.target.checked;
            try {
              await setStartWithWindows(props.session.user_id, want);
              setAutostart(want);
              toast(want ? "Store POS will open when Windows starts." : "Store POS will no longer open by itself.");
            } catch (err) {
              toast(String(err), "error");
            }
          }}
        />
        Open Store POS automatically when this PC starts
        <em className="saved-now">saved straight away</em>
      </label>}
      {/* Android has no single-copy guard or start-up lock; screen pinning keeps a
          cashier inside the app instead. Full written setup: T7-15. */}
      {isTablet() && (
        <>
          <h3>Keep cashiers inside the app</h3>
          <p className="muted">Stops cashiers leaving Store POS to use other apps. Set it up once, in the tablet's own Settings:</p>
          <ol className="muted">
            <li>Give the tablet a screen lock (a PIN) if it has none.</li>
            <li>
              Open <strong>Security</strong> → <strong>App pinning</strong> (if you cannot find it, search the
              Settings for "pin"). Turn it on, and turn on <strong>Ask for PIN before unpinning</strong>.
            </li>
            <li>Open Store POS. Swipe up from the bottom and hold to see the open apps, tap the Store POS icon, then tap <strong>Pin</strong>.</li>
          </ol>
          <p className="muted">From then on, leaving Store POS needs the tablet's screen-lock PIN.</p>
        </>
      )}
      <p className="muted">Store POS version {version || "unknown"} on this {deviceWord()}. New versions: Settings → Updates.</p>
      </>
    );
  }

  function AppearancePane() {
    return (
      <>
      <h3>Appearance <em className="saved-now">saved straight away</em></h3>
      <p className="muted">
        How this {deviceWord()} looks. Each {deviceWord()} is set on its own, so a bright counter and a dim back room can differ.
        It changes nothing about how the app works, and the printed receipt is unaffected.
      </p>
      <div className="theme-choices">
        {([
          ["light", "Light", "Best in a bright store", <span key="l" className="theme-swatch sw-light"><i /><u><s /><s /></u></span>],
          ["dark", "Dark", "Easier on the eyes in a dim room", <span key="d" className="theme-swatch sw-dark"><i /><u><s /><s /></u></span>],
          [
            "match",
            isTablet() ? "Match the tablet" : "Match Windows",
            isTablet() ? "Follows the tablet's own setting" : "Follows this PC's own setting",
            (
            <span key="m" className="theme-swatch sw-match">
              <span className="theme-swatch sw-light" style={{ border: 0, borderRadius: 0 }}><i /><u><s /><s /></u></span>
              <span className="theme-swatch sw-dark" style={{ border: 0, borderRadius: 0 }}><i /><u><s /><s /></u></span>
            </span>
          )],
        ] as const).map(([value, label, hint, swatch]) => (
          <button
            key={value}
            type="button"
            className={"theme-choice" + (props.theme === value ? " on" : "")}
            aria-pressed={props.theme === value}
            onClick={async () => {
              const before = props.theme;
              props.onTheme(value); // show it at once; the engine confirms next
              try {
                await setTheme(props.session.user_id, value);
              } catch (e) {
                props.onTheme(before);
                toast(String(e), "error");
              }
            }}
          >
            {swatch}
            <b>{label}</b>
            <span className="muted" style={{ fontSize: 13 }}>{hint}</span>
          </button>
        ))}
      </div>
      </>
    );
  }

  function PrinterPane(cfg: Settings) {
    // The tablet has no Windows printer list (it is always empty there) and
    // cannot print yet. Network printing (printer address) arrives in T7-09;
    // until then it shows a plain note and keeps only the paper width.
    if (isTablet()) {
      return (
        <>
        <h3>Receipt printer</h3>
        <p className="alert-row alert-warn">
          This tablet cannot print receipts yet. Sales are saved as normal, and each sale's receipt can be viewed
          on screen. Printing to a network printer is coming first, then Bluetooth.
        </p>
        <label className="field">
          Paper width
          <select value={cfg.paper_width} onChange={(e) => set({ paper_width: e.target.value as "58" | "80" })}>
            <option value="58">58 mm (32 characters)</option>
            <option value="80">80 mm (48 characters)</option>
          </select>
        </label>
        <p className="muted">Used once printing from the tablet is added.</p>
        </>
      );
    }
    return (
      <>
      <h3>Receipt printer</h3>
      <div className="field-row">
        <label className="field">
          Printer
          <select value={cfg.printer_name} onChange={(e) => set({ printer_name: e.target.value })}>
            <option value="">— choose a printer —</option>
            {printers.map((p) => (
              <option key={p} value={p}>{p}</option>
            ))}
          </select>
        </label>
        <label className="field">
          Paper width
          <select value={cfg.paper_width} onChange={(e) => set({ paper_width: e.target.value as "58" | "80" })}>
            <option value="58">58 mm (32 characters)</option>
            <option value="80">80 mm (48 characters)</option>
          </select>
        </label>
      </div>
      <div className="toolbar">
        <button className="btn" onClick={loadPrinters}>Refresh printer list</button>
        <button
          className="btn"
          disabled={!cfg.printer_name}
          onClick={async () => {
            try {
              await testPrint(props.session.user_id, cfg.printer_name, cfg.paper_width);
              toast("Test slip sent — check the printer.");
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Test print
        </button>
      </div>
      <p className="muted">
        A test slip prints a few lines so you can check the paper width and that the printer answers.
        It is not a receipt and is not recorded as a sale.
      </p>
      </>
    );
  }
}
