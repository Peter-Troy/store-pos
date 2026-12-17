// The selling screen. Left: search + item grid (click or scan to add).
// Right: the cart, discount, and checkout. Built for speed at the counter:
// big buttons, scanner always works, keyboard-friendly.
//
// The cart is also saved on this PC as it changes, so an idle-lock, a crash
// or a power cut mid-sale never loses what was already rung up — it is back
// on screen after the next login. Only checkout or Hold clears it.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MouseEvent as ReactMouseEvent, RefObject } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  checkout, deleteHeldSale, findItemByBarcode, holdSale, listHeldSales,
  listItems, printReceipt, quickAddItem,
} from "../api";
import { ItemPicture } from "../components/ItemPicture";
import { Modal, isModalOpen, openModalCount, useToast } from "../components/ui";
import { fmtMoney, parsePesos, pesosHint } from "../money";
import { useBarcodeScanner } from "../scanner";
import { CartLine, HeldSale, ItemRow, Receipt, Session } from "../types";
import { PER_PAGE, Pager, usePaged } from "../components/Pager";
import { NumberPad, NumberPadModal } from "../components/NumberPad";
import { isTablet } from "../platform";

/** Most pieces of one item on a sale line. The engine refuses more (sales.rs, MAX_LINE_QUANTITY). */
const MAX_LINE_QTY = 9999;
/** Most cash a sale can record as received, ₱1,000,000. The engine refuses more
 *  (sales.rs, MAX_AMOUNT_RECEIVED_CENTAVOS); the Payment window says so first. */
const MAX_RECEIVED_CENTAVOS = 100_000_000;
/** Sent for every scan, the moment it is recognised. A scanner "types" its
 *  digits into whatever box has focus before the Enter that ends the scan, so
 *  each box listens and takes them back out of itself (finding F7-12): a
 *  discount, an amount received or a price must never gain a barcode. */
const SCAN_EVENT = "storepos:scan";
/** `text` without the scanned code at its end, if it ends with it. */
const withoutScan = (text: string, code: string) => (code && text.endsWith(code) ? text.slice(0, -code.length) : text);
/** Strip a scan out of ONE box, and only when that box has focus, so digits
 *  someone typed into another box are never touched. */
function useScanStrip(ref: RefObject<HTMLInputElement>, set: (update: (t: string) => string) => void) {
  useEffect(() => {
    const onScanned = (e: Event) => {
      const code = (e as CustomEvent<string>).detail ?? "";
      if (ref.current && document.activeElement === ref.current) set((t) => withoutScan(t, code));
    };
    window.addEventListener(SCAN_EVENT, onScanned);
    return () => window.removeEventListener(SCAN_EVENT, onScanned);
  }, [ref, set]);
}

// ---- Cart survival across locks, crashes and restarts -----------------------

// One saved cart per person, not one per PC. Two cashiers share a till, so a
// single shared key let the next person to sign in see — and sell — the cart
// the previous one left behind, recording the sale against the wrong name.
const cartKey = (userId: string) => `storepos.cashier.cart.${userId}`;

interface SavedCart {
  cart: CartLine[];
  discountText: string;
  discountMode: "peso" | "percent";
}

function loadSavedCart(userId: string): SavedCart {
  try {
    const raw = localStorage.getItem(cartKey(userId));
    if (raw) {
      // Checked field by field: an old or damaged entry must give an empty
      // cart, never a till that fails to open (F7-22 review).
      const p = JSON.parse(raw) as Partial<SavedCart> | null;
      return {
        // Only lines that look like real cart lines (the engine re-prices every
        // line from the database at checkout anyway).
        cart: Array.isArray(p?.cart)
          ? p!.cart.filter(
              (l): l is CartLine =>
                !!l && typeof l === "object" && typeof l.item_id === "string" && typeof l.name === "string" &&
                Number.isInteger(l.price_centavos) && Number.isInteger(l.quantity) && l.quantity > 0,
            )
          : [],
        discountText: typeof p?.discountText === "string" ? p.discountText : "",
        discountMode: p?.discountMode === "percent" ? "percent" : "peso",
      };
    }
  } catch {
    // Unreadable or blocked storage: start with an empty cart.
  }
  return { cart: [], discountText: "", discountMode: "peso" };
}

