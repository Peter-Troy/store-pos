// A big on-screen number pad for PINs.
//
// Works three ways on purpose: tap the buttons, type on the keyboard, or
// scan nothing at all — a counter PC may have a touch screen, a keyboard, or
// a cashier in a hurry. Enter submits, Backspace deletes, Escape clears.

import { useEffect } from "react";

export function PinPad(props: {
  value: string;
  onChange: (next: string) => void;
  onSubmit: () => void;
  maxLength?: number;
  disabled?: boolean;
}) {
  const maxLength = props.maxLength ?? 6;
  const { value, onChange, onSubmit, disabled } = props;

  useEffect(() => {
    if (disabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key >= "0" && e.key <= "9") {
        if (value.length < maxLength) onChange(value + e.key);
        e.preventDefault();
      } else if (e.key === "Backspace") {
        onChange(value.slice(0, -1));
        e.preventDefault();
      } else if (e.key === "Enter") {
        onSubmit();
        e.preventDefault();
      } else if (e.key === "Escape") {
        onChange("");
        e.preventDefault();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [value, maxLength, onChange, onSubmit, disabled]);

  const press = (digit: string) => {
    if (!disabled && value.length < maxLength) onChange(value + digit);
  };

  return (
    <div className="pinpad">
      {/* The PIN itself is never shown, only how many numbers are typed. */}
      <div className="pin-display" aria-label={`${value.length} numbers entered`}>
        {Array.from({ length: maxLength }).map((_, i) => (
          <span key={i} className={"pin-dot" + (i < value.length ? " filled" : "")} />
        ))}
      </div>
      <div className="pin-grid">
        {["1", "2", "3", "4", "5", "6", "7", "8", "9"].map((d) => (
          <button key={d} type="button" className="pin-key" onClick={() => press(d)} disabled={disabled}>
            {d}
          </button>
        ))}
        <button type="button" className="pin-key pin-key-soft" onClick={() => onChange("")} disabled={disabled}>
          Clear
        </button>
        <button type="button" className="pin-key" onClick={() => press("0")} disabled={disabled}>
          0
        </button>
        <button
          type="button"
          className="pin-key pin-key-soft"
          onClick={() => onChange(value.slice(0, -1))}
          disabled={disabled}
        >
          ⌫
        </button>
      </div>
    </div>
  );
}
