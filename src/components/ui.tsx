// Small shared UI pieces: modal dialog and toast messages.

import { ReactNode, createContext, useCallback, useContext, useEffect, useRef, useState } from "react";

// How many dialogs are open right now. Screens use this to switch their
// keyboard shortcuts off while a dialog is in front of them.
let openModals = 0;
export const isModalOpen = () => openModals > 0;
/** How many dialogs are open right now (the cashier screen needs "only the receipt"). */
export const openModalCount = () => openModals;

export function Modal(props: {
  title: string;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
}) {
  const onClose = useRef(props.onClose);
  onClose.current = props.onClose;

  // Esc closes the dialog, the same as its ✕ button.
  useEffect(() => {
    openModals += 1;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose.current();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      openModals -= 1;
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  return (
    <div className="modal-backdrop" onMouseDown={(e) => e.target === e.currentTarget && props.onClose()}>
      <div className={"modal" + (props.wide ? " modal-wide" : "")} role="dialog" aria-modal="true" aria-label={props.title}>
        <div className="modal-head">
          <h2>{props.title}</h2>
          <button className="btn btn-ghost" onClick={props.onClose} aria-label="Close">✕</button>
        </div>
        <div className="modal-body">{props.children}</div>
      </div>
    </div>
  );
}

// ---- Toasts (brief messages, e.g. "Item not found") -----------------------

interface ToastMsg { id: number; text: string; kind: "info" | "error" }
const ToastCtx = createContext<(text: string, kind?: "info" | "error") => void>(() => {});
export const useToast = () => useContext(ToastCtx);

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastMsg[]>([]);
  const dismiss = useCallback((id: number) => setToasts((t) => t.filter((x) => x.id !== id)), []);
  const push = useCallback(
    (text: string, kind: "info" | "error" = "info") => {
      const id = Date.now() + Math.random();
      setToasts((t) => [...t, { id, text, kind }]);
      // Errors stay longer: they usually need reading twice.
      setTimeout(() => dismiss(id), kind === "error" ? 7000 : 4000);
    },
    [dismiss]
  );
  return (
    <ToastCtx.Provider value={push}>
      {children}
      <div className="toasts" role="status">
        {toasts.map((t) => (
          <div key={t.id} className={"toast toast-" + t.kind} onClick={() => dismiss(t.id)} title="Click to dismiss">
            {t.text}
          </div>
        ))}
      </div>
    </ToastCtx.Provider>
  );
}
