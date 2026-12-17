// The app's own large number pad for amounts and quantities (Step 7, T7-05,
// owner decision T7-D1: not Android's keyboard).
//
// Used ONLY on the Android tablet (callers check isTablet()); the PC keeps its
// ordinary typed fields. Modelled on PinPad.tsx and reusing its key look
// (.pin-key), but it shows the typed value instead of dots, because an amount
// is not a secret and the cashier must see it.
//
// The pad only edits TEXT ("125", "125.5"). Turning that text into integer
// centavos stays where it always was: parsePesos() in money.ts. No money is
// ever held as a floating-point number here.
//
// Two ways to use it:
//   * <NumberPad> inline, next to a field that already shows the value (the
//     payment dialog's "Amount received"). Hardware typing goes to that field.
//   * <NumberPadModal> as a small dialog of its own (quantity, discount). It
//     also listens for a plugged-in keyboard, so typing still works there.

import { CSSProperties, MouseEvent as ReactMouseEvent, ReactNode, useEffect, useRef, useState } from "react";
import { Modal } from "./ui";

/** What the typed text becomes after one key. Pure, so it is easy to check.
 *  Keys: "0"-"9", "00", ".", "back", "clear". Keys that would make an invalid
 *  amount (a second point, a third centavo digit, a leading zero) do nothing. */
export function applyPadKey(
  value: string,
  key: string,
  opts: { decimal: boolean; maxLength: number }
): string {
  if (key === "back") return value.slice(0, -1);
  if (key === "clear") return "";

  if (key === ".") {
    if (!opts.decimal || value.includes(".")) return value;
    const next = value === "" ? "0." : value + ".";
    return next.length <= opts.maxLength ? next : value;
  }

  // A digit, or the "00" key.
  let next: string;
  if (value === "0") {
    if (key === "0" || key === "00") return value; // no leading zeros
    next = key;
  } else if (value === "" && key === "00") {
    return value; // nothing to put zeros after
  } else {
    next = value + key;
  }
  const point = next.indexOf(".");
  if (point !== -1 && next.length - point - 1 > 2) return value; // centavos: two digits at most
  return next.length <= opts.maxLength ? next : value;
}

