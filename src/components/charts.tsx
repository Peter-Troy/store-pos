// The charts on the Analytics screen.
//
// Drawn by the app itself, with no outside chart library, so they stay small,
// work with no internet, and follow the light/dark theme like everything else.
//
// House rules, kept the same in every chart here:
//   * Colours come from the chart tokens in styles.css. Never a colour typed in.
//   * Amber and red mean "warning" everywhere else in the app, so they are never
//     used for a series.
//   * Text wears text colours, never the colour of the bar beside it.
//   * Every chart can be read as a table, so no figure is locked behind hovering.
//   * Hovering or tabbing to a bar gives its exact figure; the chart never relies
//     on the reader guessing from the axis.

import { Fragment, useEffect, useRef, useState } from "react";
import { fmtMoney, fmtMoneyShort } from "../money";
import type { TimePoint } from "../types";

/** Width of an element, kept up to date, so marks can be sized in real pixels
 *  instead of being stretched by the browser. */
function useWidth(ref: React.RefObject<HTMLElement>): number {
  const [width, setWidth] = useState(0);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => setWidth(entry.contentRect.width));
    ro.observe(el);
    setWidth(el.getBoundingClientRect().width);
    return () => ro.disconnect();
  }, [ref]);
  return width;
}

/**
 * Axis marks at round amounts — ₱500, ₱2.5k — never ₱625. A step is always
 * 1, 2, 2.5 or 5 times a power of ten, which is what people read quickly.
 * The last mark is the top of the chart.
 */
function niceTicks(max: number): number[] {
  if (max <= 0) return [0, 250_00, 500_00, 750_00, 1000_00];
  const rough = max / 4;
  const mag = Math.pow(10, Math.floor(Math.log10(rough)));
  const n = rough / mag;
  const step = (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10) * mag;
  const ticks: number[] = [];
  for (let v = 0; v < max + step; v += step) ticks.push(Math.round(v));
  return ticks;
}

// ---- The card every chart sits in ------------------------------------------

export function ChartCard({
  title,
  hint,
  table,
  children,
}: {
  title: string;
  hint?: string;
  /** The same figures as a table, for exact reading and for screen readers. */
  table: React.ReactNode;
  children: React.ReactNode;
}) {
  const [showTable, setShowTable] = useState(false);
  return (
    <section className="chart-card">
      <div className="chart-head">
        <div>
          <h3 className="chart-title">{title}</h3>
          {hint && <p className="chart-hint">{hint}</p>}
        </div>
        <button className="btn btn-small chart-toggle" onClick={() => setShowTable((v) => !v)}>
          {showTable ? "Show chart" : "Show as table"}
        </button>
      </div>
      {showTable ? <div className="chart-table-wrap">{table}</div> : children}
    </section>
  );
}

// ---- Sales over time --------------------------------------------------------

/**
 * One column per day (or per hour for a single day) while the reader is
 * comparing individual days, and a line once there are too many days for that
 * to be the point — then the direction matters more than any one column.
 */
export function SalesTrend({ points }: { points: TimePoint[] }) {
  const asLine = points.length > 31;
  return asLine ? <TrendLine points={points} /> : <TrendBars points={points} />;
}

function Tooltip({ at, children }: { at: { x: number; y: number }; children: React.ReactNode }) {
  return (
    <div className="chart-tip" style={{ left: at.x, top: at.y }} role="presentation">
      {children}
    </div>
  );
}

