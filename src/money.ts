// Money helpers. The engine stores integer centavos; the UI shows pesos.

/** 12550 -> "₱1,234.50"-style string (without the sign by default). */
export function fmtMoney(centavos: number): string {
  const sign = centavos < 0 ? "-" : "";
  const abs = Math.abs(centavos);
  const pesos = Math.floor(abs / 100).toLocaleString("en-PH");
  const cents = String(abs % 100).padStart(2, "0");
  return `${sign}₱${pesos}.${cents}`;
}

/**
 * Short form for chart axes, where a column of full amounts will not fit:
 * 45000 -> "₱450", 1250000 -> "₱12.5k", 250000000 -> "₱2.5M".
 * The exact figure is always still available on hover and in the table view.
 */
export function fmtMoneyShort(centavos: number): string {
  const sign = centavos < 0 ? "-" : "";
  const pesos = Math.abs(centavos) / 100;
  if (pesos >= 1_000_000) return `${sign}₱${trim(pesos / 1_000_000)}M`;
  if (pesos >= 1_000) return `${sign}₱${trim(pesos / 1_000)}k`;
  return `${sign}₱${Math.round(pesos).toLocaleString("en-PH")}`;
}

/** One decimal place, but no trailing ".0" — 12.5 stays, 12.0 becomes 12. */
function trim(n: number): string {
  return (Math.round(n * 10) / 10).toString();
}

/**
 * "125.5" / "125" / "1,250.50" -> 12550 / 12500 / 125050; null when not a valid amount.
 *
 * A comma is accepted ONLY as a thousands mark ("1,250", "12,500.75"). It used
 * to be thrown away wherever it was, so "12,50" (centavos typed the European
 * way, easy on Android's number keyboard where the comma sits beside the full
 * stop) was read as ₱1,250.00 — in a price, a discount or the amount received
 * (finding F7-22). Now it is refused, and pesosHint() says why.
 */
export function parsePesos(text: string): number | null {
  const t = text.replace(/[\s₱]/g, "");
  if (t === "") return null;
  const plain = /^\d+(\.\d{0,2})?$/;
  const grouped = /^\d{1,3}(,\d{3})+(\.\d{0,2})?$/;
  if (!plain.test(t) && !grouped.test(t)) return null;
  return Math.round(parseFloat(t.replace(/,/g, "")) * 100);
}

/**
 * Why a typed amount was refused, when the reason is a misplaced comma
 * ("12,50", "1,5", "1000,25"); null otherwise. Shown under the box, so the
 * cashier or admin sees the fix instead of a greyed-out button (F7-22).
 */
export function pesosHint(text: string): string | null {
  const t = text.replace(/[\s₱%]/g, "");
  if (!t.includes(",") || parsePesos(t) !== null) return null;
  return "Use a full stop for centavos, e.g. 12.50. A comma can only separate thousands, e.g. 1,250.";
}

/**
 * A whole number of pieces: "12", "1,000", and with `allowMinus` "-3" -> 12,
 * 1000, -3; null when it is not one ("1.5", "12,50", "abc", "-3" without
 * allowMinus). The same comma rule as money: a comma only between thousands.
 * Stock boxes used parseInt, which stops at the first odd character, so
 * "1,000" was read as 1 piece and "1.5" as 1 (finding F7-23).
 */
export function parsePieces(text: string, allowMinus = false): number | null {
  const t = text.replace(/\s/g, "");
  const m = /^(-?)(\d+|\d{1,3}(?:,\d{3})+)$/.exec(t);
  if (!m || (m[1] === "-" && !allowMinus)) return null;
  const n = parseInt(m[1] + m[2].replace(/,/g, ""), 10);
  // A pasted wall of digits would become Infinity or lose precision.
  return Number.isSafeInteger(n) ? n : null;
}
