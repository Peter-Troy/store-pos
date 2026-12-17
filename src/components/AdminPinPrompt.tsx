// "An admin must approve this." Used for voids.
//
// The brief requires an admin PIN typed on the same PC, and it must work with
// no internet — which it does, because the PIN is checked against this PC's
// own database.

import { useEffect, useState } from "react";
import { listLoginUsers } from "../api";
import { LoginUser } from "../types";
import { Modal } from "./ui";
import { PinPad } from "./PinPad";
import { deviceWord } from "../platform";

export function AdminPinPrompt(props: {
  title: string;
  /** One line explaining what the admin is approving. */
  explanation: string;
  /** Pre-select this admin (usually whoever is signed in). */
  defaultAdminId?: string;
  busy?: boolean;
  onCancel: () => void;
  onConfirm: (adminId: string, pin: string) => void;
}) {
  const [admins, setAdmins] = useState<LoginUser[]>([]);
  const [adminId, setAdminId] = useState(props.defaultAdminId ?? "");
  const [pin, setPin] = useState("");

  useEffect(() => {
    listLoginUsers().then((users) => {
      const onlyAdmins = users.filter((u) => u.role === "admin");
      setAdmins(onlyAdmins);
      setAdminId((cur) => cur || onlyAdmins[0]?.id || "");
    });
  }, []);

  const canSubmit = !!adminId && pin.length >= 4 && !props.busy;
  const submit = () => {
    if (!canSubmit) return;
    const typed = pin;
    // Clear straight away: on success this prompt closes anyway, and on a
    // wrong PIN the admin can simply type again without deleting the old one.
    setPin("");
    props.onConfirm(adminId, typed);
  };

  return (
    <Modal title={props.title} onClose={props.onCancel}>
      <p className="muted">{props.explanation}</p>

      {admins.length === 0 && (
        <p className="alert-row alert-danger">
          No admin account has a PIN set, so this cannot be approved on this {deviceWord()}.
        </p>
      )}

      {admins.length > 1 && (
        <label className="field">
          Approving admin
          <select value={adminId} onChange={(e) => setAdminId(e.target.value)}>
            {admins.map((a) => (
              <option key={a.id} value={a.id}>
                {a.display_name}
              </option>
            ))}
          </select>
        </label>
      )}
      {admins.length === 1 && (
        <p className="field">
          Approving admin: <strong>{admins[0].display_name}</strong>
        </p>
      )}

      <PinPad value={pin} onChange={setPin} onSubmit={submit} disabled={props.busy} />

      <div className="modal-actions">
        <button className="btn" onClick={props.onCancel}>Cancel</button>
        <button className="btn btn-primary btn-big" disabled={!canSubmit} onClick={submit}>
          {props.busy ? "Checking…" : "Approve"}
        </button>
      </div>
    </Modal>
  );
}