function TrendBars({ points }: { points: TimePoint[] }) {
  const wrap = useRef<HTMLDivElement>(null);
  const width = useWidth(wrap);
  const [hover, setHover] = useState<number | null>(null);

  const ticks = niceTicks(Math.max(...points.map((p) => p.sales_centavos), 0));
  const top = ticks[ticks.length - 1];
  // Bars are capped at 24px: the leftover in each slot is deliberate air.
  const slot = points.length > 0 ? width / points.length : 0;
  const barWidth = Math.max(3, Math.min(24, slot - 2));
  // Only the best day is labelled. A number on every column goes unread.
  const best = points.reduce((b, p, i) => (p.sales_centavos > points[b].sales_centavos ? i : b), 0);
  const anySales = points.some((p) => p.sales_centavos > 0);

  return (
    <div className="chart-body">
      <div className="chart-y">
        {[...ticks].reverse().map((t) => (
          <span key={t} className="chart-y-tick">{fmtMoneyShort(t)}</span>
        ))}
      </div>
      <div className="chart-plot" ref={wrap}>
        {ticks.map((t) => (
          <div key={t} className="chart-grid-line" style={{ bottom: `${(t / top) * 100}%` }} />
        ))}
        <div className="chart-bars">
          {points.map((p, i) => {
            const pct = top > 0 ? (p.sales_centavos / top) * 100 : 0;
            return (
              <button
                key={p.key}
                className="chart-bar-slot"
                style={{ width: slot || undefined }}
                onPointerEnter={() => setHover(i)}
                // A finger lifting is not "the pointer left": on touch the figure stays until another tap.
                onPointerLeave={(e) => { if (e.pointerType !== "touch") setHover((h) => (h === i ? null : h)); }}
                onFocus={() => setHover(i)}
                onBlur={() => setHover((h) => (h === i ? null : h))}
                aria-label={`${p.label}: ${fmtMoney(p.sales_centavos)} from ${p.sales_count} sales`}
              >
                {anySales && i === best && p.sales_centavos > 0 && (
                  <span className="chart-bar-value" style={{ bottom: `calc(${pct}% + 6px)` }}>
                    {fmtMoneyShort(p.sales_centavos)}
                  </span>
                )}
                <span
                  className={hover === i ? "chart-bar chart-bar-on" : "chart-bar"}
                  style={{ height: `${pct}%`, width: barWidth }}
                />
              </button>
            );
          })}
        </div>
        {hover !== null && (
          <Tooltip at={{ x: (hover + 0.5) * slot, y: 0 }}>
            <strong>{fmtMoney(points[hover].sales_centavos)}</strong>
            <span>{points[hover].label}</span>
            <span>{points[hover].sales_count} sales</span>
          </Tooltip>
        )}
      </div>
      <div className="chart-x" style={{ marginLeft: 0 }}>
        {points.map((p, i) => (
          <span
            key={p.key}
            className="chart-x-tick"
            style={{ width: slot || undefined }}
            // With many columns only every other label fits side by side.
            data-hide={points.length > 16 && i % 2 === 1 ? "1" : undefined}
          >
            {p.label}
          </span>
        ))}
      </div>
    </div>
  );
}

