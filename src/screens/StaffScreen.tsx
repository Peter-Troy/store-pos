// Staff accounts, admin only.
//
// There is no delete button on purpose: old receipts and the activity log
// must keep naming who made each sale. Deactivating stops someone logging in
// anywhere while leaving the history honest.

import { useCallback, useEffect, useState } from "react";
import { activeSessions, listStaff, resetPin, saveStaff, setStaffActive } from "../api";
import { Modal, useToast } from "../components/ui";
import { NewPinFields, newPinProblem } from "../components/NewPinFields";
import { ActiveSession, Session, StaffRow } from "../types";
import { PER_PAGE, Pager, usePaged } from "../components/Pager";
import { isTablet } from "../platform";

/** When someone last logged in. The tablet gets the short form ("23 Nov, 5:49 PM")
 *  so the table fits an 8-inch screen; the PC keeps the full date and time. */
function lastLogin(utc: string | null): string {
  if (!utc) return "never";
  const d = new Date(utc);
  return isTablet()
    ? d.toLocaleString(undefined, { day: "numeric", month: "short", hour: "numeric", minute: "2-digit" })
    : d.toLocaleString();
}

export default function StaffScreen({ session }: { session: Session }) {
  const toast = useToast();
  const [staff, setStaff] = useState<StaffRow[]>([]);
  const [sessions, setSessions] = useState<ActiveSession[]>([]);
  const [editing, setEditing] = useState<StaffRow | "new" | null>(null);
  const [resetting, setResetting] = useState<StaffRow | null>(null);
  const [deactivating, setDeactivating] = useState<StaffRow | null>(null);

  const refresh = useCallback(() => {
    listStaff(session.user_id).then(setStaff).catch((e) => toast(String(e), "error"));
    activeSessions(session.user_id).then(setSessions).catch(() => setSessions([]));
  }, [session.user_id, toast]);
  useEffect(refresh, [refresh]);
  const paged = usePaged(staff, PER_PAGE.staff);

  return (
    <section className="panel">
      <div className="toolbar">
        <h3 className="grow" style={{ margin: 0 }}>Staff accounts</h3>
        <button className="btn btn-primary" onClick={() => setEditing("new")}>
          + Add staff
        </button>
      </div>

      <table className="table">
        <thead>
          <tr>
            <th>Name</th><th>Username</th><th>Role</th><th>Last login</th><th>Status</th><th></th>
          </tr>
        </thead>
        <tbody>
          {paged.rows.map((s) => (
            <tr key={s.id} className={s.active ? "" : "row-archived"}>
              <td>
                {s.display_name}
                {s.id === session.user_id && <span className="badge">you</span>}
              </td>
              <td>{s.username}</td>
              <td>{s.role}</td>
              <td>{lastLogin(s.last_login_at_utc)}</td>
              <td>
                {!s.active && <span className="badge">deactivated</span>}
                {s.active && !s.has_pin && <span className="badge badge-warn">no PIN yet</span>}
                {s.active && s.has_pin && <span className="badge badge-ok">active</span>}
              </td>
              <td className="row-actions">
                <button className="btn btn-small" onClick={() => setEditing(s)}>Edit</button>
                <button className="btn btn-small" onClick={() => setResetting(s)}>
                  {s.has_pin ? "Reset PIN" : "Set PIN"}
                </button>
                {s.active ? (
                  <button
                    className="btn btn-small btn-danger"
                    disabled={s.id === session.user_id}
                    title={s.id === session.user_id ? "You cannot deactivate yourself" : ""}
                    onClick={() => setDeactivating(s)}
                  >
                    Deactivate
                  </button>
                ) : (
                  <button
                    className="btn btn-small"
                    onClick={async () => {
                      try {
                        await setStaffActive(session.user_id, s.id, true, null);
                        toast(`${s.display_name} can log in again.`);
                        refresh();
                      } catch (e) {
                        toast(String(e), "error");
                      }
                    }}
                  >
                    Reactivate
                  </button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pager paged={paged} what="staff" />
      {/* On the PC this is a hover note on the greyed-out button; a finger cannot hover. */}
      {isTablet() && (
        <p className="muted">Your own account cannot be deactivated here; another admin has to do it.</p>
      )}

      <h3>Signed in right now</h3>
      <p className="muted">
        {isTablet()
          ? "Every counter this tablet has synced with. Another counter's entry is as fresh as its last sync."
          : "Every PC this one has synced with. Another PC's entry is as fresh as its last sync."}
      </p>
      {sessions.length === 0 && <p className="muted">Nobody.</p>}
      {sessions.map((s) => (
        <div key={s.user_id + s.started_at_utc} className="alert-row">
          {s.display_name} ({s.role}) on {s.device_name} — since{" "}
          {new Date(s.started_at_utc).toLocaleString()}
        </div>
      ))}

      {editing && (
        <StaffEditModal
          staff={editing === "new" ? null : editing}
          actorId={session.user_id}
          onClose={() => setEditing(null)}
          onSaved={() => { setEditing(null); refresh(); }}
        />
      )}
      {resetting && (
        <PinModal
          title={`${resetting.has_pin ? "Reset" : "Set"} PIN for ${resetting.display_name}`}
          note={`They can change it themselves afterwards by ${isTablet() ? "tapping" : "clicking"} their name at the top of the screen.`}
          onClose={() => setResetting(null)}
          onConfirm={async (newPin) => {
            try {
              await resetPin(session.user_id, resetting.id, newPin);
              toast(`PIN updated for ${resetting.display_name}.`);
              setResetting(null);
              refresh();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        />
      )}
      {deactivating && (
        <DeactivateModal
          staff={deactivating}
          onClose={() => setDeactivating(null)}
          onConfirm={async (reason) => {
            try {
              await setStaffActive(session.user_id, deactivating.id, false, reason);
              toast(`${deactivating.display_name} can no longer log in.`);
              setDeactivating(null);
              refresh();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        />
      )}
    </section>
  );
}

function StaffEditModal(props: {
  staff: StaffRow | null;
  actorId: string;
  onClose: () => void;
  onSaved: () => void;
}) {
  const toast = useToast();
  const s = props.staff;
  const [displayName, setDisplayName] = useState(s?.display_name ?? "");
  const [username, setUsername] = useState(s?.username ?? "");
  const [role, setRole] = useState<"admin" | "cashier">(s?.role ?? "cashier");
  const [pin, setPin] = useState("");
  const [pin2, setPin2] = useState("");

  // On edit, leaving the PIN boxes empty means "leave their PIN alone".
  const pinGiven = pin.length > 0 || pin2.length > 0;
  const ready = displayName.trim() && username.trim() && newPinProblem(pin, pin2, !!s) === null;

  return (
    <Modal title={s ? `Edit ${s.display_name}` : "Add staff"} onClose={props.onClose}>
      <div className="field-row">
        <label className="field">
          Name
          <input value={displayName} onChange={(e) => setDisplayName(e.target.value)} autoFocus />
        </label>
        <label className="field">
          Username
          <input value={username} onChange={(e) => setUsername(e.target.value.toLowerCase())} />
        </label>
      </div>
      <label className="field">
        Role
        <select value={role} onChange={(e) => setRole(e.target.value as "admin" | "cashier")}>
          <option value="cashier">Cashier — can only use the counter</option>
          <option value="admin">Admin — items, prices, stock, voids, staff</option>
        </select>
      </label>

      <NewPinFields
        pin={pin}
        pin2={pin2}
        onPin={setPin}
        onPin2={setPin2}
        optional={!!s}
        label={s ? "New 6-digit PIN (leave empty to keep)" : "6-digit PIN"}
      />

      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        <button
          className="btn btn-primary"
          disabled={!ready}
          onClick={async () => {
            try {
              await saveStaff({
                id: s?.id ?? null,
                display_name: displayName.trim(),
                username: username.trim(),
                role,
                pin: pinGiven ? pin : null,
                actor_id: props.actorId,
              });
              toast(s ? "Staff updated." : "Staff added.");
              props.onSaved();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Save
        </button>
      </div>
    </Modal>
  );
}

function PinModal(props: {
  title: string;
  note: string;
  onClose: () => void;
  onConfirm: (pin: string) => void;
}) {
  const [pin, setPin] = useState("");
  const [pin2, setPin2] = useState("");
  const ok = newPinProblem(pin, pin2) === null;
  return (
    <Modal title={props.title} onClose={props.onClose}>
      <p className="muted">{props.note}</p>
      <NewPinFields
        pin={pin}
        pin2={pin2}
        onPin={setPin}
        onPin2={setPin2}
        label="New 6-digit PIN"
        autoFocus
      />
      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        <button className="btn btn-primary" disabled={!ok} onClick={() => props.onConfirm(pin)}>
          Save PIN
        </button>
      </div>
    </Modal>
  );
}

function DeactivateModal(props: {
  staff: StaffRow;
  onClose: () => void;
  onConfirm: (reason: string) => void;
}) {
  const [reason, setReason] = useState("");
  return (
    <Modal title={`Deactivate ${props.staff.display_name}?`} onClose={props.onClose}>
      <p className="muted">
        They will not be able to log in on any {isTablet() ? "PC or tablet" : "PC"}. Their past sales and log entries stay exactly as
        they are — that is why accounts are deactivated instead of deleted. You can reactivate them
        at any time.
      </p>
      <label className="field">
        Reason (optional)
        <input
          value={reason}
          onChange={(e) => setReason(e.target.value)}
          placeholder='e.g. "Resigned"'
          autoFocus
        />
      </label>
      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        <button className="btn btn-danger" onClick={() => props.onConfirm(reason.trim())}>
          Deactivate
        </button>
      </div>
    </Modal>
  );
}
