// The activity log: who did what, on which PC, when.
//
// One merged timeline drawn from three places — the audit log (logins, staff
// changes, price changes), the sales themselves, and stock movements. They
// are merged for reading, not copied, so there is only ever one record of
// each event.

import { useCallback, useEffect, useState } from "react";
import { activityFeed, cashierReport, listStaff } from "../api";
import { useToast } from "../components/ui";
import { fmtMoney } from "../money";
import { ActivityRow, CashierReportRow, Session, StaffRow } from "../types";
import { PER_PAGE, Pager, usePaged } from "../components/Pager";
import { isTablet } from "../platform";

type Tab = "feed" | "report";

/** Today as YYYY-MM-DD on this PC's clock. */
function todayLocal(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export default function ActivityScreen({ session }: { session: Session }) {
  const [tab, setTab] = useState<Tab>("feed");
  const [staff, setStaff] = useState<StaffRow[]>([]);

  useEffect(() => {
    listStaff(session.user_id).then(setStaff).catch(() => setStaff([]));
  }, [session.user_id]);

  return (
    <div>
      <nav className="subtabs">
        <button className={tab === "feed" ? "tab active" : "tab"} onClick={() => setTab("feed")}>
          Activity log
        </button>
        <button className={tab === "report" ? "tab active" : "tab"} onClick={() => setTab("report")}>
          Per-cashier report
        </button>
      </nav>
      {tab === "feed" ? (
        <FeedTab session={session} staff={staff} />
      ) : (
        <ReportTab session={session} />
      )}
    </div>
  );
}

// How far back the feed reaches. The log keeps growing, so it is read in one
// capped chunk and paged from there; the note under the table says so rather
// than letting the oldest entry look like the beginning of time.
const FEED_LIMIT = 300;

function FeedTab({ session, staff }: { session: Session; staff: StaffRow[] }) {
  const toast = useToast();
  const [rows, setRows] = useState<ActivityRow[]>([]);
  const [personId, setPersonId] = useState("");

  const refresh = useCallback(() => {
    activityFeed(session.user_id, FEED_LIMIT, personId || null)
      .then(setRows)
      .catch((e) => toast(String(e), "error"));
  }, [session.user_id, personId, toast]);
  useEffect(refresh, [refresh]);
  const paged = usePaged(rows, PER_PAGE.activity, personId);

  return (
    <section className="panel">
      <div className="toolbar">
        <label className="check">
          Show
          <select value={personId} onChange={(e) => setPersonId(e.target.value)}>
            <option value="">everyone</option>
            {staff.map((s) => (
              <option key={s.id} value={s.id}>{s.display_name}</option>
            ))}
          </select>
        </label>
        <button className="btn" onClick={refresh}>Refresh</button>
      </div>

      <table className="table">
        <thead>
          <tr><th>When</th><th>Who</th><th>{isTablet() ? "Counter" : "PC"}</th><th>What happened</th></tr>
        </thead>
        <tbody>
          {paged.rows.map((r, i) => (
            <tr key={r.at_utc + i} className={isAlarming(r.action) ? "row-alarm" : ""}>
              <td className="nowrap">{r.at_local}</td>
              <td>{r.person}</td>
              <td>{r.device}</td>
              <td>{r.summary}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pager paged={paged} what="entries" />
      {rows.length === 0 && <p className="muted">Nothing recorded yet.</p>}
      {rows.length >= FEED_LIMIT && (
        <p className="muted">
          Showing the most recent {FEED_LIMIT} entries. Older ones are still kept — pick a person above
          to narrow it down.
        </p>
      )}
    </section>
  );
}

/** Actions worth catching the admin's eye when skimming. */
function isAlarming(action: string): boolean {
  return ["failed_login", "sale_voided", "void_sale", "user_deactivate", "price_change"].includes(
    action
  );
}

function ReportTab({ session }: { session: Session }) {
  const toast = useToast();
  const [date, setDate] = useState(todayLocal());
  const [rows, setRows] = useState<CashierReportRow[]>([]);

  const refresh = useCallback(() => {
    cashierReport(session.user_id, date)
      .then(setRows)
      .catch((e) => toast(String(e), "error"));
  }, [session.user_id, date, toast]);
  useEffect(refresh, [refresh]);

  const totals = rows.reduce(
    (acc, r) => ({
      sales: acc.sales + r.sales_count,
      money: acc.money + r.sales_centavos,
      voids: acc.voids + r.voided_count,
      discounts: acc.discounts + r.discount_centavos,
    }),
    { sales: 0, money: 0, voids: 0, discounts: 0 }
  );

  return (
    <section className="panel">
      <div className="toolbar">
        <label className="check">
          Day
          <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
        <button className="btn" onClick={() => setDate(todayLocal())}>Today</button>
      </div>

      <table className="table">
        <thead>
          <tr>
            <th>Cashier</th><th>Sales</th><th>Total</th><th>Discounts given</th>
            <th>Voids</th><th>Voided value</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.user_id}>
              <td>{r.display_name}</td>
              <td>{r.sales_count}</td>
              <td>{fmtMoney(r.sales_centavos)}</td>
              <td>{r.discount_centavos > 0 ? fmtMoney(r.discount_centavos) : "—"}</td>
              <td>{r.voided_count > 0 ? r.voided_count : "—"}</td>
              <td>{r.voided_centavos > 0 ? fmtMoney(r.voided_centavos) : "—"}</td>
            </tr>
          ))}
          {rows.length > 0 && (
            <tr className="total-row-table">
              <td><strong>All cashiers</strong></td>
              <td><strong>{totals.sales}</strong></td>
              <td><strong>{fmtMoney(totals.money)}</strong></td>
              <td><strong>{fmtMoney(totals.discounts)}</strong></td>
              <td><strong>{totals.voids}</strong></td>
              <td></td>
            </tr>
          )}
        </tbody>
      </table>
      {rows.length === 0 && <p className="muted">No sales recorded on {date}.</p>}
    </section>
  );
}
