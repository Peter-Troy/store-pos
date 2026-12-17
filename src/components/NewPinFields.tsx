// The "choose a PIN, type it again" pair, used everywhere a PIN is created or
// changed: first-run setup, adding staff, resetting a PIN, changing your own.
// Keeping it in one place means every form enforces the same rule.
//
// Only NEW PINs must be 6 digits. PINs set before this rule (4 or 5 digits)
// still work at login and at approvals — rejecting them there could lock the
// only admin out of the till.

export const PIN_LENGTH = 6;

/**
 * Why a new PIN cannot be saved yet, or null when it is ready.
 * `optional`: both boxes empty means "keep the current PIN" (editing staff).
 */
export function newPinProblem(pin: string, pin2: string, optional = false): string | null {
  if (optional && pin === "" && pin2 === "") return null;
  if (pin.length !== PIN_LENGTH) return `The PIN must be ${PIN_LENGTH} numbers.`;
  if (pin !== pin2) return "The two PINs do not match.";
  return null;
}

export function NewPinFields(props: {
  pin: string;
  pin2: string;
  onPin: (value: string) => void;
  onPin2: (value: string) => void;
  label?: string;
  optional?: boolean;
  autoFocus?: boolean;
}) {
  const digitsOnly = (v: string) => v.replace(/\D/g, "").slice(0, PIN_LENGTH);
  const problem = newPinProblem(props.pin, props.pin2, props.optional);

  return (
    <>
      <div className="field-row">
        <label className="field">
          {props.label ?? `Choose a ${PIN_LENGTH}-digit PIN`}
          <input
            type="password"
            inputMode="numeric"
            value={props.pin}
            onChange={(e) => props.onPin(digitsOnly(e.target.value))}
            autoFocus={props.autoFocus}
          />
        </label>
        <label className="field">
          Type it again
          <input
            type="password"
            inputMode="numeric"
            value={props.pin2}
            onChange={(e) => props.onPin2(digitsOnly(e.target.value))}
          />
        </label>
      </div>
      {/* Wait until they reach the second box: nagging after the first digit helps nobody. */}
      {problem && props.pin2 !== "" && <p className="alert-row alert-danger">{problem}</p>}
    </>
  );
}
