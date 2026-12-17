// Analytics: how the store is doing over a period the admin chooses.
//
// Admin only. The tab is hidden from a cashier, but that is only tidiness —
// the engine refuses every analytics command to anyone who is not an admin.
//
// Everything on this screen is worked out from this PC's own database, so it
// works with no internet. It only reads: nothing here changes a sale, an item
// or stock, and nothing is sent to the cloud.

import { useEffect, useMemo, useState } from "react";
import {
  analyticsItems, analyticsPeople, analyticsStock, analyticsSummary, analyticsTime,
  exportReportCsv,
} from "../api";
import { BusyGrid, ChartCard, PaymentSplit, RankedBars, SalesTrend } from "../components/charts";
import { fmtMoney } from "../money";
import { useToast } from "../components/ui";
import type {
  AnalyticsItems, AnalyticsPeople, AnalyticsStock, AnalyticsSummary, AnalyticsTime, ItemFigures,
  PeriodFigures, Session, StockRow,
} from "../types";
import { PER_PAGE, Pager, usePaged } from "../components/Pager";
import { isTablet } from "../platform";

type PresetId = "today" | "yesterday" | "last7" | "last30" | "thisMonth" | "lastMonth" | "custom";

const PRESETS: { id: PresetId; label: string }[] = [
  { id: "today", label: "Today" },
  { id: "yesterday", label: "Yesterday" },
  { id: "last7", label: "Last 7 days" },
  { id: "last30", label: "Last 30 days" },
  { id: "thisMonth", label: "This month" },
  { id: "lastMonth", label: "Last month" },
  { id: "custom", label: "Choose dates" },
];

// ---- Dates ------------------------------------------------------------------
// Worked out from the PC's own clock, the same clock that stamps a sale's day,
// so "today" on this screen is the same "today" the till recorded.

const iso = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

function presetRange(id: PresetId): { start: string; end: string } {
  const now = new Date();
  const shift = (days: number) => {
    const d = new Date(now);
    d.setDate(d.getDate() + days);
    return d;
  };
  switch (id) {
    case "today":
      return { start: iso(now), end: iso(now) };
    case "yesterday":
      return { start: iso(shift(-1)), end: iso(shift(-1)) };
    case "last7":
      return { start: iso(shift(-6)), end: iso(now) };
    case "last30":
      return { start: iso(shift(-29)), end: iso(now) };
    case "thisMonth":
      return { start: iso(new Date(now.getFullYear(), now.getMonth(), 1)), end: iso(now) };
    case "lastMonth": {
      const first = new Date(now.getFullYear(), now.getMonth() - 1, 1);
      const last = new Date(now.getFullYear(), now.getMonth(), 0);
      return { start: iso(first), end: iso(last) };
    }
    default:
      return { start: iso(shift(-6)), end: iso(now) };
  }
}

/** "1 to 7 November 2026", or a single day as "7 November 2026". */
function inWords(start: string, end: string): string {
  const a = new Date(`${start}T00:00:00`);
  const b = new Date(`${end}T00:00:00`);
  const day = (d: Date) => d.getDate();
  const monthYear = (d: Date) => d.toLocaleDateString("en-PH", { month: "long", year: "numeric" });
  if (start === end) return `${day(a)} ${monthYear(a)}`;
  if (monthYear(a) === monthYear(b)) return `${day(a)} to ${day(b)} ${monthYear(a)}`;
  return `${day(a)} ${monthYear(a)} to ${day(b)} ${monthYear(b)}`;
}

// ---- The screen -------------------------------------------------------------

