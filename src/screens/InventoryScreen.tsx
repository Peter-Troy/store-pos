// Admin dashboard: items, stock health, and recent sales.
//
// Today's figures used to live here as well. They moved to Analytics on
// 2026-11-16 so that there is exactly one place sales figures are worked out —
// two screens adding up the same money their own way is two answers waiting to
// disagree.
// Voiding a sale now walks through two steps: a reason, then an admin PIN
// typed on this PC — the engine refuses the void without a correct PIN.

import { useCallback, useEffect, useRef, useState } from "react";
import {
  adjustStock, listItems, listRecentSales, negativeStockItems, receiptPreview,
  removeItemImage, saveItem, setItemArchived, setItemImage, voidSale,
} from "../api";
import { AdminPinPrompt } from "../components/AdminPinPrompt";
import { ItemPicture, PreparedImage, prepareImage, useItemImage } from "../components/ItemPicture";
import { Modal, useToast } from "../components/ui";
import { fmtMoney, parsePesos, parsePieces, pesosHint } from "../money";

/** The engine's limits (src-tauri/src/limits.rs). The engine refuses anything past them. */
const MAX_MONEY_CENTAVOS = 100_000_000; // ₱1,000,000
const MAX_STOCK_PIECES = 99_999;
import { ItemRow, NegativeStockItem, SaleSummary, Session } from "../types";
import { PER_PAGE, Pager, usePaged } from "../components/Pager";

type Tab = "items" | "alerts" | "sales";

export default function InventoryScreen({
  session,
  initialSearch = "",
  initialShowArchived = false,
  onTodaysSales,
}: {
  session: Session;
  /** Analytics can send the admin straight to one item. The screen is thrown
   *  away when the tab changes, so seeding the search box on mount is enough. */
  initialSearch?: string;
  /** An archived item is hidden by default, so arriving at one would show an
   *  empty list. When Analytics sends us to one, start with them shown. */
  initialShowArchived?: boolean;
  /** Takes the admin to Analytics, already set to today. */
  onTodaysSales?: () => void;
}) {
  const [tab, setTab] = useState<Tab>("items");
  return (
    <div className="inventory">
      <nav className="subtabs">
        <button className={tab === "items" ? "tab active" : "tab"} onClick={() => setTab("items")}>Items</button>
        <button className={tab === "alerts" ? "tab active" : "tab"} onClick={() => setTab("alerts")}>Stock alerts</button>
        {/* Not a tab of its own any more: the figures live in Analytics. */}
        {onTodaysSales && (
          <button className="tab" onClick={onTodaysSales}>Today's sales →</button>
        )}
        <button className={tab === "sales" ? "tab active" : "tab"} onClick={() => setTab("sales")}>Recent sales</button>
      </nav>
      {tab === "items" && (
        <ItemsTab
          session={session}
          initialSearch={initialSearch}
          initialShowArchived={initialShowArchived}
        />
      )}
      {tab === "alerts" && <AlertsTab session={session} />}
      {tab === "sales" && <SalesTab session={session} />}
    </div>
  );
}

// ---- Items ------------------------------------------------------------------