function TrendLine({ points }: { points: TimePoint[] }) {
  const wrap = useRef<HTMLDivElement>(null);
  const width = useWidth(wrap);
  const [hover, setHover] = useState<number | null>(null);
  const height = 200;

  const ticks = niceTicks(Math.max(...points.map((p) => p.sales_centavos), 0));
  const top = ticks[ticks.length - 1];
  const x = (i: number) => (points.length < 2 ? width / 2 : (i / (points.length - 1)) * width);
  const y = (v: number) => height - (top > 0 ? (v / top) * height : 0);

  const line = points.map((p, i) => `${i === 0 ? "M" : "L"}${x(i)},${y(p.sales_centavos)}`).join(" ");
  const area = `${line} L${x(points.length - 1)},${height} L${x(0)},${height} Z`;
  const best = points.reduce((b, p, i) => (p.sales_centavos > points[b].sales_centavos ? i : b), 0);

  return (
    <div className="chart-body">
      <div className="chart-y">
        {[...ticks].reverse().map((t) => (
          <span key={t} className="chart-y-tick">{fmtMoneyShort(t)}</span>
        ))}
      </div>
      <div className="chart-plot chart-plot-line" ref={wrap}>
        {ticks.map((t) => (
          <div key={t} className="chart-grid-line" style={{ bottom: `${(t / top) * 100}%` }} />
        ))}
        {width > 0 && (
          <svg
            className="chart-svg"
            width={width}
            height={height}
            // The pointer only has to be closest to a day, not on the 2px line.
            onPointerMove={(e) => {
              const box = e.currentTarget.getBoundingClientRect();
              const rel = e.clientX - box.left;
              const step = points.length < 2 ? 1 : width / (points.length - 1);
              setHover(Math.max(0, Math.min(points.length - 1, Math.round(rel / step))));
            }}
            // A tap on a touch screen never "moves", so it needs its own start.
            onPointerDown={(e) => {
              if (e.pointerType !== "touch") return;
              const box = e.currentTarget.getBoundingClientRect();
              const step = points.length < 2 ? 1 : width / (points.length - 1);
              setHover(Math.max(0, Math.min(points.length - 1, Math.round((e.clientX - box.left) / step))));
            }}
            onPointerLeave={(e) => { if (e.pointerType !== "touch") setHover(null); }}
          >
            <path className="chart-area" d={area} />
            <path className="chart-line" d={line} />
            {hover !== null && (
              <>
                <line className="chart-crosshair" x1={x(hover)} y1={0} x2={x(hover)} y2={height} />
                <circle className="chart-dot" cx={x(hover)} cy={y(points[hover].sales_centavos)} r={5} />
              </>
            )}
            <circle className="chart-dot" cx={x(best)} cy={y(points[best].sales_centavos)} r={5} />
          </svg>
        )}
        {hover !== null && (
          <Tooltip at={{ x: x(hover), y: 0 }}>
            <strong>{fmtMoney(points[hover].sales_centavos)}</strong>
            <span>{points[hover].label}</span>
            <span>{points[hover].sales_count} sales</span>
          </Tooltip>
        )}
      </div>
      <div className="chart-x chart-x-ends">
        <span className="chart-x-tick">{points[0]?.label}</span>
        <span className="chart-x-tick">{points[points.length - 1]?.label}</span>
      </div>
    </div>
  );
}

// ---- Busiest times ----------------------------------------------------------

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/**
 * Weekday down the side, hour across the top, deeper green meaning busier.
 * Shows combinations such as "Saturday, 5 to 7pm" that two separate bar charts
 * cannot. Quiet hours (nothing ever sold) are dropped so the grid is not mostly
 * empty at a shop that opens at 8am.
 */
export function BusyGrid({ heat }: { heat: number[][] }) {
  const [hover, setHover] = useState<{ d: number; h: number } | null>(null);
  const cell = (d: number, h: number) => heat[d]?.[h] ?? 0;
  const max = Math.max(...heat.flat(), 0);

  const active = Array.from({ length: 24 }, (_, h) => h).filter((h) =>
    heat.some((row) => (row[h] ?? 0) > 0)
  );
  // Always show a sensible window even before there are any sales.
  const hours = active.length > 0 ? range(Math.min(...active), Math.max(...active)) : range(8, 20);

  const step = (v: number) => {
    if (v <= 0) return 0;
    if (max <= 0) return 0;
    return Math.min(5, Math.max(1, Math.ceil((v / max) * 5)));
  };

  return (
    <div className="heat-wrap">
      <div className="heat" style={{ gridTemplateColumns: `auto repeat(${hours.length}, 1fr)` }}>
        <span />
        {hours.map((h) => (
          <span key={h} className="heat-col-label">
            {h % 3 === 0 ? shortHour(h) : ""}
          </span>
        ))}
        {DAYS.map((day, d) => (
          <Fragment key={day}>
            <span className="heat-row-label">{day}</span>
            {hours.map((h) => (
              <button
                key={`${day}-${h}`}
                className="heat-cell"
                data-step={step(cell(d, h))}
                onPointerEnter={() => setHover({ d, h })}
                onPointerLeave={(e) => { if (e.pointerType !== "touch") setHover(null); }}
                onFocus={() => setHover({ d, h })}
                onBlur={() => setHover(null)}
                aria-label={`${day} ${shortHour(h)}: ${fmtMoney(cell(d, h))}`}
                /* 168 cells would be 168 stops for someone tabbing through;
                   "Show as table" is the keyboard route to these figures. */
                tabIndex={-1}
              />
            ))}
          </Fragment>
        ))}
      </div>
      <p className="heat-legend">
        <span className="heat-key" data-step={1} /> fewer sales
        <span className="heat-key" data-step={3} />
        <span className="heat-key" data-step={5} /> more sales
        {hover && (
          <span className="heat-readout">
            <strong>{fmtMoney(cell(hover.d, hover.h))}</strong> · {DAYS[hover.d]} {shortHour(hover.h)}
          </span>
        )}
      </p>
    </div>
  );
}