export default function AnalyticsScreen({
  session,
  onOpenItem,
  startOnToday = 0,
}: {
  session: Session;
  /** Changes when something outside asks for today's figures (Inventory's
   *  "Today's sales" link). A counter rather than a flag, so asking twice
   *  works twice. Zero means nobody asked. */
  startOnToday?: number;
  /** Take the admin to this item in Inventory, where it can be edited.
   *  `archived` so Inventory knows to show archived items, or the list it
   *  lands on would be empty. */
  onOpenItem?: (name: string, archived: boolean) => void;
}) {
  const toast = useToast();
  const [preset, setPreset] = useState<PresetId>(startOnToday > 0 ? "today" : "last7");
  const [range, setRange] = useState(() => presetRange(startOnToday > 0 ? "today" : "last7"));
  const [summary, setSummary] = useState<AnalyticsSummary | null>(null);
  const [time, setTime] = useState<AnalyticsTime | null>(null);
  const [items, setItems] = useState<AnalyticsItems | null>(null);
  const [stock, setStock] = useState<AnalyticsStock | null>(null);
  const [people, setPeople] = useState<AnalyticsPeople | null>(null);
  const [saving, setSaving] = useState(false);
  const [loading, setLoading] = useState(true);
  /// Bumped by the Refresh button. Choosing the period already on screen
  /// changes nothing the loaders watch, so without this there was no way to
  /// pick up sales made since the page opened (owner, Step 6 testing).
  const [reloads, setReloads] = useState(0);

  // A half-typed custom date is not worth asking the engine about.
  const usable = range.start !== "" && range.end !== "";

  useEffect(() => {
    if (!usable) return;
    // Clicking through periods quickly fires several requests. Without this
    // guard a slow earlier answer can land last and sit under the wrong
    // heading, which would be worse than showing nothing.
    let abandoned = false;
    setLoading(true);
    Promise.all([
      analyticsSummary(session.user_id, range.start, range.end),
      analyticsTime(session.user_id, range.start, range.end),
      analyticsItems(session.user_id, range.start, range.end),
      analyticsPeople(session.user_id, range.start, range.end),
    ])
      .then(([s, t, i, p]) => {
        if (abandoned) return;
        setSummary(s);
        setTime(t);
        setItems(i);
        setPeople(p);
      })
      .catch((e) => {
        if (!abandoned) toast(String(e), "error");
      })
      .finally(() => {
        if (!abandoned) setLoading(false);
      });
    return () => {
      abandoned = true;
    };
  }, [session.user_id, range.start, range.end, usable, toast, reloads]);

  // Stock is what is on the shelf NOW and the selling rate is always the last
  // 30 days, so this does not change when the period does. Fetched once.
  useEffect(() => {
    let abandoned = false;
    analyticsStock(session.user_id)
      .then((s) => !abandoned && setStock(s))
      .catch((e) => !abandoned && toast(String(e), "error"));
    return () => {
      abandoned = true;
    };
  }, [session.user_id, toast, reloads]);

  const choose = (id: PresetId) => {
    setPreset(id);
    // "Today" is worked out fresh on every click, so a till left running
    // overnight does not keep showing yesterday.
    if (id !== "custom") setRange(presetRange(id));
  };

  const cur = summary?.current;
  const prev = summary?.previous;
  const empty = !loading && cur?.sales_count === 0 && cur?.voided_count === 0;

  return (
    <div className="analytics">
      {/* Filters scope everything below them, so every figure agrees. */}
      <div className="period-row">
        {PRESETS.map((p) => (
          <button
            key={p.id}
            className={preset === p.id ? "btn btn-small btn-chosen" : "btn btn-small"}
            onClick={() => choose(p.id)}
          >
            {p.label}
          </button>
        ))}
        {preset === "custom" && (
          <span className="custom-dates">
            {/* An emptied box keeps the last good date rather than asking the
                engine about nothing and showing an error. */}
            <input
              type="date"
              value={range.start}
              max={range.end}
              onChange={(e) => e.target.value && setRange((r) => ({ ...r, start: e.target.value }))}
              aria-label="Start date"
            />
            <span className="muted">to</span>
            <input
              type="date"
              value={range.end}
              min={range.start}
              onChange={(e) => e.target.value && setRange((r) => ({ ...r, end: e.target.value }))}
              aria-label="End date"
            />
          </span>
        )}
        {/* Sales made since the page opened (here or synced from another PC)
            only show after this. Press Sync now first for other PCs' newest. */}
        <button
          className="btn btn-small period-refresh"
          disabled={loading}
          onClick={() => setReloads((n) => n + 1)}
          title="Show sales made since this page was opened"
        >
          {loading ? "Refreshing…" : "↻ Refresh"}
        </button>
      </div>

      {summary && (
        <div className="toolbar export-row">
          <button
            className="btn"
            /* Also disabled while new figures are on the way: `summary` still
               holds the OLD period until they land, so a click in that gap
               would quietly export the period you just left. */
            disabled={saving || loading}
            onClick={async () => {
              if (saving) return; // two clicks in one tick both pass `disabled`
              setSaving(true);
              try {
                const r = await exportReportCsv(session.user_id, summary.start_date, summary.end_date);
                // Name the period back, so a file for the wrong days is obvious.
                if (!r.saved) toast("Not saved. Nothing left the tablet.");
                else if (isTablet()) toast(`Saved ${inWords(summary.start_date, summary.end_date)} — ${r.rows} rows.`);
                else toast(`Saved ${inWords(summary.start_date, summary.end_date)} — ${r.rows} rows — to ${r.path}`);
              } catch (e) {
                toast(String(e), "error");
              } finally {
                setSaving(false);
              }
            }}
          >
            {saving ? "Saving…" : isTablet() ? "Save as spreadsheet…" : "Save as spreadsheet"}
          </button>
          <span className="muted">
            Opens in Excel or Google Sheets. It shows your costs and profit, so keep it private.
          </span>
        </div>
      )}

      {/* Worded from what the engine actually measured, not from what is in
          the date boxes: if the two dates were typed the wrong way round the
          engine puts them in order, and the heading must say the same. */}
      <p className="period-words">
        <strong>
          {summary ? inWords(summary.start_date, summary.end_date) : inWords(range.start, range.end)}
        </strong>
        {summary && (
          <span className="muted">
            {" "}
            · compared with {inWords(summary.previous_start_date, summary.previous_end_date)}
          </span>
        )}
      </p>

      {/* While new figures load the old ones stay on screen, dimmed, so the
          page does not jump about between periods. */}
      <div className={loading ? "analytics-body is-loading" : "analytics-body"}>
        {empty && (
          <p className="empty-note">
            No sales in this period. Pick a different period, or check that the other PCs have
            synced.
          </p>
        )}

        {cur && prev && (
          <>
            {/* Row 1: the money first (big), then the counts that explain it.
                Row 2: smaller, the things to keep an eye on. */}
            <div className="tile-row">
              <Tile hero label="Total sales" value={fmtMoney(cur.sales_centavos)}
                delta={change(cur.sales_centavos, prev.sales_centavos)} />
              <Tile label="Number of sales" value={String(cur.sales_count)}
                delta={change(cur.sales_count, prev.sales_count)} />
              <Tile label="Average per sale" value={fmtMoney(cur.average_sale_centavos)}
                delta={change(cur.average_sale_centavos, prev.average_sale_centavos)} />
              <Tile label="Items sold" value={String(cur.items_sold)}
                delta={change(cur.items_sold, prev.items_sold)} />
            </div>

            <div className="tile-row tile-row-minor">
              <Tile label="Profit (sales minus cost)" value={fmtMoney(cur.profit_centavos)}
                delta={change(cur.profit_centavos, prev.profit_centavos)}
                note={margin(cur)} />
              <Tile label="Discounts given" value={fmtMoney(cur.discount_centavos)}
                delta={change(cur.discount_centavos, prev.discount_centavos)} upIsBad />
              <Tile label="Voided sales" value={String(cur.voided_count)}
                delta={change(cur.voided_count, prev.voided_count)} upIsBad
                note={cur.voided_count > 0 ? fmtMoney(cur.voided_centavos) : undefined} />
            </div>

            {summary && summary.no_cost_items.length > 0 && (
              <p className="alert-row alert-warn">
                Profit may look too high.{" "}
                {summary.no_cost_items.length === 1
                  ? "1 item sold has no cost entered: "
                  : `${summary.no_cost_items.length} items sold have no cost entered: `}
                {summary.no_cost_items.slice(0, 5).map((i) => i.name).join(", ")}
                {summary.no_cost_items.length > 5 && " and more"}. Add the cost in Inventory.
              </p>
            )}

            {time && (
              <ChartCard
                title={time.granularity === "hour" ? "Sales through the day" : "Sales over time"}
                hint="Completed sales only. Voided sales are not counted."
                table={<TimeTable rows={time.points} />}
              >
                <SalesTrend points={time.points} />
              </ChartCard>
            )}

            <div className="chart-pair">
              <ChartCard
                title="Cash and GCash"
                hint="How customers paid in this period."
                table={
                  <table className="table">
                    <tbody>
                      <tr><th>Cash</th><td>{fmtMoney(cur.cash_centavos)}</td></tr>
                      <tr><th>GCash</th><td>{fmtMoney(cur.gcash_centavos)}</td></tr>
                      <tr><th>Total</th><td>{fmtMoney(cur.sales_centavos)}</td></tr>
                    </tbody>
                  </table>
                }
              >
                <PaymentSplit cash={cur.cash_centavos} gcash={cur.gcash_centavos} />
              </ChartCard>

              {time && (
                <ChartCard
                  title="Busiest times"
                  hint="Each box is one hour of one weekday. The stronger the green, the more was sold."
                  table={<BusyTable heat={time.heat} />}
                >
                  <BusyGrid heat={time.heat} />
                </ChartCard>
              )}
            </div>

            {items && <ItemsSection data={items} onOpenItem={onOpenItem} />}
            {people && <PeopleSection data={people} />}
            {stock && <StockSection data={stock} onOpenItem={onOpenItem} />}
          </>
        )}
      </div>
    </div>
  );
}