export default function CashierScreen({ session }: { session: Session }) {
  const toast = useToast();
  const saved = useRef(loadSavedCart(session.user_id)).current;
  const [items, setItems] = useState<ItemRow[]>([]);
  const [search, setSearch] = useState("");
  const [cart, setCart] = useState<CartLine[]>(saved.cart);
  /// The cart as last rendered, for code that runs between renders (repriceCart).
  const cartRef = useRef(cart);
  cartRef.current = cart;
  const [discountText, setDiscountText] = useState(saved.discountText);
  // A discount was typed but cannot be read ("12,50", "1.2.3"). It must be fixed
  // or cleared before checkout, never quietly charged at full price (F7-22).
  const discountBad = discountText.trim() !== "" && parsePesos(discountText.replace("%", "")) === null;
  const [discountMode, setDiscountMode] = useState<"peso" | "percent">(saved.discountMode);
  const discountRef = useRef<HTMLInputElement>(null);
  useScanStrip(discountRef, setDiscountText);

  const [payOpen, setPayOpen] = useState(false);
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  /// The receipt window's state for the scan handler, which runs between renders.
  const receiptRef = useRef(receipt);
  receiptRef.current = receipt;
  const [heldOpen, setHeldOpen] = useState(false);
  const [held, setHeld] = useState<HeldSale[]>([]);
  const [holdLabelOpen, setHoldLabelOpen] = useState(false);
  const [quickAddCode, setQuickAddCode] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  // ---- Android tablet only (Step 7, T7-05) ----------------------------------
  // The PC never reads any of this: every tablet-only prop below is left off
  // there, so the PC's screen is built exactly as before.
  const tablet = isTablet();
  /// The scan box also takes search typing. On the tablet it starts with no
  /// on-screen keyboard (a scanner types like a hardware keyboard and does not
  /// need one); tapping the box asks for the letters keyboard, and leaving the
  /// box puts it away again.
  const [typingSearch, setTypingSearch] = useState(false);
  const reopeningSearch = useRef(false);
  /// Which cart line's quantity pad is open, and whether the discount pad is.
  const [qtyPadFor, setQtyPadFor] = useState<CartLine | null>(null);
  const [discountPadOpen, setDiscountPadOpen] = useState(false);
  const searchTouchProps = tablet
    ? {
        inputMode: typingSearch ? ("search" as const) : ("none" as const),
        onClick: (e: ReactMouseEvent<HTMLInputElement>) => {
          if (typingSearch) return;
          const box = e.currentTarget;
          setTypingSearch(true);
          // Change the mode now and re-focus inside this tap, so Android shows
          // the keyboard for this tap instead of waiting for the next one.
          box.inputMode = "search";
          reopeningSearch.current = true;
          box.blur();
          box.focus();
          reopeningSearch.current = false;
        },
        onBlur: () => {
          if (!reopeningSearch.current) setTypingSearch(false);
        },
      }
    : {};

  /// Tablet only (T7-06): hand focus back to the scan box after a tap on a tile,
  /// a quantity button, a removed line or a closed dialog, so a scanner's next
  /// burst lands there. Android's keyboard must NOT come up for this: the box
  /// is put in "no keyboard" mode first (the attribute is set by hand because
  /// React's own update arrives after this call). A box that already has focus
  /// is left alone, so someone who is typing a search is never interrupted.
  /// The PC never calls it.
  const focusScanBox = useCallback(() => {
    const box = searchRef.current;
    if (!box || document.activeElement === box) return;
    box.inputMode = "none";
    box.focus({ preventScroll: true });
  }, []);
  const refocusAfterTouch = () => {
    if (tablet) focusScanBox();
  };
  // Any dialog of this screen closing (Cancel, Esc, the cross, a finished sale).
  const anyDialogOpen = payOpen || !!receipt || heldOpen || holdLabelOpen || !!quickAddCode || !!qtyPadFor || discountPadOpen;
  const dialogWasOpen = useRef(false);
  useEffect(() => {
    if (tablet && dialogWasOpen.current && !anyDialogOpen) focusScanBox();
    dialogWasOpen.current = anyDialogOpen;
  }, [anyDialogOpen, tablet, focusScanBox]);

  const refreshItems = useCallback(() => {
    listItems(search).then(setItems).catch((e) => toast(String(e), "error"));
  }, [search, toast]);
  useEffect(refreshItems, [refreshItems]);

  /// Bring the cart's prices and names in line with the database. The engine
  /// always charges the database price, so a cart priced from an older list
  /// would show the wrong total and the wrong change (Step 6 finding). Returns
  /// once the cart is up to date; says so when a price really changed.
  const repriceCart = useCallback(async () => {
    let all: ItemRow[];
    try {
      all = await listItems("");
    } catch {
      return; // keep the cart as it is; checkout still charges the right price
    }
    const byId = new Map(all.map((it) => [it.id, it]));
    const differs = (l: CartLine) => {
      const it = byId.get(l.item_id);
      return !!it && (it.price_centavos !== l.price_centavos || it.name !== l.name);
    };
    // The message is worked out from the cart as last rendered (cartRef):
    // a state updater runs later, too late to decide what to say.
    const changed = cartRef.current
      .filter((l) => differs(l) && byId.get(l.item_id)!.price_centavos !== l.price_centavos)
      .map((l) => `${byId.get(l.item_id)!.name} is now ${fmtMoney(byId.get(l.item_id)!.price_centavos)}`);
    // The change itself goes through an updater, so an item scanned at this
    // very moment is kept rather than overwritten.
    if (cartRef.current.some(differs)) {
      setCart((c) =>
        c.map((l) => {
          const it = byId.get(l.item_id);
          return it && differs(l) ? { ...l, name: it.name, price_centavos: it.price_centavos } : l;
        })
      );
    }
    if (changed.length) toast(`Price updated: ${changed.join("; ")}.`);
  }, [toast]);

  // Another PC's changes arrived (new prices, stock, items): show them now,
  // not after the next sale.
  useEffect(() => {
    const off = listen<number>("data-changed", () => {
      refreshItems();
      void repriceCart();
    });
    return () => {
      off.then((f) => f()).catch(() => {});
    };
  }, [refreshItems, repriceCart]);

  // A cart saved before a restart may carry prices that changed meanwhile.
  useEffect(() => {
    if (cartRef.current.length) void repriceCart();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  /// Open the payment window with prices checked first, so the total and the
  /// change it works out match what the engine will charge.
  const openPayment = useCallback(async () => {
    if (cart.length === 0) return;
    // A discount that cannot be read ("12,50") must be fixed or cleared first,
    // never quietly charged at full price (F7-22). The button says so too.
    if (discountBad) return;
    await repriceCart();
    if (cartRef.current.length === 0) return; // the sale was cleared meanwhile
    setPayOpen(true);
  }, [cart.length, discountBad, repriceCart]);

  // Keep the saved copy in step with the screen.
  useEffect(() => {
    try {
      localStorage.setItem(
        cartKey(session.user_id),
        JSON.stringify({ cart, discountText, discountMode })
      );
    } catch {
      // Storage unavailable: selling still works, the cart just won't survive a crash.
    }
  }, [cart, discountText, discountMode, session.user_id]);

  // ---- Cart math ----------------------------------------------------------
  const subtotal = cart.reduce((s, l) => s + l.price_centavos * l.quantity, 0);
  const discount = useMemo(() => {
    const v = parsePesos(discountText.replace("%", ""));
    if (v === null) return 0;
    if (discountMode === "percent") {
      // parsePesos gave the typed number x 100 (10% -> 1000). Whole numbers
      // only, so the result is exact (finding F7-12): subtotal x v / 10000.
      return Math.min(subtotal, Math.round((subtotal * v) / 10000));
    }
    return Math.min(subtotal, v);
  }, [discountText, discountMode, subtotal]);
  const total = subtotal - discount;

  // ---- Adding to the cart -------------------------------------------------
  const tooMany = useCallback(
    () => toast(`One line can have at most ${MAX_LINE_QTY.toLocaleString("en-PH")} of an item.`, "error"),
    [toast]
  );

  const addItem = useCallback((item: ItemRow) => {
    const existing = cartRef.current.find((l) => l.item_id === item.id);
    if (existing && existing.quantity >= MAX_LINE_QTY) {
      tooMany();
      return;
    }
    setCart((c) => {
      const existing = c.find((l) => l.item_id === item.id);
      if (existing) {
        return c.map((l) => (l.item_id === item.id ? { ...l, quantity: Math.min(l.quantity + 1, MAX_LINE_QTY) } : l));
      }
      return [...c, { item_id: item.id, name: item.name, price_centavos: item.price_centavos, quantity: 1 }];
    });
  }, [tooMany]);

  const onScan = useCallback(
    async (code: string) => {
      // First, every box takes the scanned digits back out of itself.
      window.dispatchEvent(new CustomEvent<string>(SCAN_EVENT, { detail: code }));
      setSearch(""); // the scan may have typed into the search box; clear it
      // A scan while a window is open (Payment above all) must not change the
      // sale behind it: the total would move while money is being counted
      // (finding F7-12). The scanner still ate the Enter, so nothing else fires.
      // One exception keeps the till fast: when the only window is "Sale
      // complete", the scan is the next customer's first item, so close it
      // and carry on, exactly as before.
      if (isModalOpen()) {
        if (receiptRef.current && openModalCount() === 1) {
          setReceipt(null);
        } else {
          toast("Close the open window first, then scan again.", "error");
          return;
        }
      }
      try {
        const item = await findItemByBarcode(code);
        if (item) {
          addItem(item);
        } else if (session.role === "admin") {
          setQuickAddCode(code); // offer quick-add to admins
        } else {
          toast(`Item not found for barcode ${code}. Ask an admin to add it.`, "error");
        }
      } catch (e) {
        toast(String(e), "error");
      }
    },
    [addItem, session.role, toast]
  );
  useBarcodeScanner(onScan);

  const setQty = (item_id: string, qty: number) => {
    // Above the limit only going DOWN is allowed, so a cart saved before the
    // limit existed (or a held one) can still be brought back under it.
    const current = cartRef.current.find((l) => l.item_id === item_id)?.quantity ?? 0;
    if (qty > MAX_LINE_QTY && qty > current) {
      tooMany();
      return;
    }
    setCart((c) =>
      qty <= 0 ? c.filter((l) => l.item_id !== item_id)
               : c.map((l) => (l.item_id === item_id ? { ...l, quantity: qty } : l))
    );
  };

  const clearSale = () => {
    setCart([]);
    setDiscountText("");
    setPayOpen(false);
    try {
      localStorage.removeItem(cartKey(session.user_id));
    } catch {
      // Nothing saved to clear.
    }
    // PC: straight back to the scan box. Tablet: not now — jumping from a text box
    // to another keeps Android's keyboard up over the receipt; the scan box gets
    // focus back when the receipt closes (the dialog-closed effect above).
    if (!tablet) searchRef.current?.focus();
  };

  // ---- Hold / resume --------------------------------------------------------
  const openHeld = async () => {
    setHeld(await listHeldSales(session.user_id));
    setHeldOpen(true);
  };
  const resumeHeld = async (h: HeldSale) => {
    if (cart.length > 0) {
      toast("Finish or hold the current sale first.", "error");
      return;
    }
    setCart(JSON.parse(h.cart_json));
    await deleteHeldSale(session.user_id, h.id);
    setHeldOpen(false);
    // A sale held a while ago may carry prices that have changed since.
    void repriceCart();
  };

  // ---- Keyboard shortcuts ---------------------------------------------------
  // The same keys are printed on the buttons. They are switched off while any
  // dialog is open, and they never interfere with the barcode scanner, which
  // only listens for fast bursts of ordinary characters ending in Enter.
  const shortcuts = useRef({ hold: () => {}, resume: () => {}, pay: () => {} });
  shortcuts.current = {
    hold: () => cart.length > 0 && setHoldLabelOpen(true),
    resume: () => void openHeld(),
    pay: () => void openPayment(),
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isModalOpen() || e.repeat) return;
      if (e.key === "F2") searchRef.current?.focus();
      else if (e.key === "F8") shortcuts.current.hold();
      else if (e.key === "F9") shortcuts.current.resume();
      else if (e.key === "F12") shortcuts.current.pay();
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Pictures take room, so the taller picture cards are only used once at
  // least one item on screen actually has a picture.
  const showPictures = items.some((it) => it.image_version !== null);
  // The grid is the slowest thing on the till with a big catalogue.
  const pagedItems = usePaged(items, PER_PAGE.tiles, search);
  const pagedHeld = usePaged(held, PER_PAGE.dialog, heldOpen);
  const pieces = cart.reduce((n, l) => n + l.quantity, 0);

  return (
    <div className="cashier">
      {/* Left: find items */}
      <section className="panel find-panel">
        <div className="search-wrap">
          <input
            ref={searchRef}
            data-scan-input
            className="search"
            placeholder="Search name, barcode or SKU, or just scan"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            autoFocus
            {...searchTouchProps}
          />
          <kbd>F2</kbd>
        </div>
        <div className="item-grid">
          {pagedItems.rows.map((it) => {
            const out = it.stock <= 0;
            const low = !out && it.low_stock_threshold > 0 && it.stock <= it.low_stock_threshold;
            return (
              <button
                key={it.id}
                className={"item-card" + (out ? " out" : low ? " low" : "")}
                onClick={() => {
                  addItem(it);
                  refocusAfterTouch();
                }}
              >
                {showPictures && (
                  <ItemPicture id={it.id} name={it.name} version={it.image_version} className="item-pic-card" />
                )}
                <span className="item-name">{it.name}</span>
                <span className="item-price">{fmtMoney(it.price_centavos)}</span>
                <span className="item-stock">
                  {out ? (it.stock < 0 ? `Out of stock (${it.stock})` : "Out of stock")
                       : low ? `Low: ${it.stock} left`
                       : `${it.stock} in stock`}
                </span>
              </button>
            );
          })}
          {items.length === 0 && (
            <p className="muted">
              {search.trim() ? `Nothing matches "${search.trim()}".` : "No items yet. An admin adds them in Inventory."}
            </p>
          )}
        </div>
        <Pager paged={pagedItems} what="items" />
      </section>

      {/* Right: the cart */}
      <section className="panel cart-panel">
        <div className="cart-head">
          <b>Current sale</b>
          <span>
            {cart.length === 0
              ? "empty"
              : `${cart.length} ${cart.length === 1 ? "item" : "items"} · ${pieces} ${pieces === 1 ? "piece" : "pieces"}`}
          </span>
        </div>
        <div className="cart-lines">
          {cart.length === 0 && (
            <div className="cart-empty">
              <b>Nothing rung up yet</b>
              Scan a barcode, or pick an item on the left.
            </div>
          )}
          {cart.map((l) => (
            <div key={l.item_id} className="cart-line">
              <div className="cart-line-top">
                <div className="cart-line-name">
                  {l.name}
                  <small>{fmtMoney(l.price_centavos)} each</small>
                </div>
                <span className="line-total">{fmtMoney(l.price_centavos * l.quantity)}</span>
              </div>
              <div className="cart-line-controls">
                <button className="step" aria-label={`One less ${l.name}`} onClick={() => { setQty(l.item_id, l.quantity - 1); refocusAfterTouch(); }}>−</button>
                {tablet ? (
                  // Tap the number to type a quantity on the app's own number pad.
                  <button
                    type="button"
                    className="qty qty-tap"
                    aria-label={`Quantity of ${l.name}: ${l.quantity}. Tap to type a different number.`}
                    onClick={(e) => {
                      e.currentTarget.blur(); // so Enter on a plugged-in keyboard applies the pad
                      setQtyPadFor(l);
                    }}
                  >
                    {l.quantity}
                  </button>
                ) : (
                  <span className="qty">{l.quantity}</span>
                )}
                <button className="step" aria-label={`One more ${l.name}`} onClick={() => { setQty(l.item_id, l.quantity + 1); refocusAfterTouch(); }}>+</button>
                <button className="btn-remove" onClick={() => { setQty(l.item_id, 0); refocusAfterTouch(); }}>Remove</button>
              </div>
            </div>
          ))}
        </div>

        <div className="cart-footer">
          <div className="row">
            <span className="muted">Subtotal</span>
            <span>{fmtMoney(subtotal)}</span>
          </div>
          <div className="row discount-row">
            <span className="muted">Discount</span>
            <span>
              <input
                ref={discountRef}
                className="discount-input"
                placeholder="0"
                aria-label="Discount amount"
                value={discountText}
                onChange={(e) => setDiscountText(e.target.value)}
                {...(tablet
                  ? {
                      // The tablet types the discount on the app's own number pad;
                      // a plugged-in keyboard can still type straight into the box.
                      inputMode: "none" as const,
                      onClick: (e: ReactMouseEvent<HTMLInputElement>) => {
                        e.currentTarget.blur(); // so a plugged-in keyboard types into the pad, not the box under it
                        setDiscountPadOpen(true);
                      },
                    }
                  : {})}
              />{" "}
              <select
                aria-label="Discount in pesos or percent"
                value={discountMode}
                onChange={(e) => {
                  // Switching ₱ and % starts the discount over, so "500" pesos
                  // can never quietly become 500 % (finding F7-12).
                  setDiscountMode(e.target.value as "peso" | "percent");
                  setDiscountText("");
                }}
              >
                <option value="peso">₱</option>
                <option value="percent">%</option>
              </select>
              {discount > 0 && <span> −{fmtMoney(discount)}</span>}
            </span>
          </div>
          {/* A misplaced comma ("12,50") is not read as a discount at all, so
              say so rather than quietly charging the full price (F7-22). */}
          {discountBad && (
            <p className="alert-row alert-danger" role="alert">
              {pesosHint(discountText)
                ? "Fix the discount first: use a full stop for centavos, e.g. 12.50."
                : "Fix the discount first: type a plain amount, e.g. 12.50, or clear it."}
            </p>
          )}
          <div className="till">
            <span className="till-label">TOTAL</span>
            <span className="till-amount">{fmtMoney(total)}</span>
          </div>
          <div className="cart-actions">
            <button className="btn" onClick={() => setHoldLabelOpen(true)} disabled={!cart.length}>
              Hold <kbd>F8</kbd>
            </button>
            <button className="btn" onClick={openHeld}>
              Resume <kbd>F9</kbd>
            </button>
            <button className="btn btn-primary btn-big" disabled={!cart.length || discountBad} onClick={() => void openPayment()}>
              Checkout <kbd>F12</kbd>
            </button>
          </div>
        </div>
      </section>

      {payOpen && (
        <PaymentModal
          total={total}
          onCancel={() => setPayOpen(false)}
          onConfirm={async (method, gcashRef, received) => {
            try {
              const r = await checkout({
                cashier_id: session.user_id,
                lines: cart.map((l) => ({ item_id: l.item_id, quantity: l.quantity })),
                discount_centavos: discount,
                payment_method: method,
                gcash_reference: gcashRef,
                amount_received_centavos: received,
              });
              // Tablet: if Android's keyboard was up (the GCash reference), put it
              // away, so the receipt and the change show in full (T7-06).
              if (tablet) {
                (document.activeElement as HTMLElement | null)?.blur();
                (navigator as Navigator & { virtualKeyboard?: { hide: () => void } }).virtualKeyboard?.hide();
              }
              clearSale();
              setReceipt(r);
              refreshItems(); // stock numbers changed
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        />
      )}

      {receipt && (
        <ReceiptModal
          receipt={receipt}
          actorId={session.user_id}
          onClose={() => setReceipt(null)}
        />
      )}

      {holdLabelOpen && (
        <HoldLabelModal
          onCancel={() => setHoldLabelOpen(false)}
          onConfirm={async (label) => {
            await holdSale(session.user_id, label, JSON.stringify(cart));
            setHoldLabelOpen(false);
            clearSale();
            toast("Sale held.");
          }}
        />
      )}

      {heldOpen && (
        <Modal title="Held sales" onClose={() => setHeldOpen(false)}>
          {held.length === 0 && <p className="muted">Nothing on hold.</p>}
          {pagedHeld.rows.map((h) => (
            <div key={h.id} className="held-row">
              <span>{h.label}</span>
              <span>
                <button className="btn btn-small btn-primary" onClick={() => resumeHeld(h)}>Resume</button>{" "}
                <button
                  className="btn btn-small btn-danger"
                  onClick={async () => {
                    await deleteHeldSale(session.user_id, h.id);
                    setHeld(await listHeldSales(session.user_id));
                  }}
                >
                  Discard
                </button>
              </span>
            </div>
          ))}
          <Pager paged={pagedHeld} what="held sales" />
        </Modal>
      )}

      {/* Tablet only: the app's own number pad for a quantity and for the discount. */}
      {tablet && qtyPadFor && (
        <NumberPadModal
          title={`Quantity: ${qtyPadFor.name}`}
          hint={`Now ${qtyPadFor.quantity} on the sale. Type the new number.`}
          maxLength={4}
          enterLabel="Set quantity"
          canApply={(t) => /^\d+$/.test(t) && parseInt(t, 10) >= 1}
          onApply={(t) => {
            setQty(qtyPadFor.item_id, parseInt(t, 10));
            setQtyPadFor(null);
            searchRef.current?.focus();
          }}
          onClose={() => {
            setQtyPadFor(null);
            searchRef.current?.focus();
          }}
          extra={
            <button
              className="btn btn-danger"
              onClick={() => {
                setQty(qtyPadFor.item_id, 0);
                setQtyPadFor(null);
                searchRef.current?.focus();
              }}
            >
              Remove from sale
            </button>
          }
        />
      )}

      {tablet && discountPadOpen && (
        <NumberPadModal
          title="Discount"
          hint={discountMode === "percent" ? "Percent to take off the sale." : "Pesos to take off the sale."}
          // A discount that cannot be read opens the pad EMPTY: stripping the
          // comma out of "12,50" would turn it into ₱1,250 (F7-22 review).
          initial={discountBad ? "" : discountText.replace(/[^\d.]/g, "")}
          prefix={discountMode === "percent" ? undefined : "₱"}
          suffix={discountMode === "percent" ? "%" : undefined}
          decimal
          doubleZero={discountMode === "peso"}
          maxLength={9}
          enterLabel="Apply discount"
          onApply={(t) => {
            setDiscountText(t);
            setDiscountPadOpen(false);
            searchRef.current?.focus();
          }}
          onClose={() => {
            setDiscountPadOpen(false);
            searchRef.current?.focus();
          }}
          extra={
            discountText !== "" && (
              <button
                className="btn btn-danger"
                onClick={() => {
                  setDiscountText("");
                  setDiscountPadOpen(false);
                  searchRef.current?.focus();
                }}
              >
                Remove discount
              </button>
            )
          }
        />
      )}

      {quickAddCode && (
        <QuickAddModal
          barcode={quickAddCode}
          onCancel={() => setQuickAddCode(null)}
          onConfirm={async (name, price) => {
            try {
              const item = await quickAddItem({
                barcode: quickAddCode, name, price_centavos: price, actor_id: session.user_id,
              });
              setQuickAddCode(null);
              addItem(item);
              refreshItems();
              toast(`Added "${name}" and put it in the cart.`);
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        />
      )}
    </div>
  );
}

// ---- Payment modal ---------------------------------------------------------

function PaymentModal(props: {
  total: number;
  onCancel: () => void;
  onConfirm: (method: "cash" | "gcash", gcashRef: string | null, receivedCentavos: number) => Promise<void> | void;
}) {
  const tablet = isTablet();
  const [method, setMethod] = useState<"cash" | "gcash">("cash");
  const [gcashRef, setGcashRef] = useState("");
  const [receivedText, setReceivedText] = useState("");
  const [busy, setBusy] = useState(false);
  // A barcode scanned while this window is open is refused (it must not change
  // the sale), but its digits were already typed into the focused box. Take
  // them back out, or "Amount received" could read 4,800,000,001,017.
  const receivedRef = useRef<HTMLInputElement>(null);
  const gcashRefInput = useRef<HTMLInputElement>(null);
  useScanStrip(receivedRef, setReceivedText);
  useScanStrip(gcashRefInput, setGcashRef);
  const received = parsePesos(receivedText);
  // GCash is paid exactly; cash needs the tendered amount to compute change.
  const effectiveReceived = method === "gcash" ? props.total : received;
  const change = effectiveReceived !== null ? effectiveReceived - props.total : null;
  // A number this big is a slip (or barcode digits typed into the box), never
  // real cash: refuse it here instead of leaving it to the engine (F7-12).
  const tooMuch = method === "cash" && received !== null && received > MAX_RECEIVED_CENTAVOS;
  // The same limit on the sale itself (GCash pays the total exactly).
  const totalTooBig = props.total > MAX_RECEIVED_CENTAVOS;
  const canPay =
    !busy &&
    !tooMuch &&
    !totalTooBig &&
    effectiveReceived !== null &&
    effectiveReceived >= props.total &&
    (method === "cash" || gcashRef.trim() !== "");

  // Up to three round amounts at or above the total, e.g. ₱200, ₱500, ₱1,000.
  const quickAmounts = [2000, 5000, 10000, 20000, 50000, 100000].filter((a) => a > props.total).slice(0, 3);

  // `busy` makes a second Enter or a double-click do nothing, so one cart can
  // never be rung up as two sales.
  const complete = async () => {
    if (!canPay) return;
    setBusy(true);
    try {
      await props.onConfirm(method, method === "gcash" ? gcashRef.trim() : null, effectiveReceived!);
    } finally {
      setBusy(false);
    }
  };
  const completeRef = useRef(complete);
  completeRef.current = complete;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Enter on a focused button presses that button, as usual.
      const onButton = (e.target as HTMLElement | null)?.tagName === "BUTTON";
      if (e.key === "Enter" && !e.repeat && !e.defaultPrevented && !onButton) {
        e.preventDefault();
        void completeRef.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // The cash half of the dialog. On the tablet it sits beside the app's own
  // number pad (below); on the PC it is shown on its own, exactly as before.
  const cashBody = (
    <>
      <label className="field">
        Amount received
        <input
          ref={receivedRef}
          value={receivedText}
          onChange={(e) => setReceivedText(e.target.value)}
          placeholder="0.00"
          inputMode={tablet ? "none" : "decimal"}
          autoFocus
        />
      </label>
      <div className="quick-cash">
        <button type="button" className="btn btn-small" onClick={() => setReceivedText((props.total / 100).toFixed(2))}>
          Exact
        </button>
        {quickAmounts.map((a) => (
          <button type="button" key={a} className="btn btn-small" onClick={() => setReceivedText((a / 100).toFixed(2))}>
            {fmtMoney(a).replace(/\.00$/, "")}
          </button>
        ))}
      </div>
      {/* "50,25" used to be read as ₱5,025 and the change worked out from that (F7-22). */}
      {pesosHint(receivedText) && (
        <p className="alert-row alert-danger" role="alert">{pesosHint(receivedText)}</p>
      )}
      {tooMuch ? (
        <div className="change short"><span>CHECK THE AMOUNT</span><b>over ₱1,000,000</b></div>
      ) : change === null ? (
        <div className="change idle"><span>CHANGE</span><b>—</b></div>
      ) : change < 0 ? (
        <div className="change short"><span>SHORT BY</span><b>{fmtMoney(-change)}</b></div>
      ) : (
        <div className="change"><span>CHANGE</span><b>{fmtMoney(change)}</b></div>
      )}
    </>
  );

  return (
    <Modal title="Payment" onClose={props.onCancel} wide={tablet}>
      <div className="due">
        <span>TOTAL DUE</span>
        <b>{fmtMoney(props.total)}</b>
      </div>
      {totalTooBig && (
        <p className="alert-row alert-danger" role="alert">
          One sale can be at most ₱1,000,000. Split it into smaller sales.
        </p>
      )}
      <div className="method">
        <button type="button" className={method === "cash" ? "on-cash" : ""} onClick={() => setMethod("cash")}>
          Cash
        </button>
        <button type="button" className={method === "gcash" ? "on-gcash" : ""} onClick={() => setMethod("gcash")}>
          GCash
        </button>
      </div>

      {method === "gcash" && (
        <>
          <label className="field">
            GCash reference number
            <input
              className="gcash-ref"
              value={gcashRef}
              ref={gcashRefInput}
              onChange={(e) => setGcashRef(e.target.value)}
              placeholder="From the customer's app"
              autoFocus
            />
          </label>
          <p className="muted">Check that the amount on the customer's screen says {fmtMoney(props.total)}.</p>
          <div className={"change " + (gcashRef.trim() ? "gcash" : "idle")}>
            <span>PAID BY GCASH</span>
            <b>{fmtMoney(props.total)}</b>
          </div>
        </>
      )}

      {method === "cash" &&
        (tablet ? (
          <div className="pay-split">
            <div className="pay-split-info">{cashBody}</div>
            {/* The box above shows what is typed, so the pad shows only keys. */}
            <NumberPad value={receivedText} onChange={setReceivedText} decimal doubleZero showValue={false} />
          </div>
        ) : (
          cashBody
        ))}

      <div className="modal-actions">
        <button className="btn" onClick={props.onCancel}>
          Cancel <kbd>Esc</kbd>
        </button>
        <button
          className={"btn btn-big " + (method === "gcash" ? "btn-gcash" : "btn-primary")}
          disabled={!canPay}
          onClick={() => void complete()}
        >
          {busy ? "Saving…" : "Complete sale"} <kbd>Enter</kbd>
        </button>
      </div>
    </Modal>
  );
}

// ---- Receipt modal (transaction summary + Print) ----------------------------

function ReceiptModal(
  { receipt, actorId, onClose }: { receipt: Receipt; actorId: string; onClose: () => void },
) {
  const toast = useToast();
  const tablet = isTablet();
  const gcash = receipt.payment_method === "gcash";

  // Enter starts the next sale. A key still held down from the payment
  // dialog is ignored, so this cannot close before it has been seen.
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Enter on a focused button presses that button, as usual.
      const onButton = (e.target as HTMLElement | null)?.tagName === "BUTTON";
      if (e.key === "Enter" && !e.repeat && !e.defaultPrevented && !onButton) {
        e.preventDefault();
        close.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <Modal title="Sale complete" onClose={onClose}>
      <div className="done-head">
        <span className="done-tick">✓</span>
        <p>{receipt.receipt_number} · {gcash ? "GCash" : "Cash"}</p>
      </div>
      {/* What the cashier needs next: how much to hand back. */}
      <div className="done-change">
        <span>{gcash ? "PAID BY GCASH" : "CHANGE"}</span>
        <b>{fmtMoney(gcash ? receipt.total_centavos : receipt.change_centavos)}</b>
      </div>
      <pre className="receipt-preview">
        {[
          receipt.store_name,
          `Receipt  ${receipt.receipt_number}`,
          receipt.created_at_local + "   " + receipt.cashier_name,
          "--------------------------------",
          ...receipt.lines.map(
            (l) => `${l.item_name}\n  ${l.quantity} x ${fmtMoney(l.price_centavos)}  =  ${fmtMoney(l.line_total_centavos)}`
          ),
          "--------------------------------",
          receipt.discount_centavos > 0
            ? `Subtotal ${fmtMoney(receipt.subtotal_centavos)}\nDiscount -${fmtMoney(receipt.discount_centavos)}`
            : null,
          `TOTAL    ${fmtMoney(receipt.total_centavos)}`,
          `Payment  ${receipt.payment_method === "gcash" ? "GCash (" + receipt.gcash_reference + ")" : "Cash"}`,
          `Received ${fmtMoney(receipt.amount_received_centavos)}`,
          `CHANGE   ${fmtMoney(receipt.change_centavos)}`,
          "",
          "   THIS IS NOT A VALID RECEIPT",
        ]
          .filter((x) => x !== null)
          .join("\n")}
      </pre>
      <div className="modal-actions">
        <button
          className="btn btn-big"
          // Tablet only: printing from the tablet is not built yet (T7-09), so
          // the button is greyed out and says why, instead of failing when tapped.
          disabled={tablet}
          onClick={async () => {
            try {
              await printReceipt(actorId, receipt.sale_id);
              toast("Receipt sent to the printer.");
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Print Receipt
        </button>
        <button className="btn btn-primary btn-big" onClick={onClose}>
          New sale <kbd>Enter</kbd>
        </button>
        {tablet && <p className="muted modal-actions-note">Printing from the tablet comes in a later update.</p>}
      </div>
    </Modal>
  );
}

// ---- Small helper modals ----------------------------------------------------

function HoldLabelModal(props: { onCancel: () => void; onConfirm: (label: string) => void }) {
  const [label, setLabel] = useState("");
  const labelRef = useRef<HTMLInputElement>(null);
  useScanStrip(labelRef, setLabel);
  return (
    <Modal title="Hold this sale" onClose={props.onCancel}>
      <label className="field">
        A note so you remember whose it is
        <input ref={labelRef} value={label} onChange={(e) => setLabel(e.target.value)} placeholder='e.g. "Sir in gray jacket"' autoFocus />
      </label>
      <div className="modal-actions">
        <button className="btn" onClick={props.onCancel}>Cancel</button>
        <button className="btn btn-primary" onClick={() => props.onConfirm(label)}>Hold</button>
      </div>
    </Modal>
  );
}

function QuickAddModal(props: {
  barcode: string;
  onCancel: () => void;
  onConfirm: (name: string, priceCentavos: number) => void;
}) {
  const [name, setName] = useState("");
  const [priceText, setPriceText] = useState("");
  const nameRef = useRef<HTMLInputElement>(null);
  const priceRef = useRef<HTMLInputElement>(null);
  useScanStrip(nameRef, setName);
  useScanStrip(priceRef, setPriceText);
  const price = parsePesos(priceText);
  return (
    <Modal title="Item not found — quick add" onClose={props.onCancel}>
      <p className="muted">
        Barcode <code>{props.barcode}</code> is not in the system yet. Add it now with just a name
        and price; cost, category and stock can be completed later in Inventory.
      </p>
      <label className="field">
        Item name
        <input ref={nameRef} value={name} onChange={(e) => setName(e.target.value)} autoFocus />
      </label>
      <label className="field">
        Selling price
        <input ref={priceRef} value={priceText} onChange={(e) => setPriceText(e.target.value)} placeholder="0.00" inputMode="decimal" />
      </label>
      {pesosHint(priceText) && <p className="alert-row alert-danger" role="alert">{pesosHint(priceText)}</p>}
      <div className="modal-actions">
        <button className="btn" onClick={props.onCancel}>Cancel</button>
        <button
          className="btn btn-primary"
          disabled={!name.trim() || price === null}
          onClick={() => props.onConfirm(name.trim(), price!)}
        >
          Add item
        </button>
      </div>
    </Modal>
  );
}