function range(from: number, to: number): number[] {
  return Array.from({ length: to - from + 1 }, (_, i) => from + i);
}

function shortHour(h: number): string {
  if (h === 0) return "12a";
  if (h === 12) return "12p";
  return h < 12 ? `${h}a` : `${h - 12}p`;
}

// ---- Ranked bars (categories) -----------------------------------------------

/** How many bars are worth drawing before the chart stops being readable. */
const MAX_BARS = 8;

/**
 * Horizontal bars, biggest at the top.
 *
 * Sideways because these are ranked names, not a sequence: a long category name
 * fits on the line beside its bar, where under a vertical bar it would have to
 * be turned on its side to fit. Only the top few are drawn — past that the
 * bars are too short to compare — and "Show as table" has every row.
 */
export function RankedBars({
  rows,
  what,
}: {
  rows: { key: string; label: string; value: number }[];
  /** Plural noun for the "and N more" line, e.g. "categories". */
  what: string;
}) {
  const shown = rows.slice(0, MAX_BARS);
  const hidden = rows.length - shown.length;
  const top = Math.max(...shown.map((r) => r.value), 0);
  if (shown.length === 0 || top <= 0) return <p className="muted">Nothing sold in this period.</p>;

  return (
    <div className="ranked">
      {shown.map((r) => (
        <div key={r.key} className="ranked-row">
          <span className="ranked-label" title={r.label}>{r.label}</span>
          <span className="ranked-track">
            <span className="ranked-fill" style={{ width: `${(r.value / top) * 100}%` }} />
          </span>
          <span className="ranked-value">{fmtMoney(r.value)}</span>
        </div>
      ))}
      {hidden > 0 && (
        <p className="muted ranked-more">
          and {hidden} more {what} — use “Show as table” to see them all.
        </p>
      )}
    </div>
  );
}

// ---- Cash and GCash ---------------------------------------------------------

/**
 * One whole — the period's takings — split in two. A single bar, not a pie:
 * two blocks on one line are read exactly, a pie is guessed at.
 */
export function PaymentSplit({ cash, gcash }: { cash: number; gcash: number }) {
  const total = cash + gcash;
  if (total <= 0) return <p className="muted">No sales in this period.</p>;
  const parts = [
    { name: "Cash", value: cash, cls: "seg-cash" },
    { name: "GCash", value: gcash, cls: "seg-gcash" },
  ].filter((p) => p.value > 0);

  return (
    <div>
      <div className="split-bar" role="img"
        aria-label={`Cash ${fmtMoney(cash)}, GCash ${fmtMoney(gcash)}`}>
        {parts.map((p) => {
          const share = (p.value / total) * 100;
          return (
            <div key={p.name} className={`split-seg ${p.cls}`} style={{ width: `${share}%` }}>
              {/* A block too narrow for its figure prints none; the legend and
                  the table below still carry it. */}
              {share >= 18 && <span className="split-seg-text">{fmtMoney(p.value)}</span>}
            </div>
          );
        })}
      </div>
      <ul className="split-legend">
        <li><span className="swatch seg-cash" /> Cash <strong>{fmtMoney(cash)}</strong>
          <span className="muted"> · {pct(cash, total)}</span></li>
        <li><span className="swatch seg-gcash" /> GCash <strong>{fmtMoney(gcash)}</strong>
          <span className="muted"> · {pct(gcash, total)}</span></li>
      </ul>
    </div>
  );
}

function pct(part: number, whole: number): string {
  if (whole <= 0) return "0%";
  return `${Math.round((part / whole) * 100)}%`;
}