// ---- Items, categories and what is not moving -------------------------------

type ItemSort = "sales" | "quantity" | "profit";

const SORTS: { id: ItemSort; label: string }[] = [
  { id: "sales", label: "Sales" },
  { id: "quantity", label: "Quantity" },
  { id: "profit", label: "Profit" },
];

/**
 * What sold, by item and by category, and what did not sell at all.
 *
 * The one thing to be careful about here: these sales figures are the line
 * totals, so they are BEFORE any discount given on the whole basket. The tiles
 * above are after. Both are labelled, because two figures that nearly agree are
 * worse than two that plainly do not.
 */
function ItemsSection({
  data,
  onOpenItem,
}: {
  data: AnalyticsItems;
  onOpenItem?: (name: string, archived: boolean) => void;
}) {
  const [sort, setSort] = useState<ItemSort>("sales");

  const sorted = useMemo(() => {
    const value = (i: ItemFigures) =>
      sort === "quantity" ? i.quantity : sort === "profit" ? i.profit_centavos : i.sales_centavos;
    // Copied before sorting: the engine's list is shared with the table view.
    return [...data.items].sort((a, b) => value(b) - value(a) || a.name.localeCompare(b.name));
  }, [data.items, sort]);

  // Reset to page 1 whenever this is a different list: a new sort, or a new
  // period. Both dates matter — a custom range can change only its end date.
  const period = `${data.start_date}|${data.end_date}`;
  const paged = usePaged(sorted, PER_PAGE.items, `${sort}|${period}`);
  const slow = usePaged(data.slow_movers, PER_PAGE.items, period);

  return (
    <>
      <section className="chart-card">
        <div className="chart-head">
          <div>
            <h3 className="chart-title">Best sellers</h3>
            <p className="chart-hint">
              Before whole-sale discounts, so these won't add up exactly to the totals above.
            </p>
          </div>
          <span className="sort-row">
            <span className="muted">Sort by</span>
            {SORTS.map((s) => (
              <button
                key={s.id}
                className={sort === s.id ? "btn btn-small btn-chosen" : "btn btn-small"}
                onClick={() => setSort(s.id)}
                aria-pressed={sort === s.id}
              >
                {s.label}
              </button>
            ))}
          </span>
        </div>

        {data.items.length === 0 ? (
          <p className="muted">Nothing sold in this period.</p>
        ) : (
          <>
            <table className="table">
              <thead>
                <tr>
                  <th>Item</th>
                  <th>Category</th>
                  <th className="num">Sold</th>
                  <th className="num">Sales</th>
                  <th className="num">Profit</th>
                </tr>
              </thead>
              <tbody>
                {paged.rows.map((i) => (
                  <tr key={i.item_id}>
                    <td>
                      {onOpenItem ? (
                        <button
                          className="link-button"
                          onClick={() => onOpenItem(i.name, i.archived)}
                        >
                          {i.name}
                        </button>
                      ) : (
                        i.name
                      )}
                      {i.archived && <span className="badge">archived</span>}
                    </td>
                    <td className="muted">{i.category}</td>
                    <td className="num">{i.quantity}</td>
                    <td className="num">{fmtMoney(i.sales_centavos)}</td>
                    <td className="num">
                      {fmtMoney(i.profit_centavos)}
                      {i.cost_centavos === 0 && (
                        <span className="badge badge-warn" title="No cost entered, so this is the full price">
                          no cost
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            <Pager paged={paged} what="items" />
          </>
        )}
      </section>

      <div className="chart-pair">
        <ChartCard
          title="Sales by category"
          hint="Before whole-sale discounts."
          table={<CategoryTable data={data} />}
        >
          <RankedBars
            rows={data.categories.map((c) => ({
              key: c.category,
              label: c.category,
              value: c.sales_centavos,
            }))}
            what="categories"
          />
        </ChartCard>

        <section className="chart-card">
          <div className="chart-head">
            <div>
              <h3 className="chart-title">Not moving</h3>
              <p className="chart-hint">
                In stock but not sold in this period. Most money tied up first.
              </p>
            </div>
          </div>
          {data.slow_movers.length === 0 ? (
            <p className="muted">Everything in stock sold at least once in this period.</p>
          ) : (
            <>
              <p className="stat-line">
                <strong>{fmtMoney(data.slow_mover_value_centavos)}</strong>
                <span className="muted"> tied up in {data.slow_movers.length} item
                  {data.slow_movers.length === 1 ? "" : "s"}</span>
              </p>
              <table className="table">
                <thead>
                  <tr>
                    <th>Item</th>
                    <th className="num">In stock now</th>
                    <th className="num">Value</th>
                    <th>Last sold</th>
                  </tr>
                </thead>
                <tbody>
                  {slow.rows.map((m) => (
                    <tr key={m.item_id}>
                      <td>
                        {onOpenItem ? (
                          <button className="link-button" onClick={() => onOpenItem(m.name, false)}>
                            {m.name}
                          </button>
                        ) : (
                          m.name
                        )}
                      </td>
                      <td className="num">{m.stock}</td>
                      <td className="num">{fmtMoney(m.value_centavos)}</td>
                      <td className="muted">
                        {m.last_sold_date
                          ? inWords(m.last_sold_date, m.last_sold_date)
                          : `not since ${inWords(data.last_sold_since, data.last_sold_since)}`}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <Pager paged={slow} what="items" />
            </>
          )}
        </section>
      </div>
    </>
  );
}

function share(part: number, whole: number): string {
  if (whole <= 0) return "—";
  const pct = (part / whole) * 100;
  // Under half a percent reads as "0%", which looks like nothing sold.
  return pct > 0 && pct < 0.5 ? "under 1%" : `${Math.round(pct)}%`;
}

function CategoryTable({ data }: { data: AnalyticsItems }) {
  const paged = usePaged(data.categories, PER_PAGE.lines, `${data.start_date}|${data.end_date}`);
  return (
    <>
      <table className="table">
        <thead>
          <tr>
            <th>Category</th>
            <th className="num">Sold</th>
            <th className="num">Sales</th>
            <th className="num">Profit</th>
            <th className="num">Share</th>
          </tr>
        </thead>
        <tbody>
          {paged.rows.map((c) => (
            <tr key={c.category}>
              <td>{c.category}</td>
              <td className="num">{c.quantity}</td>
              <td className="num">{fmtMoney(c.sales_centavos)}</td>
              <td className="num">{fmtMoney(c.profit_centavos)}</td>
              <td className="num muted">{share(c.sales_centavos, data.items_sales_centavos)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pager paged={paged} what="categories" />
    </>
  );
}

// ---- People and PCs ---------------------------------------------------------

/**
 * How each person and each PC did over the period.
 *
 * Written carefully on purpose. A void count is not a verdict on anybody: a
 * customer changes their mind, a price goes in wrong, somebody is still
 * learning. So nothing here can be sorted or ranked by voids or by discounts,
 * and the order is by takings, the same order the rest of the screen uses.
 *
 * One thing to keep straight: a voided sale is NOT part of that person's sales
 * count, so the voided column is an extra figure, never a slice of the others.
 * Do not word it as "of those", and do not work out a percentage from it.
 */
function PeopleSection({ data }: { data: AnalyticsPeople }) {
  const staff = usePaged(data.cashiers, PER_PAGE.staff, `${data.start_date}|${data.end_date}`);

  return (
    <div className="chart-pair">
      <section className="chart-card">
        <div className="chart-head">
          <div>
            <h3 className="chart-title">Per cashier</h3>
            <p className="chart-hint">
              Completed sales only. Voided sales are counted separately in the last column.
            </p>
          </div>
        </div>
        {data.cashiers.length === 0 ? (
          <p className="muted">Nothing was rung up by anybody in this period.</p>
        ) : (
          <>
            <table className="table">
              <thead>
                <tr>
                  <th>Who</th>
                  <th className="num">Sales</th>
                  <th className="num">Number of sales</th>
                  <th className="num">Average sale</th>
                  <th className="num">Discounts given</th>
                  <th className="num">Sales later voided</th>
                </tr>
              </thead>
              <tbody>
                {staff.rows.map((c) => (
                  <tr key={c.user_id}>
                    <td>
                      {c.name}
                      {!c.active && <span className="badge">no longer active</span>}
                    </td>
                    <td className="num">
                      {c.sales_count === 0 ? (
                        <span className="muted">no completed sales</span>
                      ) : (
                        fmtMoney(c.sales_centavos)
                      )}
                    </td>
                    <td className="num">{c.sales_count}</td>
                    <td className="num">
                      {c.sales_count === 0 ? "—" : fmtMoney(c.average_sale_centavos)}
                    </td>
                    <td className="num">
                      {c.sales_count === 0 ? "—" : fmtMoney(c.discount_centavos)}
                    </td>
                    <td className="num muted">
                      {c.voided_count === 0
                        ? "none"
                        : `${c.voided_count} · ${fmtMoney(c.voided_centavos)}`}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            <Pager paged={staff} what="people" />
          </>
        )}
      </section>

      <section className="chart-card">
        <div className="chart-head">
          <div>
            {/* On a tablet the list holds PCs and tablets, so it says "counter" there. */}
            <h3 className="chart-title">{isTablet() ? "Per counter" : "Per PC"}</h3>
            <p className="chart-hint">
              {isTablet()
                ? "Which counter the sale was rung up on. A counter that has not synced yet will look quiet here."
                : "Which counter the sale was rung up on. A PC that has not synced yet will look quiet here."}
            </p>
          </div>
        </div>
        {data.devices.length === 0 ? (
          <p className="muted">No sales on any {isTablet() ? "counter" : "PC"} in this period.</p>
        ) : (
          <table className="table">
            <thead>
              <tr><th>{isTablet() ? "Counter" : "PC"}</th><th className="num">Sales</th><th className="num">Number of sales</th></tr>
            </thead>
            <tbody>
              {data.devices.map((d) => (
                <tr key={d.device_id}>
                  <td>{d.name}</td>
                  <td className="num">{fmtMoney(d.sales_centavos)}</td>
                  <td className="num">{d.sales_count}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </div>
  );
}

// ---- Stock on hand and what runs out next -----------------------------------

/** "2.5 a day", "under 1 a day". The engine sends the rate times 100. */
function perDay(x100: number): string {
  if (x100 <= 0) return "—";
  if (x100 < 100) return "under 1 a day";
  // One decimal place is as fine as this estimate deserves.
  return `${(Math.round(x100 / 10) / 10).toString()} a day`;
}

/** Days left, said the way a person would say it. */
function daysWords(days: number | null): string {
  if (days === null) return "not enough history";
  if (days === 0) return "out now";
  if (days === 1) return "about 1 day";
  return `about ${days} days`;
}

/**
 * What is on the shelf, what it is worth, and what to reorder.
 *
 * This section deliberately ignores the period picker above it. Stock is what
 * is there now, and "when will it run out?" is a question about now, so the
 * rate always comes from the last 30 days.
 */
function StockSection({
  data,
  onOpenItem,
}: {
  data: AnalyticsStock;
  onOpenItem?: (name: string, archived: boolean) => void;
}) {
  const out = usePaged(data.running_out, PER_PAGE.items, data.window_to);
  const low = usePaged(data.negative, PER_PAGE.lines, data.window_to);
  const name = (r: StockRow) =>
    onOpenItem ? (
      <button className="link-button" onClick={() => onOpenItem(r.name, false)}>{r.name}</button>
    ) : (
      r.name
    );

  return (
    <section className="chart-card">
      <div className="chart-head">
        <div>
          <h3 className="chart-title">Stock outlook</h3>
        </div>
      </div>

      <p className="stat-line">
        <strong>about {fmtMoney(data.total_value_centavos)}</strong>
        <span className="muted">
          {" "}in stock across {data.items_counted} item{data.items_counted === 1 ? "" : "s"}
        </span>
      </p>
      <p className="chart-hint">
        From the stock records at today's cost, not a shelf count.
      </p>
      {data.no_cost_count > 0 && (
        <p className="alert-row alert-warn">
          That figure is too low: {data.no_cost_count} item{data.no_cost_count === 1 ? " has" : "s have"}
          {" "}no cost entered. Add the cost in Inventory to count them.
        </p>
      )}

      {data.negative.length > 0 && (
        <>
          <p className="alert-row alert-danger">
            {data.negative.length === 1
              ? "1 item shows below zero"
              : `${data.negative.length} items show below zero`}
            . The records show more sold than received — usually a delivery that was never entered, a
            restock typed in after the sales, or another PC's restock that has not synced. Count the
            shelf and check your deliveries. {data.negative.length === 1 ? "It" : "They"} may also be
            genuinely sold out, so look before deciding not to reorder.
          </p>
          <table className="table">
            <thead>
              <tr>
                <th>Item</th>
                <th className="num">Says</th>
                <th className="num">Selling</th>
                <th>Category</th>
              </tr>
            </thead>
            <tbody>
              {low.rows.map((r) => (
                <tr key={r.item_id} className="row-alarm">
                  <td>{name(r)}</td>
                  <td className="num">{r.stock}</td>
                  <td className="num muted">{perDay(r.per_day_x100)}</td>
                  <td className="muted">{r.category}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pager paged={low} what="items" />
        </>
      )}

      <h4 className="sub-head">Runs out next</h4>
      {data.running_out.length === 0 ? (
        <p className="muted">
          Nothing is close to running out. An item needs to have sold on at least three separate days
          before this can say anything useful about it.
        </p>
      ) : (
        <>
          <table className="table">
            <thead>
              <tr>
                <th>Item</th>
                <th className="num">In stock</th>
                <th className="num">Selling</th>
                <th>Runs out in</th>
              </tr>
            </thead>
            <tbody>
              {out.rows.map((r) => (
                <tr key={r.item_id}>
                  <td>{name(r)}</td>
                  <td className="num">{r.stock}</td>
                  <td className="num muted">
                    {perDay(r.per_day_x100)}
                    {r.rate_days < data.window_days && (
                      <span className="muted"> · last {r.rate_days} days</span>
                    )}
                  </td>
                  <td>{daysWords(r.days_left)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pager paged={out} what="items" />
        </>
      )}
      <p className="chart-hint">
        An estimate based on the last {data.window_days} days of sales.
      </p>
    </section>
  );
}

// ---- Tiles ------------------------------------------------------------------

interface Change {
  pct: number;
  up: boolean;
  /** No previous figure to compare with, so a percentage would be meaningless. */
  fromNothing: boolean;
  same: boolean;
}

function change(now: number, before: number): Change {
  // Nothing before and something now has no percentage to give. A loss where
  // there was nothing is still a fall, not a rise, so it is not "from nothing".
  if (before === 0) {
    return { pct: 0, up: now > 0, fromNothing: now > 0, same: now === 0 };
  }
  const pct = Math.round(((now - before) / Math.abs(before)) * 100);
  return { pct: Math.abs(pct), up: now > before, fromNothing: false, same: pct === 0 };
}

function margin(f: PeriodFigures): string | undefined {
  if (f.sales_centavos <= 0) return undefined;
  return `${Math.round((f.profit_centavos / f.sales_centavos) * 100)}% margin`;
}

/**
 * One headline figure. The change is said in words as well as shown by an
 * arrow, so it never depends on telling two colours apart. Up is not always
 * good: more discounts or more voids is a warning, not a win.
 */
function Tile({
  label,
  value,
  delta,
  note,
  upIsBad,
  hero,
}: {
  label: string;
  value: string;
  delta: Change;
  note?: string;
  upIsBad?: boolean;
  /** The one figure to read first. */
  hero?: boolean;
}) {
  const good = delta.up !== !!upIsBad;
  const tone = delta.same || delta.fromNothing ? "flat" : good ? "good" : "bad";
  return (
    <div className={hero ? "stat tile tile-hero" : "stat tile"}>
      <span className="stat-label">{label}</span>
      <strong className="stat-value">{value}</strong>
      <span className={`tile-delta tile-${tone}`}>
        {delta.fromNothing
          ? "was none before"
          : delta.same
            ? "same as before"
            : `${delta.up ? "▲ up" : "▼ down"} ${delta.pct}% from before`}
      </span>
      {note && <span className="tile-note">{note}</span>}
    </div>
  );
}

// ---- Table views ------------------------------------------------------------

function TimeTable({ rows }: { rows: { key: string; label: string; sales_centavos: number; sales_count: number }[] }) {
  // The table view can stay open across a period change, and a 31-day table
  // becoming a 24-hour one would otherwise leave the reader on page 2 of a
  // list that no longer has one. The ends of the list say which list it is.
  const paged = usePaged(
    rows,
    PER_PAGE.rows,
    `${rows.length}|${rows[0]?.key}|${rows[rows.length - 1]?.key}`,
  );
  return (
    <>
    <table className="table">
      <thead>
        <tr><th>When</th><th>Sales</th><th>Number of sales</th></tr>
      </thead>
      <tbody>
        {paged.rows.map((r) => (
          <tr key={r.key}>
            <td>{r.label}</td>
            <td>{fmtMoney(r.sales_centavos)}</td>
            <td>{r.sales_count}</td>
          </tr>
        ))}
      </tbody>
    </table>
    <Pager paged={paged} what="rows" />
    </>
  );
}

const DAY_NAMES = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

function BusyTable({ heat }: { heat: number[][] }) {
  const totals = heat.map((row) => row.reduce((a, b) => a + b, 0));
  const busiest = heat.map((row) => {
    const best = row.indexOf(Math.max(...row));
    return row[best] > 0 ? best : null;
  });
  return (
    <table className="table">
      <thead>
        <tr><th>Day</th><th>Sales</th><th>Busiest hour</th></tr>
      </thead>
      <tbody>
        {DAY_NAMES.map((d, i) => (
          <tr key={d}>
            <td>{d}</td>
            <td>{fmtMoney(totals[i])}</td>
            <td>{busiest[i] === null ? "—" : hourWords(busiest[i] as number)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function hourWords(h: number): string {
  const name = h === 0 ? "12am" : h === 12 ? "12pm" : h < 12 ? `${h}am` : `${h - 12}pm`;
  const next = (h + 1) % 24;
  const nextName = next === 0 ? "12am" : next === 12 ? "12pm" : next < 12 ? `${next}am` : `${next - 12}pm`;
  return `${name} to ${nextName}`;
}