export function NumberPad(props: {
  value: string;
  onChange: (next: string) => void;
  /** Pressed by the Enter key on a plugged-in keyboard, and by the pad's own
   *  Enter key when `enterLabel` is given. */
  onSubmit?: () => void;
  /** Shows a big green key with this label (for example "Set quantity") that
   *  calls onSubmit. Leave out when the dialog already has its own button. */
  enterLabel?: string;
  enterDisabled?: boolean;
  /** Shows the "." key: only for fields that take centavos. */
  decimal?: boolean;
  /** Shows the "00" key: handy for pesos, pointless for a quantity. */
  doubleZero?: boolean;
  maxLength?: number;
  /** Show the typed value above the keys (default). Turn off when a field
   *  beside the pad already shows it. */
  showValue?: boolean;
  /** Shown in front of / behind the value, such as "₱" or "%". */
  prefix?: string;
  suffix?: string;
  /** Grey text while nothing is typed yet. */
  placeholder?: string;
  /** Also take keystrokes from a plugged-in keyboard (for a pad that is a
   *  dialog of its own; inline next to a real field, that field takes them). */
  listenKeys?: boolean;
  disabled?: boolean;
}) {
  const { value, onChange, onSubmit, disabled } = props;
  const decimal = props.decimal ?? false;
  const maxLength = props.maxLength ?? 10;
  const showValue = props.showValue ?? true;
  const hasEnter = !!props.enterLabel;

  const press = (key: string) => {
    if (disabled) return;
    onChange(applyPadKey(value, key, { decimal, maxLength }));
  };

  // A barcode scanner "types" a whole code in a few milliseconds. If one is
  // scanned while this pad is open, the scan still adds its item to the cart
  // (scanner.ts), but its digits must not land in the quantity or discount
  // here. Keys less than BURST_MS apart count as a scan: the pad goes back to
  // what it showed before the burst and ignores keys until it goes quiet.
  const BURST_MS = 60;
  const lastKey = useRef<{ at: number; before: string } | null>(null);
  const ignoreUntil = useRef(0);

  useEffect(() => {
    if (!props.listenKeys || disabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      // A real field takes its own typing; this pad must not add it twice.
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      const now = performance.now();
      if (now < ignoreUntil.current) {
        ignoreUntil.current = now + 300; // still inside a scan
        e.preventDefault();
        return;
      }
      const isDigit = e.key.length === 1 && e.key >= "0" && e.key <= "9";
      const handled =
        isDigit || (e.key === "." && decimal) || e.key === "Backspace" || (e.key === "Enter" && !!onSubmit && tag !== "BUTTON");
      if (!handled) return; // Shift, Tab, Esc… are not timed and change nothing here
      // A held key repeats about every 30 ms; that is a person, never a scan.
      const last = lastKey.current;
      if (!e.repeat && last && now - last.at < BURST_MS) {
        onChange(last.before); // undo the scan's first key too
        lastKey.current = null;
        ignoreUntil.current = now + 300;
        e.preventDefault();
        return;
      }
      if (!e.repeat) lastKey.current = { at: now, before: value };
      if (isDigit) press(e.key);
      else if (e.key === ".") press(".");
      else if (e.key === "Backspace") press("back");
      else if (!e.repeat) onSubmit?.();
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
    // `press` is rebuilt every render and reads the latest value, so the
    // listener is renewed whenever the value changes, as PinPad does.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [props.listenKeys, disabled, value, decimal, maxLength, onSubmit]);

  // A tap must not move focus off whatever field the cashier was typing in
  // (and Enter on a plugged-in keyboard must keep meaning "complete the sale").
  const keepFocus = (e: ReactMouseEvent) => e.preventDefault();

  const keyButton = (k: string, label: string, aria?: string, style?: CSSProperties) => (
    <button
      key={k}
      type="button"
      className="pin-key numpad-key"
      style={style}
      aria-label={aria}
      onMouseDown={keepFocus}
      onClick={() => press(k)}
      disabled={disabled}
    >
      {label}
    </button>
  );

  // The bottom row: "00", "0" and ".", with "0" taking the room of any key
  // that is not shown so the row is always full.
  const extras = (props.doubleZero ? 1 : 0) + (decimal ? 1 : 0);

  return (
    <div className={"numpad" + (hasEnter ? " has-enter" : "")}>
      {showValue && (
        <div className="numpad-display" role="status" aria-live="polite">
          {props.prefix && <span className="numpad-affix">{props.prefix}</span>}
          <span className={"numpad-value" + (value ? "" : " empty")}>{value || props.placeholder || "0"}</span>
          {props.suffix && <span className="numpad-affix">{props.suffix}</span>}
        </div>
      )}
      <div className="numpad-grid">
        {["1", "2", "3", "4", "5", "6", "7", "8", "9"].map((d) => keyButton(d, d))}
        {props.doubleZero && keyButton("00", "00")}
        {keyButton("0", "0", undefined, { gridColumn: `span ${3 - extras}` })}
        {decimal && keyButton(".", ".", "Decimal point")}
        <button
          type="button"
          className="pin-key pin-key-soft numpad-key numpad-key-back"
          aria-label="Delete the last digit"
          onMouseDown={keepFocus}
          onClick={() => press("back")}
          disabled={disabled}
        >
          ⌫
        </button>
        <button
          type="button"
          className="pin-key pin-key-soft numpad-key numpad-key-clear"
          onMouseDown={keepFocus}
          onClick={() => press("clear")}
          disabled={disabled}
        >
          Clear
        </button>
        {hasEnter && (
          <button
            type="button"
            className="pin-key numpad-key numpad-key-enter"
            onMouseDown={keepFocus}
            onClick={() => onSubmit?.()}
            disabled={disabled || props.enterDisabled}
          >
            {props.enterLabel}
          </button>
        )}
      </div>
    </div>
  );
}

/** A number pad in a dialog of its own: tap the keys, or type on a plugged-in
 *  keyboard. Enter and the green key apply; Esc, the cross and Cancel close
 *  without changing anything. */
export function NumberPadModal(props: {
  title: string;
  /** What the pad starts with. */
  initial?: string;
  /** One line above the pad saying what to type. */
  hint?: ReactNode;
  prefix?: string;
  suffix?: string;
  placeholder?: string;
  decimal?: boolean;
  doubleZero?: boolean;
  maxLength?: number;
  /** The green key's label: it says what it does ("Set quantity"). */
  enterLabel: string;
  /** False greys the green key out (for example, a quantity of nothing). */
  canApply?: (text: string) => boolean;
  onApply: (text: string) => void;
  onClose: () => void;
  /** Extra buttons beside Cancel, such as "Remove from sale". */
  extra?: ReactNode;
}) {
  // The typed text lives here, so closing the dialog throws it away.
  const [text, setText] = useState(props.initial ?? "");
  const ok = props.canApply ? props.canApply(text) : true;
  const apply = () => {
    if (ok) props.onApply(text);
  };

  return (
    <Modal title={props.title} onClose={props.onClose}>
      {props.hint && <p className="muted numpad-hint">{props.hint}</p>}
      <NumberPad
        value={text}
        onChange={setText}
        onSubmit={apply}
        enterLabel={props.enterLabel}
        enterDisabled={!ok}
        decimal={props.decimal}
        doubleZero={props.doubleZero}
        maxLength={props.maxLength}
        prefix={props.prefix}
        suffix={props.suffix}
        placeholder={props.placeholder}
        listenKeys
      />
      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        {props.extra}
      </div>
    </Modal>
  );
}