function ItemsTab({
  session,
  initialSearch,
  initialShowArchived,
}: {
  session: Session;
  initialSearch: string;
  initialShowArchived: boolean;
}) {
  const toast = useToast();
  const [search, setSearch] = useState(initialSearch);
  const [showArchived, setShowArchived] = useState(initialShowArchived);
  const [items, setItems] = useState<ItemRow[]>([]);
  const [editing, setEditing] = useState<ItemRow | null | "new">(null);
  const [adjusting, setAdjusting] = useState<ItemRow | null>(null);

  const refresh = useCallback(() => {
    listItems(search, showArchived).then(setItems).catch((e) => toast(String(e), "error"));
  }, [search, showArchived, toast]);
  useEffect(refresh, [refresh]);

  // A shop with a long catalogue should not draw every row at once.
  const paged = usePaged(items, PER_PAGE.items, `${search}|${showArchived}`);

  return (
    <section className="panel">
      <div className="toolbar">
        <input className="search" placeholder="Search items" value={search} onChange={(e) => setSearch(e.target.value)} />
        <label className="check">
          <input type="checkbox" checked={showArchived} onChange={(e) => setShowArchived(e.target.checked)} />
          show archived
        </label>
        <button className="btn btn-primary" onClick={() => setEditing("new")}>+ Add item</button>
      </div>
      <table className="table">
        <thead>
          <tr>
            <th>Name</th><th>Category</th><th className="col-barcode">Barcode</th>
            <th className="num">Price</th><th className="num">Cost</th><th className="num">Stock</th><th></th>
          </tr>
        </thead>
        <tbody>
          {paged.rows.map((it) => (
            <tr key={it.id} className={it.archived ? "row-archived" : ""}>
              <td>
                <span className="name-cell">
                <ItemPicture id={it.id} name={it.name} version={it.image_version} className="item-pic-thumb" />
                <span>
                {it.name}
                {it.archived && <span className="badge">archived</span>}
                {!it.archived && it.low_stock_threshold > 0 && it.stock <= it.low_stock_threshold && (
                  <span className="badge badge-warn">low stock</span>
                )}
                {it.stock < 0 && <span className="badge badge-danger">negative</span>}
                </span>
                </span>
              </td>
              <td>{it.category}</td>
              <td className="col-barcode">{it.barcode ?? ""}</td>
              <td className="num">{fmtMoney(it.price_centavos)}</td>
              <td className="num">{fmtMoney(it.cost_centavos)}</td>
              <td className="num">{it.stock}</td>
              <td className="row-actions">
                <button className="btn btn-small" onClick={() => setEditing(it)}>Edit</button>
                <button className="btn btn-small" onClick={() => setAdjusting(it)}>Stock</button>
                <button
                  className="btn btn-small"
                  onClick={async () => {
                    try {
                      await setItemArchived(it.id, !it.archived, session.user_id);
                      refresh();
                    } catch (e) {
                      toast(String(e), "error");
                    }
                  }}
                >
                  {it.archived ? "Unarchive" : "Archive"}
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pager paged={paged} what="items" />

      {editing && (
        <ItemEditModal
          item={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => { setEditing(null); refresh(); }}
          actorId={session.user_id}
        />
      )}
      {adjusting && (
        <AdjustStockModal
          item={adjusting}
          actorId={session.user_id}
          onClose={() => setAdjusting(null)}
          onDone={() => { setAdjusting(null); refresh(); }}
        />
      )}
    </section>
  );
}

function ItemEditModal(props: {
  item: ItemRow | null;
  actorId: string;
  onClose: () => void;
  onSaved: () => void;
}) {
  const toast = useToast();
  const it = props.item;
  const [name, setName] = useState(it?.name ?? "");
  const [barcode, setBarcode] = useState(it?.barcode ?? "");
  const [sku, setSku] = useState(it?.sku ?? "");
  const [category, setCategory] = useState(it?.category ?? "");
  const [priceText, setPriceText] = useState(it ? (it.price_centavos / 100).toFixed(2) : "");
  const [costText, setCostText] = useState(it ? (it.cost_centavos / 100).toFixed(2) : "");
  const [threshold, setThreshold] = useState(String(it?.low_stock_threshold ?? 0));
  const [initialStock, setInitialStock] = useState("");

  // Picture: what is saved now, plus a change waiting for the Save button.
  // `picked` = a new picture to save; `removed` = take the saved one away.
  const savedPicture = useItemImage(it?.id ?? "", it?.image_version ?? null);
  const [picked, setPicked] = useState<PreparedImage | null>(null);
  const [removed, setRemoved] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const shownPicture = picked?.url ?? (removed ? null : savedPicture);

  const price = parsePesos(priceText);
  const cost = costText.trim() === "" ? 0 : parsePesos(costText);
  // The engine's limits (limits.rs, finding F7-14), said here first: a number
  // far too big for a real shop (a slip, or a barcode scanned into the wrong
  // box) would otherwise only get a technical error back.
  // Empty means 0; anything else must be a whole number of pieces (F7-23).
  const levelNum = threshold.trim() === "" ? 0 : parsePieces(threshold);
  const openingNum = initialStock.trim() === "" ? 0 : parsePieces(initialStock);
  const limitProblem =
    // A misplaced comma ("12,50") first: it used to be read as ₱1,250 (F7-22).
    pesosHint(priceText) ? `Selling price: ${pesosHint(priceText)}`
    : pesosHint(costText) ? `Cost: ${pesosHint(costText)}`
    : price !== null && price > MAX_MONEY_CENTAVOS ? "A price can be at most ₱1,000,000."
    : cost !== null && cost > MAX_MONEY_CENTAVOS ? "A cost can be at most ₱1,000,000."
    : levelNum === null ? "The low-stock level must be a whole number of pieces, 0 or more, e.g. 10 or 1,000."
    : !it && openingNum === null ? "Opening stock must be a whole number of pieces, 0 or more, e.g. 24 or 1,000."
    : levelNum < 0 || levelNum > MAX_STOCK_PIECES ? "The low-stock level must be between 0 and 99,999."
    : !it && openingNum !== null && (openingNum < 0 || openingNum > MAX_STOCK_PIECES) ? "Opening stock must be between 0 and 99,999."
    : null;

  return (
    <Modal title={it ? `Edit: ${it.name}` : "Add item"} onClose={props.onClose}>
      {/* Barcode comes first, with the cursor already in it, so a scanner gun (which just
          types the code and presses Enter) fills the right box. Enter then moves on to Name. */}
      <label className="field">
        Barcode (scan it here, or leave empty)
        <input
          value={barcode}
          onChange={(e) => setBarcode(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              nameRef.current?.focus();
            }
          }}
          autoFocus={!it}
        />
      </label>
      <label className="field">Name<input ref={nameRef} value={name} onChange={(e) => setName(e.target.value)} autoFocus={!!it} /></label>

      <div className="pic-edit">
        {shownPicture ? (
          <img className="item-pic item-pic-edit" src={shownPicture} alt="Item picture" />
        ) : (
          <span className="item-pic item-pic-edit item-pic-empty">No picture</span>
        )}
        <div className="pic-edit-actions">
          <input
            ref={fileRef}
            className="file-hidden"
            type="file"
            accept="image/*"
            tabIndex={-1}
            onChange={async (e) => {
              const file = e.target.files?.[0];
              e.target.value = ""; // so the same file can be chosen again
              if (!file) return;
              try {
                setPicked(await prepareImage(file));
                setRemoved(false);
              } catch (err) {
                toast(err instanceof Error ? err.message : String(err), "error");
              }
            }}
          />
          <button type="button" className="btn btn-small" onClick={() => fileRef.current?.click()}>
            {shownPicture ? "Change picture…" : "Add a picture…"}
          </button>
          {shownPicture && (
            <button
              type="button"
              className="btn btn-small btn-danger"
              onClick={() => { setPicked(null); setRemoved(true); }}
            >
              Remove picture
            </button>
          )}
          <p className="muted">Optional. Shown on the cashier screen. Any photo works; it is shrunk automatically.</p>
        </div>
      </div>

      <div className="field-row">
        <label className="field">SKU<input value={sku} onChange={(e) => setSku(e.target.value)} /></label>
        <label className="field">Category<input value={category} onChange={(e) => setCategory(e.target.value)} /></label>
      </div>
      <div className="field-row">
        <label className="field">Low-stock alert at<input inputMode="numeric" value={threshold} onChange={(e) => setThreshold(e.target.value)} /></label>
      </div>
      <div className="field-row">
        <label className="field">Selling price<input inputMode="decimal" value={priceText} onChange={(e) => setPriceText(e.target.value)} placeholder="0.00" /></label>
        <label className="field">Cost (what you pay)<input inputMode="decimal" value={costText} onChange={(e) => setCostText(e.target.value)} placeholder="0.00" /></label>
      </div>
      {!it && (
        <label className="field">
          Opening stock (pieces on the shelf right now)
          <input inputMode="numeric" value={initialStock} onChange={(e) => setInitialStock(e.target.value)} placeholder="0" />
        </label>
      )}
      {it && <p className="muted">Price changes are written to the activity log.</p>}
      {limitProblem && (
        <p className="alert-row alert-danger" role="alert">
          {limitProblem}
        </p>
      )}
      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        <button
          className="btn btn-primary"
          disabled={!name.trim() || price === null || cost === null || limitProblem !== null}
          onClick={async () => {
            try {
              const savedId = await saveItem({
                id: it?.id ?? null,
                name: name.trim(),
                barcode: barcode.trim() || null,
                sku: sku.trim() || null,
                category: category.trim(),
                price_centavos: price!,
                cost_centavos: cost!,
                // Save is disabled while either is unreadable (limitProblem), so both are numbers here.
                low_stock_threshold: levelNum!,
                initial_stock: it ? null : openingNum!,
                actor_id: props.actorId,
              });
              // The item is saved first, so a brand-new item has an id to attach the picture to.
              try {
                if (picked) await setItemImage(props.actorId, savedId, picked.mime, picked.dataBase64);
                else if (removed && it?.image_version != null) await removeItemImage(props.actorId, savedId);
              } catch (e) {
                toast(`The item was saved, but its picture was not: ${String(e)}`, "error");
              }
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

function AdjustStockModal(props: {
  item: ItemRow;
  actorId: string;
  onClose: () => void;
  onDone: () => void;
}) {
  const toast = useToast();
  const [type, setType] = useState<"restock" | "damage" | "correction">("restock");
  const [qtyText, setQtyText] = useState("");
  const [reason, setReason] = useState("");
  // Restock and damage take a plain count; only a correction may carry a minus
  // sign (F7-23: parseInt read "1,000" as 1). Restock adds, damage removes.
  const parsed = parsePieces(qtyText, type === "correction");
  const qty = parsed ?? NaN;
  const signed = type === "restock" ? Math.abs(qty) : type === "damage" ? -Math.abs(qty) : qty;
  const unreadable = qtyText.trim() !== "" && parsed === null;
  // The engine's limit (limits.rs, finding F7-14), said here before sending.
  const tooBig = Number.isFinite(qty) && Math.abs(qty) > MAX_STOCK_PIECES;

  return (
    <Modal title={`Stock: ${props.item.name} (now ${props.item.stock})`} onClose={props.onClose}>
      <div className="pay-methods">
        {(["restock", "damage", "correction"] as const).map((t) => (
          <button key={t} className={"btn" + (type === t ? " btn-primary" : "")} onClick={() => setType(t)}>
            {t === "restock" ? "Restock" : t === "damage" ? "Damage" : "Correction"}
          </button>
        ))}
      </div>
      <label className="field">
        {type === "correction" ? "Change (use - to subtract, e.g. -3)" : "How many pieces"}
        {/* A number keyboard on a touch screen, except for a correction, which may
            need a minus sign that Android's number keyboard does not always have. */}
        <input
          inputMode={type === "correction" ? "text" : "numeric"}
          value={qtyText}
          onChange={(e) => setQtyText(e.target.value)}
          autoFocus
        />
      </label>
      <label className="field">
        Reason
        <input value={reason} onChange={(e) => setReason(e.target.value)} placeholder='e.g. "Delivery from supplier"' />
      </label>
      {unreadable && (
        <p className="alert-row alert-danger" role="alert">
          {type === "correction"
            ? "Type a whole number of pieces, e.g. 3, -3 or 1,000."
            : "Type a whole number of pieces, e.g. 3 or 1,000 (no minus sign: Damage already takes stock away)."}
        </p>
      )}
      {tooBig && (
        <p className="alert-row alert-danger" role="alert">
          One adjustment can change stock by at most 99,999.
        </p>
      )}
      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        <button
          className="btn btn-primary"
          disabled={!Number.isFinite(qty) || qty === 0 || !reason.trim() || tooBig}
          onClick={async () => {
            try {
              const newLevel = await adjustStock({
                item_id: props.item.id,
                quantity_change: signed,
                movement_type: type,
                reason: reason.trim(),
                actor_id: props.actorId,
              });
              toast(`Stock of ${props.item.name} is now ${newLevel}.`);
              props.onDone();
            } catch (e) {
              toast(String(e), "error");
            }
          }}
        >
          Apply
        </button>
      </div>
    </Modal>
  );
}

// ---- Stock alerts -------------------------------------------------------------

function AlertsTab({ session }: { session: Session }) {
  const toast = useToast();
  const [low, setLow] = useState<ItemRow[]>([]);
  const [negative, setNegative] = useState<NegativeStockItem[]>([]);
  /// Whether each list was actually read. An empty list and a list that could
  /// not be read look identical on screen, and "None" is the dangerous one of
  /// the two to show by mistake: it reads as all clear.
  const [loaded, setLoaded] = useState({ low: false, negative: false });
  useEffect(() => {
    listItems("")
      .then((items) => {
        setLow(items.filter((i) => i.low_stock_threshold > 0 && i.stock <= i.low_stock_threshold));
        setLoaded((l) => ({ ...l, low: true }));
      })
      .catch((e) => toast(String(e), "error"));
    negativeStockItems(session.user_id)
      .then((rows) => {
        setNegative(rows);
        setLoaded((l) => ({ ...l, negative: true }));
      })
      .catch((e) => toast(String(e), "error"));
  }, [session.user_id, toast]);
  const pagedNegative = usePaged(negative, PER_PAGE.lines);
  const pagedLow = usePaged(low, PER_PAGE.lines);

  return (
    <section className="panel">
      <h3>Negative stock — needs review</h3>
      <p className="muted">
        Usually means sales outran a missed delivery entry. Fix with a stock correction once counted.
      </p>
      {negative.length === 0 && (
        <p className="muted">{loaded.negative ? "None. 👍" : "Could not read this list."}</p>
      )}
      {pagedNegative.rows.map((n) => (
        <div key={n.item_id} className="alert-row alert-danger">{n.name} — stock {n.stock}</div>
      ))}
      <Pager paged={pagedNegative} what="items" />
      <h3>Low stock</h3>
      {low.length === 0 && (
        <p className="muted">
          {loaded.low ? "Nothing is low right now." : "Could not read this list."}
        </p>
      )}
      {pagedLow.rows.map((i) => (
        <div key={i.id} className="alert-row alert-warn">
          {i.name} — {i.stock} left (alert at {i.low_stock_threshold})
        </div>
      ))}
      <Pager paged={pagedLow} what="items" />
    </section>
  );
}

// ---- Recent sales (view + void) --------------------------------------------------

function SalesTab({ session }: { session: Session }) {
  const toast = useToast();
  const [sales, setSales] = useState<SaleSummary[]>([]);
  const [preview, setPreview] = useState<string | null>(null);
  /** Step 1 of a void: collect the reason. */
  const [voiding, setVoiding] = useState<SaleSummary | null>(null);
  /** Step 2 of a void: an admin types their PIN. */
  const [approving, setApproving] = useState<{ sale: SaleSummary; reason: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(() => {
    listRecentSales(session.user_id).then(setSales);
  }, [session.user_id]);
  useEffect(refresh, [refresh]);
  const paged = usePaged(sales, PER_PAGE.sales);

  return (
    <section className="panel">
      <table className="table">
        <thead>
          <tr><th>Receipt #</th><th>Time</th><th>Cashier</th><th>Total</th><th>Paid by</th><th>Status</th><th></th></tr>
        </thead>
        <tbody>
          {paged.rows.map((s) => (
            <tr key={s.sale_id} className={s.status === "voided" ? "row-archived" : ""}>
              <td>{s.receipt_number}</td>
              <td>{s.created_at_local}</td>
              <td>{s.cashier_name}</td>
              <td>{fmtMoney(s.total_centavos)}</td>
              <td>{s.payment_method === "gcash" ? "GCash" : "Cash"}</td>
              <td>{s.status}</td>
              <td className="row-actions">
                <button className="btn btn-small" onClick={async () => setPreview(await receiptPreview(session.user_id, s.sale_id))}>
                  View
                </button>
                {s.status === "completed" && (
                  <button className="btn btn-small btn-danger" onClick={() => setVoiding(s)}>Void</button>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pager paged={paged} what="sales" />

      {preview && (
        <Modal title="Receipt" onClose={() => setPreview(null)}>
          <pre className="receipt-preview">{preview}</pre>
        </Modal>
      )}

      {voiding && (
        <VoidReasonModal
          sale={voiding}
          onClose={() => setVoiding(null)}
          onContinue={(reason) => {
            setApproving({ sale: voiding, reason });
            setVoiding(null);
          }}
        />
      )}

      {approving && (
        <AdminPinPrompt
          title={`Void sale ${approving.sale.receipt_number}`}
          explanation={`Voiding ${fmtMoney(approving.sale.total_centavos)} — "${approving.reason}". The stock goes back and the void is logged.`}
          defaultAdminId={session.user_id}
          busy={busy}
          onCancel={() => setApproving(null)}
          onConfirm={async (adminId, pin) => {
            setBusy(true);
            try {
              await voidSale(approving.sale.sale_id, adminId, pin, approving.reason);
              toast(`Sale ${approving.sale.receipt_number} voided; stock restored.`);
              setApproving(null);
              refresh();
            } catch (e) {
              toast(String(e), "error");
            } finally {
              setBusy(false);
            }
          }}
        />
      )}
    </section>
  );
}

function VoidReasonModal(props: {
  sale: SaleSummary;
  onClose: () => void;
  onContinue: (reason: string) => void;
}) {
  const [reason, setReason] = useState("");
  return (
    <Modal title={`Void sale ${props.sale.receipt_number}?`} onClose={props.onClose}>
      <p className="muted">
        This marks the sale as voided and puts the stock back. The sale stays in the history —
        nothing is deleted. An admin will be asked to approve with their PIN on the next step.
      </p>
      <label className="field">
        Reason
        <input value={reason} onChange={(e) => setReason(e.target.value)} placeholder='e.g. "Wrong item rung up"' autoFocus />
      </label>
      <div className="modal-actions">
        <button className="btn" onClick={props.onClose}>Cancel</button>
        <button className="btn btn-danger" disabled={!reason.trim()} onClick={() => props.onContinue(reason.trim())}>
          Continue to approval
        </button>
      </div>
    </Modal>
  );
}
