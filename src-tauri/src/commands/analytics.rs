// Analytics: the figures behind the Analytics screen.
//
// One module works out every figure, so "what counts as a sale" is decided in
// exactly one place and no two parts of the screen can disagree.
//
// The rules, which hold everywhere in this file:
//   * Only `status = 'completed'` sales are sales. Voids are reported apart.
//   * Days are the store's days: the `local_date` stamped on each sale from the
//     selling PC's own clock. Never UTC, or a sale at 11:50 pm lands on the
//     wrong day.
//   * Figures cover the whole shop — every PC whose sales have reached this
//     one. Nothing here filters by device.
//   * Money stays in whole centavos. Percentages are worked out at the very end,
//     in the screen, and never stored.
//   * Profit uses the cost snapshot saved on each sale line, so changing an
//     item's cost today does not rewrite what last month earned.
//   * Read-only. Nothing here writes, enqueues or syncs. The figures are read
//     through a SEPARATE read-only connection (`ReportDb`, see `read_with`),
//     so a long report never makes a checkout on this PC wait. The one write,
//     the export's activity-log line, goes through the till's `Db` as usual.

use chrono::{Datelike, Duration, NaiveDate};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{log_action, require_admin};
use crate::util::today_local;
use crate::{Db, ReportDb};

/// Run `f` on the Analytics screen's own read-only connection, opening it on
/// first use (`open` is `db::open_reader` in the app, a temp file in tests).
///
/// Everything `f` reads is one frozen moment: it runs inside a read
/// transaction, so a sale that lands halfway through cannot appear in one
/// figure and be missing from the next. That matters most for the spreadsheet,
/// whose blocks must add up to each other. The transaction is only ever rolled
/// back — there is nothing to commit on a read-only connection.
///
/// If a read fails, the connection is dropped and the next call opens a fresh
/// one, so one bad moment cannot leave the screen broken until a restart.
fn read_with<T>(
    slot: &Mutex<Option<Connection>>,
    open: impl FnOnce() -> rusqlite::Result<Connection>,
    f: impl FnOnce(&Connection) -> CmdResult<T>,
) -> CmdResult<T> {
    let mut guard = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.is_none() {
        *guard =
            Some(open().map_err(|e| format!("Could not open the figures for reading. ({e})"))?);
    }
    let conn = guard.as_ref().expect("opened just above");
    let result = (|| {
        let tx = conn
            .unchecked_transaction()
            .map_err(friendly("Could not start reading the figures"))?;
        let out = f(&tx)?;
        drop(tx); // rollback: nothing was written, nothing to keep
        Ok(out)
    })();
    if result.is_err() {
        *guard = None;
    }
    result
}

/// Every headline figure for one span of days.
#[derive(Serialize, Default, Clone)]
pub struct PeriodFigures {
    pub sales_centavos: i64,
    pub sales_count: i64,
    /// Sales divided by the number of sales, 0 when there were none.
    pub average_sale_centavos: i64,
    pub items_sold: i64,
    pub cost_centavos: i64,
    /// What was taken, minus what those goods cost. Discounts are already out,
    /// because `total_centavos` is after the discount.
    pub profit_centavos: i64,
    pub discount_centavos: i64,
    pub cash_centavos: i64,
    pub gcash_centavos: i64,
    pub voided_count: i64,
    pub voided_centavos: i64,
}

/// An item that was sold with no cost recorded, which flatters profit.
#[derive(Serialize)]
pub struct NoCostItem {
    pub item_id: String,
    pub name: String,
    pub quantity: i64,
}

#[derive(Serialize)]
pub struct AnalyticsSummary {
    pub start_date: String,
    pub end_date: String,
    pub previous_start_date: String,
    pub previous_end_date: String,
    pub current: PeriodFigures,
    pub previous: PeriodFigures,
    /// Sold items with a zero cost snapshot. Profit is too high by their value,
    /// so the screen must say so rather than quietly overstate the figure.
    pub no_cost_items: Vec<NoCostItem>,
}

/// One column of the sales-over-time chart.
#[derive(Serialize)]
pub struct TimePoint {
    /// "2026-11-15" for a day, "14" for an hour of a single day.
    pub key: String,
    /// What the axis shows: "15 Nov", or "2pm".
    pub label: String,
    pub sales_centavos: i64,
    pub sales_count: i64,
}

#[derive(Serialize)]
pub struct AnalyticsTime {
    /// "day" or "hour". One day of figures is shown by the hour.
    pub granularity: String,
    /// Every slot in the period, including the empty ones, so a quiet day shows
    /// as a gap instead of silently closing up.
    pub points: Vec<TimePoint>,
    /// Sales per weekday (0 = Monday) by hour (0–23), for the busy-times grid.
    pub heat: Vec<Vec<i64>>,
    /// Row and column totals of the grid, so the screen never re-adds them.
    pub by_weekday: Vec<i64>,
    pub by_hour: Vec<i64>,
}

// ---- Dates ------------------------------------------------------------------

fn parse_date(text: &str, what: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .map_err(|_| format!("{what} is not a date I understand (expected 2026-11-15)."))
}

/// About three years. Long enough for any question an owner asks, short enough
/// that no single screen can tie up the database the till is selling through.
const MAX_DAYS: i64 = 1100;

/// A period the screen asked for, and the matching span just before it.
struct Period {
    from: NaiveDate,
    to: NaiveDate,
    previous_from: NaiveDate,
    previous_to: NaiveDate,
}

/// Work out the two spans from what the screen sent.
///
/// Every step is checked rather than assumed. chrono panics when a date runs
/// off the end of the calendar, and this runs on the same thread that sells:
/// a panic here while the database lock was held would leave the lock poisoned
/// and the till unable to ring up anything until the app was restarted. So the
/// dates are settled before the database is ever touched, and nothing here is
/// allowed to panic on a silly input.
///
/// The previous period is the same number of days ending the day before the
/// start, so "last 7 days" is always compared with the 7 days before that.
fn period_and_previous(start: &str, end: &str) -> Result<Period, String> {
    let mut from = parse_date(start, "The start date")?;
    let mut to = parse_date(end, "The end date")?;
    if from > to {
        std::mem::swap(&mut from, &mut to);
    }

    let days = (to - from).num_days() + 1;
    if days > MAX_DAYS {
        return Err(format!(
            "That is {days} days. Please choose a period of {MAX_DAYS} days or less."
        ));
    }

    let previous_to = from
        .checked_sub_signed(Duration::days(1))
        .ok_or("That start date is too far back to compare with anything earlier.")?;
    let previous_from = previous_to
        .checked_sub_signed(Duration::days(days - 1))
        .ok_or("That period is too far back to compare with the one before it.")?;

    Ok(Period {
        from,
        to,
        previous_from,
        previous_to,
    })
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// "2pm", "12am" — how a shopkeeper says an hour, not "14:00".
fn hour_label(h: u32) -> String {
    match h {
        0 => "12am".to_string(),
        1..=11 => format!("{h}am"),
        12 => "12pm".to_string(),
        _ => format!("{}pm", h - 12),
    }
}

// ---- The figures ------------------------------------------------------------

/// Headline figures for one span of days. Shared by the period and its
/// comparison, so both are worked out by identical code.
fn figures_for(conn: &Connection, from: &str, to: &str) -> CmdResult<PeriodFigures> {
    let (sales, count, discount, cash, gcash): (i64, i64, i64, i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(total_centavos), 0),
                    COUNT(*),
                    COALESCE(SUM(discount_centavos), 0),
                    COALESCE(SUM(CASE WHEN payment_method = 'cash' THEN total_centavos END), 0),
                    COALESCE(SUM(CASE WHEN payment_method = 'gcash' THEN total_centavos END), 0)
             FROM sales
             WHERE status = 'completed' AND local_date BETWEEN ?1 AND ?2",
            params![from, to],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(friendly("Could not work out the sales figures"))?;

    // Quantity and cost live on the lines, not the sale.
    let (items_sold, cost): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(l.quantity), 0),
                    COALESCE(SUM(l.quantity * l.cost_centavos), 0)
             FROM sale_lines l JOIN sales s ON s.id = l.sale_id
             WHERE s.status = 'completed' AND s.local_date BETWEEN ?1 AND ?2",
            params![from, to],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(friendly("Could not work out the cost of what was sold"))?;

    let (voided_count, voided): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_centavos), 0)
             FROM sales
             WHERE status = 'voided' AND local_date BETWEEN ?1 AND ?2",
            params![from, to],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(friendly("Could not work out the voided sales"))?;

    Ok(PeriodFigures {
        sales_centavos: sales,
        sales_count: count,
        average_sale_centavos: if count > 0 { sales / count } else { 0 },
        items_sold,
        cost_centavos: cost,
        profit_centavos: sales.saturating_sub(cost),
        discount_centavos: discount,
        cash_centavos: cash,
        gcash_centavos: gcash,
        voided_count,
        voided_centavos: voided,
    })
}

/// Sold items whose cost snapshot was zero: they make profit look better than
/// it was, and the fix is to enter a cost in Inventory.
fn items_without_cost(conn: &Connection, from: &str, to: &str) -> CmdResult<Vec<NoCostItem>> {
    let mut stmt = conn
        .prepare(
            // Grouped by item, and named by what the item is called NOW: the
            // owner has to go and find it in Inventory, so an old snapshot
            // name would send them looking for something that is not there.
            "SELECT l.item_id, COALESCE(i.name, l.item_name), SUM(l.quantity)
             FROM sale_lines l
             JOIN sales s ON s.id = l.sale_id
             LEFT JOIN items i ON i.id = l.item_id
             WHERE s.status = 'completed'
               AND s.local_date BETWEEN ?1 AND ?2
               AND l.cost_centavos = 0
             GROUP BY l.item_id
             ORDER BY SUM(l.quantity) DESC",
        )
        .map_err(friendly("Could not check which items have no cost"))?;
    let rows = stmt
        .query_map(params![from, to], |r| {
            Ok(NoCostItem {
                item_id: r.get(0)?,
                name: r.get(1)?,
                quantity: r.get(2)?,
            })
        })
        .map_err(friendly("Could not check which items have no cost"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not check which items have no cost"))?;
    Ok(rows)
}

/// The summary, and the same figures for the period before it. Admin only.
#[tauri::command]
pub async fn analytics_summary(
    reports: State<'_, ReportDb>,
    actor_id: String,
    start_date: String,
    end_date: String,
) -> CmdResult<AnalyticsSummary> {
    // Dates first, lock second. See `period_and_previous`.
    let period = period_and_previous(&start_date, &end_date)?;
    read_with(&reports.0, crate::db::open_reader, |conn| {
        // This line must stay above the helper call: the helpers read money and
        // costs and do no checking of their own. Nothing below may move above it.
        require_admin(conn, &actor_id)?;
        summary_with(conn, &period)
    })
}

fn summary_with(conn: &Connection, p: &Period) -> CmdResult<AnalyticsSummary> {
    let (f, t) = (ymd(p.from), ymd(p.to));
    let (pf, pt) = (ymd(p.previous_from), ymd(p.previous_to));

    Ok(AnalyticsSummary {
        current: figures_for(conn, &f, &t)?,
        previous: figures_for(conn, &pf, &pt)?,
        no_cost_items: items_without_cost(conn, &f, &t)?,
        start_date: f,
        end_date: t,
        previous_start_date: pf,
        previous_end_date: pt,
    })
}

#[cfg(test)]
fn analytics_summary_for(
    conn: &Connection,
    start_date: &str,
    end_date: &str,
) -> CmdResult<AnalyticsSummary> {
    summary_with(conn, &period_and_previous(start_date, end_date)?)
}

/// Sales over time, plus the busy-times grid. Admin only.
#[tauri::command]
pub async fn analytics_time(
    reports: State<'_, ReportDb>,
    actor_id: String,
    start_date: String,
    end_date: String,
) -> CmdResult<AnalyticsTime> {
    // Dates first, lock second. See `period_and_previous`.
    let period = period_and_previous(&start_date, &end_date)?;
    read_with(&reports.0, crate::db::open_reader, |conn| {
        // This line must stay above the helper call: the helpers read money and
        // costs and do no checking of their own. Nothing below may move above it.
        require_admin(conn, &actor_id)?;
        time_with(conn, &period)
    })
}

fn time_with(conn: &Connection, p: &Period) -> CmdResult<AnalyticsTime> {
    let (f, t) = (ymd(p.from), ymd(p.to));
    let single_day = p.from == p.to;

    // One day is shown hour by hour; anything longer, day by day.
    let points = if single_day {
        hourly_points(conn, &f)?
    } else {
        daily_points(conn, p.from, p.to)?
    };

    let (heat, by_weekday, by_hour) = busy_grid(conn, &f, &t)?;
    Ok(AnalyticsTime {
        granularity: if single_day {
            "hour".into()
        } else {
            "day".into()
        },
        points,
        heat,
        by_weekday,
        by_hour,
    })
}

#[cfg(test)]
fn analytics_time_for(
    conn: &Connection,
    start_date: &str,
    end_date: &str,
) -> CmdResult<AnalyticsTime> {
    time_with(conn, &period_and_previous(start_date, end_date)?)
}

/// One point per day, empty days included as zero so gaps are visible.
fn daily_points(conn: &Connection, from: NaiveDate, to: NaiveDate) -> CmdResult<Vec<TimePoint>> {
    let mut stmt = conn
        .prepare(
            "SELECT local_date, COALESCE(SUM(total_centavos), 0), COUNT(*)
             FROM sales
             WHERE status = 'completed' AND local_date BETWEEN ?1 AND ?2
             GROUP BY local_date",
        )
        .map_err(friendly("Could not work out sales per day"))?;
    // Looked up by day rather than scanned for each day: a long period would
    // otherwise re-walk the whole list once per day.
    let mut found: HashMap<String, (i64, i64)> = HashMap::new();
    let rows = stmt
        .query_map(params![ymd(from), ymd(to)], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(friendly("Could not work out sales per day"))?;
    for row in rows {
        let (d, s, c) = row.map_err(friendly("Could not work out sales per day"))?;
        found.insert(d, (s, c));
    }

    let mut points = Vec::new();
    let mut day = from;
    while day <= to {
        let key = ymd(day);
        let hit = found.get(&key);
        points.push(TimePoint {
            label: day.format("%-d %b").to_string(),
            sales_centavos: hit.map_or(0, |(s, _)| *s),
            sales_count: hit.map_or(0, |(_, c)| *c),
            key,
        });
        // Checked, so the last day of the calendar ends the loop instead of
        // panicking. `period_and_previous` already caps how long a period is.
        match day.checked_add_signed(Duration::days(1)) {
            Some(next) => day = next,
            None => break,
        }
    }
    Ok(points)
}

/// One point per hour of a single day, all 24 present.
fn hourly_points(conn: &Connection, date: &str) -> CmdResult<Vec<TimePoint>> {
    let mut stmt = conn
        .prepare(
            "SELECT CAST(substr(created_at_local, 12, 2) AS INTEGER),
                    COALESCE(SUM(total_centavos), 0), COUNT(*)
             FROM sales
             WHERE status = 'completed' AND local_date = ?1
             GROUP BY 1",
        )
        .map_err(friendly("Could not work out sales per hour"))?;
    let found = stmt
        .query_map(params![date], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(friendly("Could not work out sales per hour"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not work out sales per hour"))?;

    Ok((0..24)
        .map(|h| {
            let hit = found.iter().find(|(x, _, _)| *x == h as i64);
            TimePoint {
                key: h.to_string(),
                label: hour_label(h),
                sales_centavos: hit.map_or(0, |(_, s, _)| *s),
                sales_count: hit.map_or(0, |(_, _, c)| *c),
            }
        })
        .collect())
}

/// Sales by weekday and hour across the period, for the busy-times grid.
///
/// The weekday is worked out in Rust from `local_date` rather than in SQLite,
/// so there is one definition of "Monday" (index 0) and no dependence on
/// SQLite's week starting on Sunday.
fn busy_grid(
    conn: &Connection,
    from: &str,
    to: &str,
) -> CmdResult<(Vec<Vec<i64>>, Vec<i64>, Vec<i64>)> {
    let mut heat = vec![vec![0i64; 24]; 7];
    // Added up by the database first, so at most one row per day and hour
    // comes back instead of every sale in the period. Reports have their own
    // connection now, but a shorter read still means fresher figures sooner.
    let mut stmt = conn
        .prepare(
            "SELECT local_date,
                    CAST(substr(created_at_local, 12, 2) AS INTEGER),
                    SUM(total_centavos)
             FROM sales
             WHERE status = 'completed' AND local_date BETWEEN ?1 AND ?2
             GROUP BY 1, 2",
        )
        .map_err(friendly("Could not work out the busiest times"))?;
    let rows = stmt
        .query_map(params![from, to], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(friendly("Could not work out the busiest times"))?;

    for row in rows {
        let (date, hour, amount) = row.map_err(friendly("Could not work out the busiest times"))?;
        let Ok(day) = NaiveDate::parse_from_str(&date, "%Y-%m-%d") else {
            continue; // a malformed date is skipped rather than failing the screen
        };
        let weekday = day.weekday().num_days_from_monday() as usize;
        if (0..24).contains(&hour) {
            heat[weekday][hour as usize] = heat[weekday][hour as usize].saturating_add(amount);
        }
    }

    // Saturating, like every other sum here: these run with the database lock
    // held, and a panic there would stop the till selling until a restart.
    let by_weekday: Vec<i64> = heat
        .iter()
        .map(|row| row.iter().copied().fold(0i64, i64::saturating_add))
        .collect();
    let by_hour: Vec<i64> = (0..24)
        .map(|h| {
            heat.iter()
                .map(|row| row[h])
                .fold(0i64, i64::saturating_add)
        })
        .collect();
    Ok((heat, by_weekday, by_hour))
}

// ---- Items, categories and what is not moving -------------------------------

/// One item's showing over the period.
///
/// `sales_centavos` is the sum of the line totals, which is **before** any
/// whole-sale discount. A discount is given on a basket, not on a line, so
/// there is no honest way to split it across items. The screen says so, and the
/// headline tiles stay after discounts.
#[derive(Serialize)]
pub struct ItemFigures {
    pub item_id: String,
    /// What the item is called NOW, not what the receipt said. The owner reads
    /// this to go and find it in Inventory.
    pub name: String,
    pub category: String,
    pub quantity: i64,
    pub sales_centavos: i64,
    pub cost_centavos: i64,
    pub profit_centavos: i64,
    /// Archived items still show for periods when they sold, marked as gone.
    pub archived: bool,
}

/// The same totals, added up by the item's category as it stands today.
#[derive(Serialize)]
pub struct CategoryFigures {
    pub category: String,
    pub quantity: i64,
    pub sales_centavos: i64,
    pub cost_centavos: i64,
    pub profit_centavos: i64,
}

/// An item sitting on the shelf that sold nothing in the period.
#[derive(Serialize)]
pub struct SlowMover {
    pub item_id: String,
    pub name: String,
    pub category: String,
    pub stock: i64,
    /// Today's cost, which is the only cost a thing still on the shelf has.
    pub cost_centavos: i64,
    /// Stock times cost: the money tied up in it.
    pub value_centavos: i64,
    /// The last day it sold anything, within the year ending on the last day of
    /// the period being looked at. None when it sold nothing in that year.
    ///
    /// Bounded at both ends on purpose: the far end so one quiet item cannot
    /// make the screen read the whole sales history, and the near end so
    /// looking back at last October never reports a sale from this week.
    pub last_sold_date: Option<String>,
}

#[derive(Serialize)]
pub struct AnalyticsItems {
    pub start_date: String,
    pub end_date: String,
    /// Every line total added up. Used for each item's share, and the figure
    /// the per-item table must agree with.
    pub items_sales_centavos: i64,
    pub items: Vec<ItemFigures>,
    pub categories: Vec<CategoryFigures>,
    pub slow_movers: Vec<SlowMover>,
    /// The money tied up in everything on the slow list.
    pub slow_mover_value_centavos: i64,
    /// How far back the "last sold" search went.
    pub last_sold_since: String,
}

/// A blank category is still a group; name it so the table and the chart agree.
fn category_label(raw: &str) -> String {
    if raw.trim().is_empty() {
        "No category".to_string()
    } else {
        raw.to_string()
    }
}

/// What sold, by item and by category, plus what did not sell at all. Admin only.
#[tauri::command]
pub async fn analytics_items(
    reports: State<'_, ReportDb>,
    actor_id: String,
    start_date: String,
    end_date: String,
) -> CmdResult<AnalyticsItems> {
    // Dates first, lock second. See `period_and_previous`.
    let period = period_and_previous(&start_date, &end_date)?;
    read_with(&reports.0, crate::db::open_reader, |conn| {
        // This line must stay above the helper call: the helpers read money and
        // costs and do no checking of their own. Nothing below may move above it.
        require_admin(conn, &actor_id)?;
        items_with(conn, &period)
    })
}

fn items_with(conn: &Connection, p: &Period) -> CmdResult<AnalyticsItems> {
    let (f, t) = (ymd(p.from), ymd(p.to));
    let items = item_figures(conn, &f, &t)?;
    let categories = category_figures(&items);

    // A year is as far back as "when did this last sell?" is worth asking.
    let since =
        p.to.checked_sub_signed(Duration::days(365))
            .unwrap_or(p.from);
    let (movers, value) = slow_movers(conn, &items, &ymd(since), &t)?;

    Ok(AnalyticsItems {
        items_sales_centavos: items
            .iter()
            .map(|i| i.sales_centavos)
            .fold(0i64, i64::saturating_add),
        start_date: f,
        end_date: t,
        items,
        categories,
        slow_movers: movers,
        slow_mover_value_centavos: value,
        last_sold_since: ymd(since),
    })
}

/// Per item, added up by the database in one pass.
fn item_figures(conn: &Connection, from: &str, to: &str) -> CmdResult<Vec<ItemFigures>> {
    let oops = "Could not work out which items sold";
    let mut stmt = conn
        .prepare(
            // Grouped by item_id, not by the snapshot name: renaming an item
            // must not split its history into two rows.
            "SELECT l.item_id,
                    COALESCE(i.name, l.item_name),
                    COALESCE(i.category, ''),
                    COALESCE(i.archived, 0),
                    SUM(l.quantity),
                    SUM(l.line_total_centavos),
                    SUM(l.quantity * l.cost_centavos)
             FROM sale_lines l
             JOIN sales s ON s.id = l.sale_id
             LEFT JOIN items i ON i.id = l.item_id
             WHERE s.status = 'completed' AND s.local_date BETWEEN ?1 AND ?2
             GROUP BY l.item_id
             ORDER BY SUM(l.line_total_centavos) DESC",
        )
        .map_err(friendly(oops))?;
    let rows = stmt
        .query_map(params![from, to], |r| {
            let sales: i64 = r.get(5)?;
            let cost: i64 = r.get(6)?;
            Ok(ItemFigures {
                item_id: r.get(0)?,
                name: r.get(1)?,
                category: category_label(&r.get::<_, String>(2)?),
                archived: r.get::<_, i64>(3)? != 0,
                quantity: r.get(4)?,
                sales_centavos: sales,
                cost_centavos: cost,
                profit_centavos: sales.saturating_sub(cost),
            })
        })
        .map_err(friendly(oops))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly(oops))?;
    Ok(rows)
}

/// Categories are the item figures added up again, in memory. Asking the
/// database a second time would mean two ways of counting the same money.
fn category_figures(items: &[ItemFigures]) -> Vec<CategoryFigures> {
    let mut by_name: HashMap<&str, CategoryFigures> = HashMap::new();
    for item in items {
        let row = by_name
            .entry(&item.category)
            .or_insert_with(|| CategoryFigures {
                category: item.category.clone(),
                quantity: 0,
                sales_centavos: 0,
                cost_centavos: 0,
                profit_centavos: 0,
            });
        row.quantity = row.quantity.saturating_add(item.quantity);
        row.sales_centavos = row.sales_centavos.saturating_add(item.sales_centavos);
        row.cost_centavos = row.cost_centavos.saturating_add(item.cost_centavos);
        row.profit_centavos = row.profit_centavos.saturating_add(item.profit_centavos);
    }
    let mut out: Vec<CategoryFigures> = by_name.into_values().collect();
    // Biggest first, and by name when two are level, so the order never jitters.
    out.sort_by(|a, b| {
        b.sales_centavos
            .cmp(&a.sales_centavos)
            .then_with(|| a.category.cmp(&b.category))
    });
    out
}

/// Items with stock on the shelf that sold nothing in the period.
///
/// Archived items are left out: they are not for sale, so they are not slow.
/// Negative stock is left out too; that is a counting problem, shown on the
/// Inventory screen, not a product that is failing to sell.
fn slow_movers(
    conn: &Connection,
    sold: &[ItemFigures],
    since: &str,
    until: &str,
) -> CmdResult<(Vec<SlowMover>, i64)> {
    let sold_ids: HashSet<&str> = sold.iter().map(|i| i.item_id.as_str()).collect();

    // When each item last sold, looked up once for everything rather than once
    // per item, and only back as far as `since`.
    let oops = "Could not work out when items last sold";
    let mut stmt = conn
        .prepare(
            "SELECT l.item_id, MAX(s.local_date)
             FROM sale_lines l JOIN sales s ON s.id = l.sale_id
             WHERE s.status = 'completed' AND s.local_date BETWEEN ?1 AND ?2
             GROUP BY l.item_id",
        )
        .map_err(friendly(oops))?;
    let last_sold: HashMap<String, String> = stmt
        .query_map(params![since, until], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(friendly(oops))?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(friendly(oops))?;

    let oops = "Could not work out which items are not moving";
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.name, i.category, st.stock, i.cost_centavos
             FROM items i JOIN item_stock st ON st.item_id = i.id
             WHERE i.archived = 0 AND st.stock > 0",
        )
        .map_err(friendly(oops))?;
    let shelf = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(friendly(oops))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly(oops))?;

    let mut out: Vec<SlowMover> = shelf
        .into_iter()
        .filter(|(id, ..)| !sold_ids.contains(id.as_str()))
        .map(|(id, name, category, stock, cost)| SlowMover {
            value_centavos: stock.saturating_mul(cost),
            last_sold_date: last_sold.get(&id).cloned(),
            item_id: id,
            name,
            category: category_label(&category),
            stock,
            cost_centavos: cost,
        })
        .collect();
    // The most money tied up first: that is the one worth doing something about.
    out.sort_by(|a, b| {
        b.value_centavos
            .cmp(&a.value_centavos)
            .then_with(|| a.name.cmp(&b.name))
    });
    let total = out
        .iter()
        .map(|m| m.value_centavos)
        .fold(0i64, i64::saturating_add);
    Ok((out, total))
}

#[cfg(test)]
fn analytics_items_for(
    conn: &Connection,
    start_date: &str,
    end_date: &str,
) -> CmdResult<AnalyticsItems> {
    items_with(conn, &period_and_previous(start_date, end_date)?)
}

// ---- People and PCs ---------------------------------------------------------

/// One cashier's showing.
///
/// A voided sale is reported on the row of whoever **made** it, not whoever
/// approved the void, because it is their sale that was undone. That is all it
/// means. It is not a score, and the screen must never present it as one: a
/// void is as often a customer changing their mind or a price typed wrong as
/// anything else. Voided sales are NOT part of `sales_count` either, so they
/// are an extra figure, not a share of it.
#[derive(Serialize)]
pub struct CashierFigures {
    pub user_id: String,
    pub name: String,
    /// Staff are deactivated, never deleted, so a past period still shows them.
    pub active: bool,
    pub sales_centavos: i64,
    pub sales_count: i64,
    pub average_sale_centavos: i64,
    pub discount_centavos: i64,
    pub voided_count: i64,
    pub voided_centavos: i64,
}

#[derive(Serialize)]
pub struct DeviceFigures {
    pub device_id: String,
    pub name: String,
    pub sales_centavos: i64,
    pub sales_count: i64,
}

#[derive(Serialize)]
pub struct AnalyticsPeople {
    pub start_date: String,
    pub end_date: String,
    pub cashiers: Vec<CashierFigures>,
    pub devices: Vec<DeviceFigures>,
}

/// Sales per cashier and per PC. Admin only.
#[tauri::command]
pub async fn analytics_people(
    reports: State<'_, ReportDb>,
    actor_id: String,
    start_date: String,
    end_date: String,
) -> CmdResult<AnalyticsPeople> {
    // Dates first, lock second. See `period_and_previous`.
    let period = period_and_previous(&start_date, &end_date)?;
    read_with(&reports.0, crate::db::open_reader, |conn| {
        // This line must stay above the helper call: the helpers read money and
        // costs and do no checking of their own. Nothing below may move above it.
        require_admin(conn, &actor_id)?;
        people_with(conn, &period)
    })
}

fn people_with(conn: &Connection, p: &Period) -> CmdResult<AnalyticsPeople> {
    let (f, t) = (ymd(p.from), ymd(p.to));
    Ok(AnalyticsPeople {
        cashiers: cashier_figures(conn, &f, &t)?,
        devices: device_figures(conn, &f, &t)?,
        start_date: f,
        end_date: t,
    })
}

fn cashier_figures(conn: &Connection, from: &str, to: &str) -> CmdResult<Vec<CashierFigures>> {
    let oops = "Could not work out the figures per cashier";
    let mut stmt = conn
        .prepare(
            // Completed and voided sales in one pass: the row is about a person,
            // and both halves of their day belong on it.
            "SELECT s.cashier_id,
                    COALESCE(u.display_name, 'Staff member no longer listed'),
                    COALESCE(u.active, 0),
                    COALESCE(SUM(CASE WHEN s.status = 'completed' THEN s.total_centavos END), 0) AS sales,
                    COALESCE(SUM(CASE WHEN s.status = 'completed' THEN 1 END), 0),
                    COALESCE(SUM(CASE WHEN s.status = 'completed' THEN s.discount_centavos END), 0),
                    COALESCE(SUM(CASE WHEN s.status = 'voided' THEN 1 END), 0),
                    COALESCE(SUM(CASE WHEN s.status = 'voided' THEN s.total_centavos END), 0)
             FROM sales s
             LEFT JOIN users u ON u.id = s.cashier_id
             WHERE s.local_date BETWEEN ?1 AND ?2
             GROUP BY s.cashier_id
             ORDER BY sales DESC",
        )
        .map_err(friendly(oops))?;
    let rows = stmt
        .query_map(params![from, to], |r| {
            let sales: i64 = r.get(3)?;
            let count: i64 = r.get(4)?;
            Ok(CashierFigures {
                user_id: r.get(0)?,
                name: r.get(1)?,
                active: r.get::<_, i64>(2)? != 0,
                sales_centavos: sales,
                sales_count: count,
                average_sale_centavos: if count > 0 { sales / count } else { 0 },
                discount_centavos: r.get(5)?,
                voided_count: r.get(6)?,
                voided_centavos: r.get(7)?,
            })
        })
        .map_err(friendly(oops))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly(oops))?;
    Ok(rows)
}

fn device_figures(conn: &Connection, from: &str, to: &str) -> CmdResult<Vec<DeviceFigures>> {
    let oops = "Could not work out the figures per PC";
    let mut stmt = conn
        .prepare(
            "SELECT s.device_id,
                    COALESCE(d.name, 'PC no longer listed'),
                    COALESCE(SUM(s.total_centavos), 0) AS sales,
                    COUNT(*)
             FROM sales s
             LEFT JOIN devices d ON d.id = s.device_id
             WHERE s.status = 'completed' AND s.local_date BETWEEN ?1 AND ?2
             GROUP BY s.device_id
             ORDER BY sales DESC",
        )
        .map_err(friendly(oops))?;
    let rows = stmt
        .query_map(params![from, to], |r| {
            Ok(DeviceFigures {
                device_id: r.get(0)?,
                name: r.get(1)?,
                sales_centavos: r.get(2)?,
                sales_count: r.get(3)?,
            })
        })
        .map_err(friendly(oops))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly(oops))?;
    Ok(rows)
}

#[cfg(test)]
fn analytics_people_for(
    conn: &Connection,
    start_date: &str,
    end_date: &str,
) -> CmdResult<AnalyticsPeople> {
    people_with(conn, &period_and_previous(start_date, end_date)?)
}

// ---- Stock on hand, and what will run out -----------------------------------

/// How many days of selling the run-out estimate is based on.
const RATE_WINDOW_DAYS: i64 = 30;

/// An item needs to have sold on at least this many separate days before a
/// "days left" figure means anything. One busy Saturday is not a pattern.
const MIN_SELLING_DAYS: i64 = 3;

/// One item's stock, and how fast it is going.
#[derive(Serialize)]
pub struct StockRow {
    pub item_id: String,
    pub name: String,
    pub category: String,
    pub stock: i64,
    /// What it costs today. Stock on the shelf has no older cost.
    pub cost_centavos: i64,
    /// Stock times cost: the money sitting in this item.
    pub value_centavos: i64,
    pub sold_in_window: i64,
    /// How many separate days it sold on. Below `MIN_SELLING_DAYS` there is
    /// not enough of a pattern to predict anything.
    pub selling_days: i64,
    /// Pieces a day, times 100, so the rate stays a whole number. 250 means
    /// two and a half a day.
    pub per_day_x100: i64,
    /// How many days the rate was worked out over. Normally the whole window,
    /// but less for something that only arrived last week — dividing a new
    /// item's sales by 30 days would say it lasts six times longer than it does.
    pub rate_days: i64,
    /// Days of stock left at that rate, or none when there is too little
    /// history. A made-up number here would be worse than no number.
    pub days_left: Option<i64>,
}

#[derive(Serialize)]
pub struct AnalyticsStock {
    /// The selling window the rate is worked out from: always the last 30 days
    /// up to today, whatever period the rest of the screen is showing. Stock is
    /// what is on the shelf now, so the question "when does it run out?" is
    /// about now, not about the period being looked at.
    pub window_from: String,
    pub window_to: String,
    pub window_days: i64,
    /// Everything on the shelf, valued at cost. Items with negative stock are
    /// left out of this: that is a counting mistake, not money on a shelf.
    pub total_value_centavos: i64,
    /// How many items that total covers.
    pub items_counted: i64,
    /// Items in stock with no cost entered, so the total is too low by whatever
    /// they are worth.
    pub no_cost_count: i64,
    /// Soonest to run out first. Only items with enough history to say.
    pub running_out: Vec<StockRow>,
    /// Below zero: the till has sold more than the records say existed. These
    /// need a count, not a reorder, so they are kept apart.
    pub negative: Vec<StockRow>,
}

/// Stock on hand, what it is worth, and what is about to run out. Admin only.
#[tauri::command]
pub async fn analytics_stock(
    reports: State<'_, ReportDb>,
    actor_id: String,
) -> CmdResult<AnalyticsStock> {
    // Dates first, lock second, as everywhere else in this file: nothing that
    // can fail on a calendar edge may run while a database lock is held.
    let today = parse_date(&today_local(), "Today's date")?;
    let from = today
        .checked_sub_signed(Duration::days(RATE_WINDOW_DAYS - 1))
        .ok_or("This PC's clock is set to a date I cannot work with.")?;

    read_with(&reports.0, crate::db::open_reader, |conn| {
        // This line must stay above the helper call: the helper reads costs and
        // does no checking of its own. Nothing below may move above it.
        require_admin(conn, &actor_id)?;
        stock_with(conn, from, today)
    })
}

fn stock_with(
    conn: &Connection,
    from_date: NaiveDate,
    to_date: NaiveDate,
) -> CmdResult<AnalyticsStock> {
    let (from, to) = (ymd(from_date), ymd(to_date));
    // The divisor is the window actually asked for, never a constant that
    // could drift away from the dates printed on the screen.
    let window_days = ((to_date - from_date).num_days() + 1).max(1);
    // How fast each item has been selling, added up by the database.
    let oops = "Could not work out how fast items are selling";
    let mut stmt = conn
        .prepare(
            "SELECT l.item_id, SUM(l.quantity), COUNT(DISTINCT s.local_date), MIN(s.local_date)
             FROM sale_lines l JOIN sales s ON s.id = l.sale_id
             WHERE s.status = 'completed' AND s.local_date BETWEEN ?1 AND ?2
             GROUP BY l.item_id",
        )
        .map_err(friendly(oops))?;
    let rate: HashMap<String, (i64, i64, String)> = stmt
        .query_map(params![&from, &to], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ),
            ))
        })
        .map_err(friendly(oops))?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(friendly(oops))?;

    // When each item first appeared in the shop. Stock movements are stamped in
    // UTC, which is 8 hours behind the shop's own day, so a delivery recorded
    // before 8am local reads as the day before.
    //
    // This is only ever used as the EARLIER of it and the item's first sale.
    // That is the right choice because it is stable for old stock — it can
    // never make a long-standing item look new — but be clear about the cost:
    // a day too early means a slightly longer window, a slightly lower rate
    // and a slightly later warning. For a five-day-old item that is 8 a day
    // reported instead of 10. Small, and in the unhelpful direction, so do not
    // widen it further.
    let oops = "Could not work out how long items have been stocked";
    let mut stmt = conn
        .prepare(
            // `substr` of the smallest timestamp, not `date()` of each row.
            // Timestamps are always written as "2026-11-16T08:30:00Z", one
            // fixed shape, so the smallest text is the earliest moment. That
            // keeps SQLite from calling a date function on every movement row
            // in the shop's history, and — because the column is never empty —
            // it cannot hand back a NULL. `date()` did: one unreadable
            // timestamp arriving from another PC would have failed the whole
            // query and blanked the card.
            "SELECT item_id, substr(MIN(created_at_utc), 1, 10)
             FROM stock_movements GROUP BY item_id",
        )
        .map_err(friendly(oops))?;
    // Read as optional even so: a date this cannot read must mean "nothing
    // known about this item", never "no stock screen for anybody".
    let first_stocked: HashMap<String, String> = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .map_err(friendly(oops))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly(oops))?
        .into_iter()
        .filter_map(|(id, date)| date.map(|d| (id, d)))
        .collect();

    // Everything still for sale, with what is on the shelf.
    let oops = "Could not read the stock on hand";
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.name, i.category, st.stock, i.cost_centavos
             FROM items i JOIN item_stock st ON st.item_id = i.id
             WHERE i.archived = 0",
        )
        .map_err(friendly(oops))?;
    let rows = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let stock: i64 = r.get(3)?;
            let cost: i64 = r.get(4)?;
            let (sold, days, first_sale) = match rate.get(&id) {
                Some((sold, days, first)) => (*sold, *days, Some(first.as_str())),
                None => (0, 0, None),
            };
            // Pieces a day over all the days the item could have sold on, not
            // over the days it happened to sell on: something that sells 10 on
            // one day a week does not last a day. But a thing that only arrived
            // last week is divided by last week, not by the whole month, or it
            // would be promised to last six times longer than it will.
            let rate_days = days_available(
                window_days,
                from_date,
                to_date,
                first_stocked.get(&id),
                first_sale,
            );
            // `.max(1)` changes nothing today: `days_available` already clamps.
            // It is here because this division runs with the report
            // connection's lock held, and a panic would poison it (read_with
            // recovers, but a backup restore waits on that lock while holding
            // the till's). Too cheap not to.
            let per_day_x100 = sold.saturating_mul(100) / rate_days.max(1);
            Ok(StockRow {
                value_centavos: stock.max(0).saturating_mul(cost),
                days_left: days_left(stock, per_day_x100, days),
                item_id: id,
                name: r.get(1)?,
                category: category_label(&r.get::<_, String>(2)?),
                stock,
                cost_centavos: cost,
                sold_in_window: sold,
                selling_days: days,
                per_day_x100,
                rate_days,
            })
        })
        .map_err(friendly(oops))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly(oops))?;

    let total_value_centavos = rows
        .iter()
        .map(|r| r.value_centavos)
        .fold(0i64, i64::saturating_add);
    let items_counted = rows.iter().filter(|r| r.stock > 0).count() as i64;
    let no_cost_count = rows
        .iter()
        .filter(|r| r.stock > 0 && r.cost_centavos == 0)
        .count() as i64;

    let mut negative: Vec<StockRow> = Vec::new();
    let mut running_out: Vec<StockRow> = Vec::new();
    for row in rows {
        if row.stock < 0 {
            negative.push(row);
        } else if row.days_left.is_some() {
            running_out.push(row);
        }
    }

    // Soonest first; the biggest seller first when two run out on the same day,
    // because that is the one that costs the most to be out of.
    running_out.sort_by(|a, b| {
        a.days_left
            .cmp(&b.days_left)
            .then_with(|| b.per_day_x100.cmp(&a.per_day_x100))
    });
    // Worst hole first.
    negative.sort_by(|a, b| a.stock.cmp(&b.stock).then_with(|| a.name.cmp(&b.name)));

    Ok(AnalyticsStock {
        window_from: from,
        window_to: to,
        window_days,
        total_value_centavos,
        items_counted,
        no_cost_count,
        running_out,
        negative,
    })
}

/// How many days of the window this item could actually have been sold on.
///
/// The earlier of "when it was first stocked" and "when it first sold" is when
/// the shop had it. Anything before the window does not count, so an item that
/// has been on the shelf for years simply gets the whole window.
fn days_available(
    window_days: i64,
    from: NaiveDate,
    to: NaiveDate,
    first_stocked: Option<&String>,
    first_sale: Option<&str>,
) -> i64 {
    let parse = |t: &str| NaiveDate::parse_from_str(t, "%Y-%m-%d").ok();
    let started = [first_stocked.map(|s| s.as_str()), first_sale]
        .into_iter()
        .flatten()
        .filter_map(parse)
        .min();
    let Some(started) = started else {
        return window_days; // nothing known about it; treat it as always here
    };
    if started <= from {
        return window_days;
    }
    // At least 1: an item first stocked today still divides by a day, not zero.
    ((to - started).num_days() + 1).clamp(1, window_days)
}

/// Days of stock left, or none when there is no honest answer.
///
/// None means "not enough history": the item is new, or it has sold on only a
/// day or two, or it is not selling at all. Guessing in any of those cases
/// would put a number on the screen that the owner could act on and be wrong.
fn days_left(stock: i64, per_day_x100: i64, selling_days: i64) -> Option<i64> {
    if stock < 0 || selling_days < MIN_SELLING_DAYS || per_day_x100 <= 0 {
        return None;
    }
    // stock ÷ (per_day_x100 / 100), kept in whole numbers. Rounded down, so
    // the warning comes a little early rather than a little late.
    Some(stock.saturating_mul(100) / per_day_x100)
}

#[cfg(test)]
fn analytics_stock_for(conn: &Connection, from: &str, to: &str) -> CmdResult<AnalyticsStock> {
    stock_with(
        conn,
        parse_date(from, "The start date")?,
        parse_date(to, "The end date")?,
    )
}

// ---- Saving the figures as a spreadsheet ------------------------------------
//
// One CSV file holding the four tables the owner asked for: the summary, the
// day-by-day figures, the items, and the people. Four files would be tidier to
// a programmer and worse for the person who has to find them again.
//
// Two things matter for a file that will be opened in Excel:
//   * Amounts are written as plain numbers — 1234.50, no peso sign, no commas
//     for thousands — or the spreadsheet reads them as text and refuses to add
//     them up. The heading says the amounts are in pesos.
//   * The file starts with a byte-order mark. Without it Excel on Windows
//     reads the file as the old Windows codepage and an item called "Piña"
//     arrives as "PiÃ±a".

/// Where exports land. A plain, visible folder beside the data and the backups.
fn reports_dir() -> std::path::PathBuf {
    // C:\StorePOS\reports, or C:\StorePOS-TEST\reports in test mode.
    crate::mode::root().join("reports")
}

/// Centavos as a spreadsheet understands money: "1234.50", and "-12.00" for a
/// negative. Integer arithmetic throughout; the decimal point is punctuation.
fn pesos(centavos: i64) -> String {
    let sign = if centavos < 0 { "-" } else { "" };
    let v = centavos.unsigned_abs();
    format!("{sign}{}.{:02}", v / 100, v % 100)
}

/// One CSV field. Anything with a comma, a quote or a line break is wrapped in
/// quotes, and quotes inside are doubled — the rule every spreadsheet follows.
fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// A cell holding TEXT that came from the shop's own data: an item name, a
/// category, a person, a PC, the store's name.
///
/// A spreadsheet treats a cell beginning with `=`, `+`, `-` or `@` as a
/// formula and runs it when the file is opened. An item innocently named
/// "=2 for 1" would be calculated; a malicious one could reach out to the
/// internet carrying the figure beside it. Prefixing a quote makes the
/// spreadsheet show the text and run nothing.
///
/// Numbers must NOT go through this: they are written by `pesos()` and need to
/// stay numbers, including a negative profit like -12.00, or the owner cannot
/// add up a column.
fn csv_text(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_string()
    }
}

fn csv_row(fields: &[String]) -> String {
    fields
        .iter()
        .map(|f| csv_field(f))
        .collect::<Vec<_>>()
        .join(",")
        + "\r\n"
}

/// A heading line above each block, so the file reads top to bottom.
fn csv_title(out: &mut String, title: &str) {
    out.push_str("\r\n");
    out.push_str(&csv_row(&[title.to_string()]));
}

#[derive(Serialize)]
pub struct ExportResult {
    /// Where it was saved on the PC. Empty on the tablet, where the person
    /// chose the place on Android's save screen.
    pub path: String,
    /// How many rows of figures were written, not counting headings.
    pub rows: i64,
    /// False only on the tablet, when the person backed out of the save
    /// screen: then nothing left the tablet and nothing was logged.
    pub saved: bool,
}

/// Write the period's figures to a CSV file and say where it went. Admin only.
#[tauri::command]
pub async fn export_report_csv(
    app: tauri::AppHandle,
    db: State<'_, Db>,
    reports: State<'_, ReportDb>,
    actor_id: String,
    start_date: String,
    end_date: String,
) -> CmdResult<ExportResult> {
    // Dates first, lock second. See `period_and_previous`.
    let period = period_and_previous(&start_date, &end_date)?;
    let (from, to) = (ymd(period.from), ymd(period.to));

    // Everything is read in ONE read transaction on the report connection, so
    // every block in the file describes the same moment even if a sale lands
    // meanwhile. That connection is released before the file is written:
    // writing to disk can block for a long time on a slow drive.
    let (csv, rows, store_name) = read_with(&reports.0, crate::db::open_reader, |conn| {
        // This line must stay above the reads: they include costs and profit.
        require_admin(conn, &actor_id)?;
        let summary = summary_with(conn, &period)?;
        let time = time_with(conn, &period)?;
        let items = items_with(conn, &period)?;
        let people = people_with(conn, &period)?;
        // The shop's name is in `stores`, which is where every other reader
        // looks. (This used to ask app_settings, which has no such row, so
        // every export came out headed "Store".)
        let store_name: String = conn
            .query_row("SELECT name FROM stores LIMIT 1", [], |r| r.get(0))
            .unwrap_or_else(|_| "Store".to_string());
        let (csv, rows) = build_csv(&store_name, &summary, &time, &items, &people);
        Ok((csv, rows, store_name))
    })?;

    let dir = reports_dir();
    // The tablet keeps no spreadsheet in its private folder once the save
    // screen is done; one left by an app closed mid-save holds costs and
    // profit, so it goes now (T7-12 review).
    #[cfg(target_os = "android")]
    for left in std::fs::read_dir(&dir).into_iter().flatten().filter_map(Result::ok) {
        let p = left.path();
        if matches!(p.extension().and_then(|x| x.to_str()), Some("csv") | Some("part")) {
            let _ = std::fs::remove_file(p);
        }
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not make the reports folder {}. ({e})", dir.display()))?;
    // Only letters and digits survive, so nothing here can climb out of the
    // folder, name a Windows device, or end in a dot or a space. Capped,
    // because a very long shop name would push the whole path past Windows'
    // limit and the write would simply fail.
    let safe_store: String = store_name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_lowercase()
        .chars()
        .take(40)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let name = format!(
        "{}-{}-to-{}.csv",
        if safe_store.is_empty() {
            "store".into()
        } else {
            safe_store
        },
        from,
        to
    );
    let path = dir.join(&name);

    // The byte-order mark goes first, before anything else.
    let mut bytes = Vec::with_capacity(csv.len() + 3);
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(csv.as_bytes());

    // Written beside the real file and then renamed over it. `fs::write`
    // empties the old file first, so a full disk or a power cut would destroy
    // last week's export and leave a short file that still looks like figures.
    let part = dir.join(format!("{name}.part"));
    std::fs::write(&part, &bytes).map_err(|e| {
        let _ = std::fs::remove_file(&part); // no half-written file left behind
        format!(
            "Could not save the spreadsheet into {}. Check the folder exists and the disk is not full. ({e})",
            dir.display()
        )
    })?;
    std::fs::rename(&part, &path).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!(
            "Could not save the spreadsheet as {}. If that file is open in Excel, close it and try again. ({e})",
            path.display()
        )
    })?;

    // The tablet (T7-12): the file just written sits in the app's private
    // folder, where nobody can open it. Android's save screen lets the person
    // put it in Downloads, Google Drive or a USB stick; the private copy goes
    // either way. Backing out means nothing left the tablet: no log entry.
    #[cfg(target_os = "android")]
    {
        let saved = match crate::tablet_backup::files(&app) {
            Ok(files) => files.save_as_typed(&path, &name, "text/csv").await,
            Err(e) => Err(e),
        };
        let _ = std::fs::remove_file(&path);
        if !saved.map_err(|e| format!("Could not save the spreadsheet there. ({e})"))? {
            return Ok(ExportResult { path: String::new(), rows, saved: false });
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = &app;

    // Who took the figures out of the shop, and which days. Written after the
    // file exists, so the log never claims an export that did not happen.
    {
        let conn = db.0.lock().unwrap();
        log_action(
            &conn,
            Some(&actor_id),
            "export_report",
            &serde_json::json!({ "from": from, "to": to, "rows": rows, "file": name }),
        )
        .map_err(|e| {
            if cfg!(target_os = "android") {
                // The private copy is gone; the file is where the person chose.
                format!("The spreadsheet was saved, but it could not be written to the activity log: {e}")
            } else {
                format!(
                    "The file was saved to {}, but it could not be written to the activity log: {e}",
                    path.display()
                )
            }
        })?;
    }

    Ok(ExportResult {
        // On the tablet the place was chosen on Android's save screen.
        path: if cfg!(target_os = "android") { String::new() } else { path.display().to_string() },
        rows,
        saved: true,
    })
}

/// The whole file as text. Kept apart from the writing so it can be tested
/// without touching a disk.
fn build_csv(
    store_name: &str,
    summary: &AnalyticsSummary,
    time: &AnalyticsTime,
    items: &AnalyticsItems,
    people: &AnalyticsPeople,
) -> (String, i64) {
    let mut out = String::new();
    let mut rows = 0i64;
    let s = |t: &str| t.to_string();

    out.push_str(&csv_row(&[csv_text(store_name)]));
    out.push_str(&csv_row(&[format!(
        "Sales figures for {} to {}",
        summary.start_date, summary.end_date
    )]));
    out.push_str(&csv_row(&[s("All amounts are in pesos.")]));
    out.push_str(&csv_row(&[s(
        "Completed sales only. Voided sales are listed separately and never counted as takings.",
    )]));

    // ---- 1. The headline figures, this period beside the one before --------
    csv_title(&mut out, "Summary");
    out.push_str(&csv_row(&[
        s("Figure"),
        format!("{} to {}", summary.start_date, summary.end_date),
        format!(
            "{} to {}",
            summary.previous_start_date, summary.previous_end_date
        ),
    ]));
    let c = &summary.current;
    let p = &summary.previous;
    for (label, now, before) in [
        ("Total sales", c.sales_centavos, p.sales_centavos),
        ("Cash", c.cash_centavos, p.cash_centavos),
        ("GCash", c.gcash_centavos, p.gcash_centavos),
        ("Cost of what was sold", c.cost_centavos, p.cost_centavos),
        ("Profit", c.profit_centavos, p.profit_centavos),
        ("Discounts given", c.discount_centavos, p.discount_centavos),
        (
            "Average per sale",
            c.average_sale_centavos,
            p.average_sale_centavos,
        ),
        (
            "Value of voided sales",
            c.voided_centavos,
            p.voided_centavos,
        ),
    ] {
        out.push_str(&csv_row(&[s(label), pesos(now), pesos(before)]));
        rows += 1;
    }
    for (label, now, before) in [
        ("Number of sales", c.sales_count, p.sales_count),
        ("Items sold", c.items_sold, p.items_sold),
        ("Number of voided sales", c.voided_count, p.voided_count),
    ] {
        out.push_str(&csv_row(&[s(label), now.to_string(), before.to_string()]));
        rows += 1;
    }
    if !summary.no_cost_items.is_empty() {
        out.push_str(&csv_row(&[format!(
            "Warning: {} item(s) sold have no cost entered, so profit is too high",
            summary.no_cost_items.len()
        )]));
    }

    // ---- 2. Day by day (or hour by hour for a single day) ------------------
    csv_title(
        &mut out,
        if time.granularity == "hour" {
            "Hour by hour"
        } else {
            "Day by day"
        },
    );
    out.push_str(&csv_row(&[s("When"), s("Sales"), s("Number of sales")]));
    for point in &time.points {
        // The whole date, not "5 Nov": a spreadsheet reads a bare day and month
        // as this year, which is wrong for any period crossing New Year.
        let when = if time.granularity == "day" {
            &point.key
        } else {
            &point.label
        };
        out.push_str(&csv_row(&[
            csv_text(when),
            pesos(point.sales_centavos),
            point.sales_count.to_string(),
        ]));
        rows += 1;
    }

    // ---- 3. Items ----------------------------------------------------------
    csv_title(&mut out, "Items sold (before any whole-sale discount)");
    out.push_str(&csv_row(&[
        s("Item"),
        s("Category"),
        s("Quantity"),
        s("Sales"),
        s("Cost"),
        s("Profit"),
    ]));
    for item in &items.items {
        out.push_str(&csv_row(&[
            csv_text(&item.name),
            csv_text(&item.category),
            item.quantity.to_string(),
            pesos(item.sales_centavos),
            pesos(item.cost_centavos),
            pesos(item.profit_centavos),
        ]));
        rows += 1;
    }

    csv_title(&mut out, "Categories");
    out.push_str(&csv_row(&[
        s("Category"),
        s("Quantity"),
        s("Sales"),
        s("Profit"),
    ]));
    for cat in &items.categories {
        out.push_str(&csv_row(&[
            csv_text(&cat.category),
            cat.quantity.to_string(),
            pesos(cat.sales_centavos),
            pesos(cat.profit_centavos),
        ]));
        rows += 1;
    }

    csv_title(&mut out, "In stock but nothing sold in this period");
    out.push_str(&csv_row(&[
        s("Item"),
        s("In stock now"),
        s("Value at cost"),
        s("Last sold"),
    ]));
    for m in &items.slow_movers {
        out.push_str(&csv_row(&[
            csv_text(&m.name),
            m.stock.to_string(),
            pesos(m.value_centavos),
            csv_text(
                m.last_sold_date
                    .as_deref()
                    .unwrap_or("not in the last year"),
            ),
        ]));
        rows += 1;
    }

    // ---- 4. People and PCs -------------------------------------------------
    csv_title(
        &mut out,
        "Per cashier (voided sales are NOT part of their sales)",
    );
    out.push_str(&csv_row(&[
        s("Who"),
        s("Still active"),
        s("Sales"),
        s("Number of sales"),
        s("Average sale"),
        s("Discounts given"),
        s("Their sales later voided"),
        s("Value of those"),
    ]));
    for cash in &people.cashiers {
        out.push_str(&csv_row(&[
            csv_text(&cash.name),
            s(if cash.active { "yes" } else { "no" }),
            pesos(cash.sales_centavos),
            cash.sales_count.to_string(),
            pesos(cash.average_sale_centavos),
            pesos(cash.discount_centavos),
            cash.voided_count.to_string(),
            pesos(cash.voided_centavos),
        ]));
        rows += 1;
    }

    csv_title(&mut out, "Per PC");
    out.push_str(&csv_row(&[s("PC"), s("Sales"), s("Number of sales")]));
    for dev in &people.devices {
        out.push_str(&csv_row(&[
            csv_text(&dev.name),
            pesos(dev.sales_centavos),
            dev.sales_count.to_string(),
        ]));
        rows += 1;
    }

    (out, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{sale, TestDb};

    fn admin_and_db() -> (TestDb, String) {
        let db = TestDb::new();
        let admin = db.add_user("owner", "Owner", "admin");
        (db, admin)
    }

    #[test]
    fn summary_counts_completed_sales_and_reports_voids_apart() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 10_000).on_date("2026-11-10"));
        db.add_sale(sale(&admin, 5_000).on_date("2026-11-10"));
        db.add_sale(sale(&admin, 7_000).voided().on_date("2026-11-10"));

        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(s.current.sales_centavos, 15_000);
        assert_eq!(s.current.sales_count, 2);
        assert_eq!(s.current.average_sale_centavos, 7_500);
        assert_eq!(s.current.voided_count, 1);
        assert_eq!(s.current.voided_centavos, 7_000);
    }

    #[test]
    fn previous_period_is_the_same_length_immediately_before() {
        let (db, admin) = admin_and_db();
        // 7-day period 8–14 Nov; the comparison must be 1–7 Nov.
        db.add_sale(sale(&admin, 1_000).on_date("2026-11-14"));
        db.add_sale(sale(&admin, 9_000).on_date("2026-11-07"));
        db.add_sale(sale(&admin, 50_000).on_date("2026-10-31")); // outside both

        let s = analytics_summary_for(&db.conn, "2026-11-08", "2026-11-14").unwrap();
        assert_eq!(s.previous_start_date, "2026-11-01");
        assert_eq!(s.previous_end_date, "2026-11-07");
        assert_eq!(s.current.sales_centavos, 1_000);
        assert_eq!(s.previous.sales_centavos, 9_000);
    }

    #[test]
    fn profit_is_sales_after_discount_minus_the_cost_snapshot() {
        let (db, admin) = admin_and_db();
        let item = db.add_item("Rice 1kg", 6_000, 4_000);
        // Two bags: ₱120 of goods costing ₱80, with ₱20 off the sale.
        db.add_sale(
            sale(&admin, 10_000)
                .discount(2_000)
                .on_date("2026-11-10")
                .line(&item, 2, 6_000, 4_000),
        );

        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(s.current.sales_centavos, 10_000); // already after the discount
        assert_eq!(s.current.cost_centavos, 8_000);
        assert_eq!(s.current.profit_centavos, 2_000);
        assert_eq!(s.current.discount_centavos, 2_000);
        assert_eq!(s.current.items_sold, 2);
    }

    #[test]
    fn items_sold_with_no_cost_are_listed_so_profit_is_not_trusted_blindly() {
        let (db, admin) = admin_and_db();
        let priced = db.add_item("Coke", 2_000, 1_500);
        let free = db.add_item("Mystery box", 5_000, 0);
        db.add_sale(
            sale(&admin, 7_000)
                .on_date("2026-11-10")
                .line(&priced, 1, 2_000, 1_500)
                .line(&free, 1, 5_000, 0),
        );

        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(s.no_cost_items.len(), 1);
        assert_eq!(s.no_cost_items[0].name, "Mystery box");
        assert_eq!(s.no_cost_items[0].quantity, 1);
    }

    #[test]
    fn a_period_with_no_sales_is_all_zeroes_not_an_error() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 1_000).on_date("2026-01-01"));

        let s = analytics_summary_for(&db.conn, "2026-11-01", "2026-11-30").unwrap();
        assert_eq!(s.current.sales_centavos, 0);
        assert_eq!(s.current.sales_count, 0);
        assert_eq!(s.current.average_sale_centavos, 0);
        assert_eq!(s.current.profit_centavos, 0);
    }

    #[test]
    fn cash_and_gcash_always_add_up_to_the_sales_total() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 6_234).on_date("2026-11-10"));
        db.add_sale(sale(&admin, 7_777).gcash().on_date("2026-11-10"));

        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(
            s.current.cash_centavos + s.current.gcash_centavos,
            s.current.sales_centavos
        );
        assert_eq!(s.current.cash_centavos, 6_234);
        assert_eq!(s.current.gcash_centavos, 7_777);
    }

    #[test]
    fn daily_points_include_empty_days_and_add_up_to_the_summary() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 3_000).on_date("2026-11-10"));
        db.add_sale(sale(&admin, 4_000).on_date("2026-11-12"));

        let t = analytics_time_for(&db.conn, "2026-11-10", "2026-11-12").unwrap();
        assert_eq!(t.granularity, "day");
        assert_eq!(t.points.len(), 3);
        assert_eq!(
            t.points[1].sales_centavos, 0,
            "the quiet day must still be a column"
        );

        let charted: i64 = t.points.iter().map(|p| p.sales_centavos).sum();
        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-12").unwrap();
        assert_eq!(charted, s.current.sales_centavos);
    }

    #[test]
    fn one_day_is_shown_by_the_hour() {
        let (db, admin) = admin_and_db();
        db.add_sale(
            sale(&admin, 2_500)
                .on_date("2026-11-10")
                .at_time("14:30:00"),
        );

        let t = analytics_time_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(t.granularity, "hour");
        assert_eq!(t.points.len(), 24);
        assert_eq!(t.points[14].sales_centavos, 2_500);
        assert_eq!(t.points[14].label, "2pm");
        assert_eq!(t.points[9].sales_centavos, 0);
    }

    #[test]
    fn the_busy_grid_puts_a_sale_on_the_right_weekday_and_hour() {
        let (db, admin) = admin_and_db();
        // 2026-11-14 is a Saturday (weekday index 5).
        db.add_sale(
            sale(&admin, 8_000)
                .on_date("2026-11-14")
                .at_time("17:05:00"),
        );

        let t = analytics_time_for(&db.conn, "2026-11-09", "2026-11-15").unwrap();
        assert_eq!(t.heat[5][17], 8_000);
        assert_eq!(t.by_weekday[5], 8_000);
        assert_eq!(t.by_hour[17], 8_000);
        assert_eq!(
            t.by_weekday.iter().sum::<i64>(),
            t.by_hour.iter().sum::<i64>()
        );
    }

    /// The one that matters most: with a messy week of cash, GCash, discounts
    /// and voids, every view of the same period must add up to the same money.
    /// If a void ever leaks into the chart but not the headline, or the grid
    /// drifts from the total, this fails.
    #[test]
    fn every_view_of_the_same_period_adds_up_to_the_same_money() {
        let (db, admin) = admin_and_db();
        let ana = db.add_user("ana", "Ana Cruz", "cashier");
        db.add_sale(
            sale(&admin, 12_500)
                .on_date("2026-11-09")
                .at_time("09:15:00"),
        );
        db.add_sale(
            sale(&ana, 7_250)
                .gcash()
                .on_date("2026-11-09")
                .at_time("18:40:00"),
        );
        db.add_sale(
            sale(&ana, 9_000)
                .discount(1_000)
                .on_date("2026-11-11")
                .at_time("13:05:00"),
        );
        db.add_sale(
            sale(&admin, 40_000)
                .voided()
                .on_date("2026-11-11")
                .at_time("13:30:00"),
        );
        db.add_sale(
            sale(&admin, 3_333)
                .gcash()
                .on_date("2026-11-14")
                .at_time("20:00:00"),
        );
        db.add_sale(sale(&ana, 15_000).on_date("2026-12-01")); // outside the period

        let s = analytics_summary_for(&db.conn, "2026-11-09", "2026-11-15").unwrap();
        let t = analytics_time_for(&db.conn, "2026-11-09", "2026-11-15").unwrap();

        let expected = 12_500 + 7_250 + 9_000 + 3_333;
        assert_eq!(s.current.sales_centavos, expected, "headline total");
        assert_eq!(
            s.current.cash_centavos + s.current.gcash_centavos,
            expected,
            "cash and GCash must account for all of it"
        );
        assert_eq!(
            t.points.iter().map(|p| p.sales_centavos).sum::<i64>(),
            expected,
            "the daily chart must add up to the headline"
        );
        assert_eq!(
            t.heat.iter().flatten().sum::<i64>(),
            expected,
            "the busy-times grid must add up to the headline"
        );
        assert_eq!(t.by_weekday.iter().sum::<i64>(), expected);
        assert_eq!(t.by_hour.iter().sum::<i64>(), expected);
        // The void is reported, but never inside the money above.
        assert_eq!(s.current.voided_count, 1);
        assert_eq!(s.current.voided_centavos, 40_000);
    }

    #[test]
    fn voiding_an_older_sale_takes_it_off_the_day_it_was_made() {
        let (db, admin) = admin_and_db();
        // Rung up on the 2nd, voided later; the void belongs to the 2nd.
        db.add_sale(sale(&admin, 5_000).voided().on_date("2026-11-02"));
        db.add_sale(sale(&admin, 8_000).on_date("2026-11-10"));

        let old = analytics_summary_for(&db.conn, "2026-11-02", "2026-11-02").unwrap();
        assert_eq!(old.current.sales_centavos, 0);
        assert_eq!(old.current.voided_count, 1);

        let now = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(now.current.sales_centavos, 8_000);
        assert_eq!(
            now.current.voided_count, 0,
            "the void belongs to its own day"
        );
    }

    #[test]
    fn a_sale_keeps_the_price_and_cost_it_had_even_if_the_item_changes_later() {
        let (db, admin) = admin_and_db();
        let item = db.add_item("Rice 1kg", 6_000, 4_000);
        db.add_sale(
            sale(&admin, 6_000)
                .on_date("2026-11-10")
                .line(&item, 1, 6_000, 4_000),
        );
        // The shop puts the price and the cost up afterwards.
        db.conn
            .execute(
                "UPDATE items SET price_centavos = 9_000, cost_centavos = 7_000 WHERE id = ?1",
                rusqlite::params![item],
            )
            .unwrap();

        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(
            s.current.cost_centavos, 4_000,
            "history must not be rewritten"
        );
        assert_eq!(s.current.profit_centavos, 2_000);
    }

    #[test]
    fn sales_either_side_of_midnight_land_on_their_own_days() {
        let (db, admin) = admin_and_db();
        db.add_sale(
            sale(&admin, 1_100)
                .on_date("2026-11-10")
                .at_time("23:59:00"),
        );
        db.add_sale(
            sale(&admin, 2_200)
                .on_date("2026-11-11")
                .at_time("00:01:00"),
        );

        let first = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        let second = analytics_summary_for(&db.conn, "2026-11-11", "2026-11-11").unwrap();
        assert_eq!(first.current.sales_centavos, 1_100);
        assert_eq!(second.current.sales_centavos, 2_200);

        // And the late sale is on the 11pm hour, not rounded into the next day.
        let t = analytics_time_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(t.points[23].sales_centavos, 1_100);
    }

    #[test]
    fn the_period_before_crosses_a_month_boundary_correctly() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 1_000).on_date("2026-03-01"));

        // March 1–3 should compare with February 26–28 of a non-leap year.
        let s = analytics_summary_for(&db.conn, "2026-03-01", "2026-03-03").unwrap();
        assert_eq!(s.previous_start_date, "2026-02-26");
        assert_eq!(s.previous_end_date, "2026-02-28");
    }

    #[test]
    fn the_period_before_crosses_a_year_boundary_correctly() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 2_000).on_date("2027-01-03"));
        db.add_sale(sale(&admin, 7_000).on_date("2026-12-30"));

        // The first week of 2027 compares with the last week of 2026.
        let s = analytics_summary_for(&db.conn, "2027-01-01", "2027-01-07").unwrap();
        assert_eq!(s.start_date, "2027-01-01");
        assert_eq!(s.previous_start_date, "2026-12-25");
        assert_eq!(s.previous_end_date, "2026-12-31");
        assert_eq!(s.current.sales_centavos, 2_000);
        assert_eq!(s.previous.sales_centavos, 7_000);
    }

    #[test]
    fn an_absurdly_long_period_is_refused_instead_of_tying_up_the_till() {
        let (db, _admin) = admin_and_db();
        match analytics_summary_for(&db.conn, "1900-01-01", "2099-12-31") {
            Ok(_) => panic!("a 200-year period should be refused"),
            Err(e) => assert!(e.contains("or less"), "unhelpful message: {e}"),
        }
    }

    #[test]
    fn a_cashier_cannot_open_analytics() {
        let db = TestDb::new();
        let cashier = db.add_user("ana", "Ana Cruz", "cashier");
        assert!(require_admin(&db.conn, &cashier).is_err());
    }

    #[test]
    fn dates_given_backwards_are_still_understood() {
        let (db, admin) = admin_and_db();
        db.add_sale(sale(&admin, 1_500).on_date("2026-11-10"));

        let s = analytics_summary_for(&db.conn, "2026-11-12", "2026-11-08").unwrap();
        assert_eq!(s.start_date, "2026-11-08");
        assert_eq!(s.end_date, "2026-11-12");
        assert_eq!(s.current.sales_centavos, 1_500);
    }

    #[test]
    fn a_date_that_is_not_a_date_is_refused_clearly() {
        let (db, _admin) = admin_and_db();
        match analytics_summary_for(&db.conn, "last tuesday", "2026-11-12") {
            Ok(_) => panic!("a nonsense date should be refused"),
            Err(e) => assert!(e.contains("not a date"), "unhelpful message: {e}"),
        }
    }

    // ---- Items, categories and slow movers (AN-03) --------------------------

    #[test]
    fn item_sales_are_the_line_totals_before_a_whole_sale_discount() {
        let (db, admin) = admin_and_db();
        let rice = db.add_item("Rice 1kg", 6_000, 4_000);
        let soap = db.add_item("Soap", 2_500, 1_000);
        // P120 of rice and P25 of soap: P145 of goods, with P20 off the basket.
        db.add_sale(
            sale(&admin, 12_500)
                .discount(2_000)
                .on_date("2026-11-10")
                .line(&rice, 2, 6_000, 4_000)
                .line(&soap, 1, 2_500, 1_000),
        );

        let a = analytics_items_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();

        // The two figures differ on purpose, and the gap is exactly the discount.
        assert_eq!(
            a.items_sales_centavos, 14_500,
            "per-item is before the discount"
        );
        assert_eq!(s.current.sales_centavos, 12_500, "the headline is after it");
        assert_eq!(a.items_sales_centavos - s.current.sales_centavos, 2_000);

        let rice_row = a.items.iter().find(|i| i.item_id == rice).unwrap();
        assert_eq!(rice_row.sales_centavos, 12_000);
        assert_eq!(rice_row.quantity, 2);
        let soap_row = a.items.iter().find(|i| i.item_id == soap).unwrap();
        assert_eq!(soap_row.sales_centavos, 2_500);

        // The table must always add up to the figure printed above it.
        assert_eq!(
            a.items.iter().map(|i| i.sales_centavos).sum::<i64>(),
            a.items_sales_centavos
        );
    }

    #[test]
    fn item_profit_uses_the_cost_on_the_sale_line_not_the_cost_today() {
        let (db, admin) = admin_and_db();
        let rice = db.add_item("Rice 1kg", 6_000, 4_000);
        db.add_sale(
            sale(&admin, 12_000)
                .on_date("2026-11-10")
                .line(&rice, 2, 6_000, 4_000),
        );
        // The supplier puts the cost up after the sale.
        db.conn
            .execute(
                "UPDATE items SET cost_centavos = ?2 WHERE id = ?1",
                params![rice, 5_500],
            )
            .unwrap();

        let a = analytics_items_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(a.items.len(), 1);
        assert_eq!(
            a.items[0].cost_centavos, 8_000,
            "2 x the P40 snapshot, not P55"
        );
        assert_eq!(
            a.items[0].profit_centavos, 4_000,
            "history must not be rewritten"
        );
        assert_eq!(
            a.items[0].profit_centavos,
            a.items[0].sales_centavos - a.items[0].cost_centavos
        );
    }

    #[test]
    fn renaming_an_item_keeps_one_row_under_its_current_name() {
        let (db, admin) = admin_and_db();
        let drink = db.add_item("Softdrink", 2_000, 1_200);
        db.add_sale(
            sale(&admin, 2_000)
                .on_date("2026-11-10")
                .line(&drink, 1, 2_000, 1_200),
        );
        db.conn
            .execute(
                "UPDATE items SET name = ?2 WHERE id = ?1",
                params![drink, "Coke 1.5L"],
            )
            .unwrap();
        // Sold again after the rename, so the two receipts say different names.
        db.add_sale(
            sale(&admin, 4_000)
                .on_date("2026-11-11")
                .line(&drink, 2, 2_000, 1_200),
        );

        let a = analytics_items_for(&db.conn, "2026-11-10", "2026-11-11").unwrap();
        assert_eq!(a.items.len(), 1, "a rename must not split the item in two");
        assert_eq!(
            a.items[0].name, "Coke 1.5L",
            "named as it is in Inventory now"
        );
        assert_eq!(a.items[0].quantity, 3);
        assert_eq!(a.items[0].sales_centavos, 6_000);
    }

    #[test]
    fn an_item_with_no_category_lands_under_no_category_and_the_groups_add_up() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        db.set_category(&coke, "Drinks");
        let sprite = db.add_item("Sprite", 3_000, 1_800);
        db.set_category(&sprite, "Drinks");
        let rice = db.add_item("Rice 1kg", 6_000, 4_000); // category left blank
        db.add_sale(
            sale(&admin, 11_000)
                .on_date("2026-11-10")
                .line(&coke, 1, 2_000, 1_200)
                .line(&sprite, 1, 3_000, 1_800)
                .line(&rice, 1, 6_000, 4_000),
        );

        let a = analytics_items_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(a.categories.len(), 2);
        // Biggest first: P60 of rice beats P50 of drinks.
        assert_eq!(a.categories[0].category, "No category");
        let drinks = a
            .categories
            .iter()
            .find(|c| c.category == "Drinks")
            .unwrap();
        assert_eq!(drinks.quantity, 2);
        assert_eq!(drinks.sales_centavos, 5_000);
        assert_eq!(drinks.cost_centavos, 3_000);
        assert_eq!(drinks.profit_centavos, 2_000);
        let none = a
            .categories
            .iter()
            .find(|c| c.category == "No category")
            .unwrap();
        assert_eq!(none.sales_centavos, 6_000);
        assert_eq!(
            a.items.iter().find(|i| i.item_id == rice).unwrap().category,
            "No category"
        );

        assert_eq!(
            a.categories.iter().map(|c| c.sales_centavos).sum::<i64>(),
            a.items_sales_centavos,
            "the categories must account for every centavo in the item table"
        );
        assert_eq!(
            a.categories.iter().map(|c| c.quantity).sum::<i64>(),
            a.items.iter().map(|i| i.quantity).sum::<i64>()
        );
    }

    #[test]
    fn voided_sales_are_left_out_of_the_item_and_category_figures() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        db.set_category(&coke, "Drinks");
        let rice = db.add_item("Rice 1kg", 6_000, 4_000);
        db.set_category(&rice, "Grocery");
        db.add_stock(&rice, 3);
        db.add_sale(
            sale(&admin, 2_000)
                .on_date("2026-11-10")
                .line(&coke, 1, 2_000, 1_200),
        );
        db.add_sale(
            sale(&admin, 6_000)
                .voided()
                .on_date("2026-11-10")
                .line(&rice, 1, 6_000, 4_000),
        );

        let a = analytics_items_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(a.items.len(), 1, "a voided sale is not a sale");
        assert_eq!(a.items[0].item_id, coke);
        assert_eq!(a.items_sales_centavos, 2_000);
        assert_eq!(a.categories.len(), 1);
        assert_eq!(a.categories[0].category, "Drinks");
        // And because the void sold nothing, the rice is still sitting there.
        assert_eq!(a.slow_movers.len(), 1);
        assert_eq!(a.slow_movers[0].item_id, rice);
    }

    #[test]
    fn an_archived_item_still_shows_for_a_period_it_sold_in_marked_gone() {
        let (db, admin) = admin_and_db();
        let biscuits = db.add_item("Old biscuits", 3_000, 1_500);
        db.add_sale(
            sale(&admin, 3_000)
                .on_date("2026-11-10")
                .line(&biscuits, 1, 3_000, 1_500),
        );
        db.conn
            .execute(
                "UPDATE items SET archived = 1 WHERE id = ?1",
                params![biscuits],
            )
            .unwrap();

        let a = analytics_items_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(
            a.items.len(),
            1,
            "last month's sales do not vanish on archiving"
        );
        assert!(a.items[0].archived);
        assert_eq!(a.items[0].sales_centavos, 3_000);
    }

    #[test]
    fn slow_movers_list_only_stock_that_did_not_sell_in_the_period() {
        let (db, admin) = admin_and_db();
        let moving = db.add_item("Coke", 2_000, 1_200);
        db.add_stock(&moving, 10);
        let dusty = db.add_item("Imported jam", 25_000, 18_000);
        db.set_category(&dusty, "Grocery");
        db.add_stock(&dusty, 4);
        db.add_sale(
            sale(&admin, 2_000)
                .on_date("2026-11-10")
                .line(&moving, 1, 2_000, 1_200),
        );

        let a = analytics_items_for(&db.conn, "2026-11-01", "2026-11-30").unwrap();
        assert_eq!(a.slow_movers.len(), 1, "what sold is not slow");
        let m = &a.slow_movers[0];
        assert_eq!(m.item_id, dusty);
        assert_eq!(m.name, "Imported jam");
        assert_eq!(m.category, "Grocery");
        assert_eq!(m.stock, 4);
        assert_eq!(m.cost_centavos, 18_000);
        assert_eq!(m.value_centavos, 72_000, "4 jars at P180 tied up");
        assert_eq!(m.last_sold_date, None);
        assert_eq!(a.slow_mover_value_centavos, 72_000);
    }

    #[test]
    fn an_archived_item_is_never_a_slow_mover() {
        let (db, _admin) = admin_and_db();
        let gone = db.add_item("Discontinued syrup", 5_000, 3_000);
        db.add_stock(&gone, 7);
        db.conn
            .execute("UPDATE items SET archived = 1 WHERE id = ?1", params![gone])
            .unwrap();
        let live = db.add_item("New biscuits", 1_000, 600);
        db.add_stock(&live, 2);

        let a = analytics_items_for(&db.conn, "2026-11-01", "2026-11-30").unwrap();
        assert_eq!(
            a.slow_movers.len(),
            1,
            "an archived item is not for sale, so not slow"
        );
        assert_eq!(a.slow_movers[0].item_id, live);
        assert_eq!(a.slow_mover_value_centavos, 1_200);
    }

    #[test]
    fn an_item_with_no_stock_or_negative_stock_is_never_a_slow_mover() {
        let (db, _admin) = admin_and_db();
        let never_stocked = db.add_item("Never stocked", 4_000, 2_000);
        let back_to_zero = db.add_item("Back to zero", 4_000, 2_000);
        db.add_stock(&back_to_zero, 5);
        db.add_stock(&back_to_zero, -5);
        let oversold = db.add_item("Oversold", 4_000, 2_000);
        db.add_stock(&oversold, -3);
        let on_the_shelf = db.add_item("On the shelf", 4_000, 2_000);
        db.add_stock(&on_the_shelf, 1);

        let a = analytics_items_for(&db.conn, "2026-11-01", "2026-11-30").unwrap();
        let listed: Vec<&str> = a.slow_movers.iter().map(|m| m.item_id.as_str()).collect();
        assert_eq!(listed, vec![on_the_shelf.as_str()]);
        assert!(!listed.contains(&never_stocked.as_str()));
        assert!(!listed.contains(&back_to_zero.as_str()));
        assert!(
            !listed.contains(&oversold.as_str()),
            "negative stock is a counting problem"
        );
        assert_eq!(a.slow_mover_value_centavos, 2_000);
    }

    #[test]
    fn a_slow_mover_shows_when_it_really_last_sold_within_the_year() {
        let (db, admin) = admin_and_db();
        let jam = db.add_item("Imported jam", 25_000, 18_000);
        db.add_stock(&jam, 2);
        db.add_sale(
            sale(&admin, 25_000)
                .on_date("2026-03-05")
                .line(&jam, 1, 25_000, 18_000),
        );
        db.add_sale(
            sale(&admin, 25_000)
                .on_date("2026-06-20")
                .line(&jam, 1, 25_000, 18_000),
        );

        let never = db.add_item("Never sold", 1_000, 500);
        db.add_stock(&never, 1);
        // A voided sale is not a sale, so it must not count as "last sold".
        db.add_sale(
            sale(&admin, 1_000)
                .voided()
                .on_date("2026-09-01")
                .line(&never, 1, 1_000, 500),
        );

        let ancient = db.add_item("Sold once, long ago", 1_000, 500);
        db.add_stock(&ancient, 1);
        db.add_sale(
            sale(&admin, 1_000)
                .on_date("2023-01-01")
                .line(&ancient, 1, 1_000, 500),
        );

        let a = analytics_items_for(&db.conn, "2026-11-01", "2026-11-30").unwrap();
        assert_eq!(
            a.last_sold_since, "2025-11-30",
            "a year back from the end of the period"
        );

        let jam_row = a.slow_movers.iter().find(|m| m.item_id == jam).unwrap();
        assert_eq!(
            jam_row.last_sold_date.as_deref(),
            Some("2026-06-20"),
            "the latest sale"
        );
        let never_row = a.slow_movers.iter().find(|m| m.item_id == never).unwrap();
        assert_eq!(never_row.last_sold_date, None, "a void is not a sale");
        let ancient_row = a.slow_movers.iter().find(|m| m.item_id == ancient).unwrap();
        assert_eq!(
            ancient_row.last_sold_date, None,
            "not searched further back than a year"
        );
    }

    #[test]
    fn slow_mover_value_is_the_sum_of_the_rows_most_money_first() {
        let (db, _admin) = admin_and_db();
        let small = db.add_item("Small", 1_000, 500);
        db.add_stock(&small, 2); // P10 tied up
        let big = db.add_item("Big", 30_000, 20_000);
        db.add_stock(&big, 3); // P600 tied up

        let a = analytics_items_for(&db.conn, "2026-11-01", "2026-11-30").unwrap();
        assert_eq!(a.slow_movers.len(), 2);
        assert_eq!(
            a.slow_movers[0].item_id, big,
            "the one worth acting on comes first"
        );
        assert_eq!(
            a.slow_mover_value_centavos,
            a.slow_movers.iter().map(|m| m.value_centavos).sum::<i64>()
        );
        assert_eq!(a.slow_mover_value_centavos, 61_000);
    }

    // ---- People and PCs (AN-03) ---------------------------------------------

    #[test]
    fn cashier_figures_count_completed_sales_and_charge_voids_to_the_seller() {
        let (db, admin) = admin_and_db();
        let ana = db.add_user("ana", "Ana Cruz", "cashier");
        db.add_sale(sale(&ana, 10_000).on_date("2026-11-10"));
        db.add_sale(sale(&ana, 5_000).discount(1_000).on_date("2026-11-10"));
        db.add_sale(sale(&ana, 7_000).voided().on_date("2026-11-10"));
        db.add_sale(sale(&admin, 3_000).on_date("2026-11-10"));

        let p = analytics_people_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(p.cashiers.len(), 2);
        assert_eq!(p.cashiers[0].user_id, ana, "busiest first");

        let row = p.cashiers.iter().find(|c| c.user_id == ana).unwrap();
        assert_eq!(row.name, "Ana Cruz");
        assert!(row.active);
        assert_eq!(row.sales_centavos, 15_000, "the void is not in her takings");
        assert_eq!(row.sales_count, 2);
        assert_eq!(row.average_sale_centavos, 7_500);
        assert_eq!(row.discount_centavos, 1_000);
        assert_eq!(row.voided_count, 1);
        assert_eq!(row.voided_centavos, 7_000);

        let other = p.cashiers.iter().find(|c| c.user_id == admin).unwrap();
        assert_eq!(other.sales_centavos, 3_000);
        assert_eq!(other.voided_count, 0, "another person's void is not his");
        assert_eq!(other.voided_centavos, 0);
    }

    #[test]
    fn a_deactivated_cashier_still_shows_for_a_period_they_sold_in() {
        let (db, _admin) = admin_and_db();
        let ana = db.add_user("ana", "Ana Cruz", "cashier");
        db.add_sale(sale(&ana, 6_000).on_date("2026-11-10"));
        db.deactivate_user(&ana);

        let p = analytics_people_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        let row = p.cashiers.iter().find(|c| c.user_id == ana).unwrap();
        assert_eq!(
            row.name, "Ana Cruz",
            "staff are switched off, never deleted"
        );
        assert!(!row.active, "shown as no longer working here");
        assert_eq!(row.sales_centavos, 6_000);
    }

    /// The reconciliation that matters: a messy week of cash, GCash, discounts
    /// and a void, and the per-cashier table must still add up to the headline.
    #[test]
    fn per_cashier_sales_add_up_to_the_headline_summary() {
        let (db, admin) = admin_and_db();
        let ana = db.add_user("ana", "Ana Cruz", "cashier");
        let ben = db.add_user("ben", "Ben Santos", "cashier");
        db.add_sale(sale(&ana, 12_500).on_date("2026-11-09"));
        db.add_sale(sale(&ben, 7_250).gcash().on_date("2026-11-09"));
        db.add_sale(sale(&ana, 9_000).discount(1_000).on_date("2026-11-11"));
        db.add_sale(sale(&ben, 40_000).voided().on_date("2026-11-11"));
        db.add_sale(sale(&admin, 3_333).gcash().on_date("2026-11-14"));
        db.add_sale(sale(&ana, 15_000).on_date("2026-12-01")); // outside the period
        db.deactivate_user(&ben);

        let p = analytics_people_for(&db.conn, "2026-11-09", "2026-11-15").unwrap();
        let s = analytics_summary_for(&db.conn, "2026-11-09", "2026-11-15").unwrap();

        assert_eq!(s.current.sales_centavos, 32_083);
        assert_eq!(
            p.cashiers.iter().map(|c| c.sales_centavos).sum::<i64>(),
            s.current.sales_centavos,
            "every centavo belongs to exactly one cashier"
        );
        assert_eq!(
            p.cashiers.iter().map(|c| c.sales_count).sum::<i64>(),
            s.current.sales_count
        );
        assert_eq!(
            p.cashiers.iter().map(|c| c.discount_centavos).sum::<i64>(),
            s.current.discount_centavos
        );
        assert_eq!(
            p.cashiers.iter().map(|c| c.voided_count).sum::<i64>(),
            s.current.voided_count
        );
        assert_eq!(
            p.cashiers.iter().map(|c| c.voided_centavos).sum::<i64>(),
            s.current.voided_centavos
        );

        let ben_row = p.cashiers.iter().find(|c| c.user_id == ben).unwrap();
        assert_eq!(ben_row.sales_centavos, 7_250);
        assert_eq!(
            ben_row.voided_centavos, 40_000,
            "charged to whoever made the sale"
        );
        assert!(!ben_row.active);
    }

    #[test]
    fn devices_show_completed_sales_only_grouped_per_pc() {
        let (db, admin) = admin_and_db();
        db.conn
            .execute(
                "INSERT INTO devices (id, store_id, name, receipt_prefix,
                        next_receipt_seq, registered_at_utc)
                 VALUES ('pc-2', ?1, 'Counter 2', 'PC2', 1, '2026-01-01T00:00:00Z')",
                params![db.store_id],
            )
            .unwrap();
        db.add_sale(sale(&admin, 10_000).on_date("2026-11-10"));
        db.add_sale(sale(&admin, 4_000).on_date("2026-11-10"));
        // Two more rung up on the second PC, one of them later voided.
        let moved = db.add_sale(sale(&admin, 6_000).on_date("2026-11-10"));
        let scrapped = db.add_sale(sale(&admin, 50_000).voided().on_date("2026-11-10"));
        db.conn
            .execute(
                "UPDATE sales SET device_id = 'pc-2' WHERE id IN (?1, ?2)",
                params![moved, scrapped],
            )
            .unwrap();

        let p = analytics_people_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        let s = analytics_summary_for(&db.conn, "2026-11-10", "2026-11-10").unwrap();
        assert_eq!(p.devices.len(), 2);
        assert_eq!(p.devices[0].device_id, db.device_id, "busiest PC first");
        assert_eq!(p.devices[0].name, "Counter 1");
        assert_eq!(p.devices[0].sales_centavos, 14_000);
        assert_eq!(p.devices[0].sales_count, 2);

        let pc2 = p.devices.iter().find(|d| d.device_id == "pc-2").unwrap();
        assert_eq!(pc2.name, "Counter 2");
        assert_eq!(pc2.sales_centavos, 6_000, "the voided P500 is not takings");
        assert_eq!(pc2.sales_count, 1);

        assert_eq!(
            p.devices.iter().map(|d| d.sales_centavos).sum::<i64>(),
            s.current.sales_centavos,
            "the PCs together must make up the whole shop"
        );
    }

    // ---- Stock value and the run-out estimate (AN-04) -----------------------

    /// The window the command always passes: 30 days ending on the day it ran.
    /// Fixed here so a test never depends on what today happens to be.
    const WINDOW_FROM: &str = "2026-10-18";
    const WINDOW_TO: &str = "2026-11-16";

    /// Sell `each_day` pieces of one item on each of the given days, as
    /// completed cash sales. The money on the sale does not matter here; the
    /// rate is worked out from the line quantities.
    fn sold_on(db: &TestDb, cashier: &str, item: &str, each_day: i64, days: &[&str]) {
        for day in days {
            db.add_sale(
                sale(cashier, 1_000)
                    .on_date(day)
                    .line(item, each_day, 1_000, 500),
            );
        }
    }

    fn stock_window(db: &TestDb) -> AnalyticsStock {
        analytics_stock_for(&db.conn, WINDOW_FROM, WINDOW_TO).unwrap()
    }

    /// The same two edges as real dates, for calling `days_available` directly.
    fn window_dates() -> (NaiveDate, NaiveDate) {
        (
            NaiveDate::parse_from_str(WINDOW_FROM, "%Y-%m-%d").unwrap(),
            NaiveDate::parse_from_str(WINDOW_TO, "%Y-%m-%d").unwrap(),
        )
    }

    #[test]
    fn stock_value_is_stock_times_cost_for_what_is_really_on_the_shelf() {
        let (db, _admin) = admin_and_db();
        let rice = db.add_item("Rice 1kg", 6_000, 4_000);
        db.add_stock(&rice, 10); // P400 of rice
        let soap = db.add_item("Soap", 2_500, 1_000);
        db.add_stock(&soap, 3); // P30 of soap
        let oversold = db.add_item("Oversold", 4_000, 2_000);
        db.add_stock(&oversold, -4); // a counting hole, not minus P80 of stock
        let empty = db.add_item("Sold out", 4_000, 2_000); // never stocked, so zero

        let s = stock_window(&db);
        assert_eq!(s.window_from, WINDOW_FROM);
        assert_eq!(s.window_to, WINDOW_TO);
        assert_eq!(s.window_days, 30);
        assert_eq!(
            s.total_value_centavos, 43_000,
            "P400 + P30, and nothing else"
        );
        assert_eq!(s.items_counted, 2, "only the two with stock above zero");

        // The hole is reported, but it never takes money off the total.
        assert_eq!(s.negative.len(), 1);
        assert_eq!(s.negative[0].item_id, oversold);
        assert_eq!(
            s.negative[0].value_centavos, 0,
            "negative stock is worth nothing, not minus"
        );
        assert!(!s.running_out.iter().any(|r| r.item_id == empty));
    }

    #[test]
    fn items_in_stock_with_no_cost_are_counted_so_the_total_is_known_to_be_low() {
        let (db, _admin) = admin_and_db();
        let rice = db.add_item("Rice 1kg", 6_000, 4_000);
        db.add_stock(&rice, 2); // P80
        let freebie = db.add_item("Mystery box", 5_000, 0);
        db.add_stock(&freebie, 7); // worth something, counted as nothing
        let also_free = db.add_item("Giveaway mug", 1_000, 0);
        db.add_stock(&also_free, 1);
        let no_cost_no_stock = db.add_item("No cost, none left", 1_000, 0); // not in stock

        let s = stock_window(&db);
        assert_eq!(
            s.total_value_centavos, 8_000,
            "the two free-looking items add nothing"
        );
        assert_eq!(s.items_counted, 3);
        assert_eq!(
            s.no_cost_count, 2,
            "only the ones actually sitting on the shelf"
        );
        assert!(!s.running_out.iter().any(|r| r.item_id == no_cost_no_stock));
    }

    /// A day before the window opens. An item stocked then is a long-standing
    /// shelf item, so the rate is worked out over the whole window.
    const BEFORE_WINDOW: &str = "2026-09-01";

    /// The easiest thing in this whole feature to get wrong: the rate is pieces
    /// over the whole 30-day window, not over the days the item happened to
    /// sell on. 30 pieces across three busy days is one a day, not ten.
    #[test]
    fn the_selling_rate_is_spread_over_the_whole_window_not_the_days_it_sold() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        // On the shelf since long before the window, so every day of the
        // window is a day it could have sold on.
        db.add_stock_on(&coke, 100, BEFORE_WINDOW);
        sold_on(
            &db,
            &admin,
            &coke,
            10,
            &["2026-10-20", "2026-11-03", "2026-11-14"],
        );

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == coke).unwrap();
        assert_eq!(row.sold_in_window, 30);
        assert_eq!(row.selling_days, 3);
        assert_eq!(
            row.rate_days, 30,
            "the whole window, not the three selling days"
        );
        assert_eq!(
            row.per_day_x100, 100,
            "1.0 a day over 30 days, not 10 a day"
        );
        assert_eq!(row.days_left, Some(100), "100 in stock at one a day");
    }

    /// The backlog's own acceptance example: 10 a day, 30 in stock, about three
    /// days left.
    #[test]
    fn thirty_in_stock_selling_ten_a_day_has_about_three_days_left() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        db.add_stock(&coke, 30);
        // Ten a day, every day of the window.
        let mut day = NaiveDate::parse_from_str(WINDOW_FROM, "%Y-%m-%d").unwrap();
        let last = NaiveDate::parse_from_str(WINDOW_TO, "%Y-%m-%d").unwrap();
        while day <= last {
            sold_on(&db, &admin, &coke, 10, &[&ymd(day)]);
            day = day.succ_opt().unwrap();
        }

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == coke).unwrap();
        assert_eq!(row.sold_in_window, 300);
        assert_eq!(row.selling_days, 30);
        assert_eq!(row.per_day_x100, 1_000, "ten a day");
        assert_eq!(row.days_left, Some(3), "30 in stock at ten a day");

        // And the same sum on its own, which is the line the screen reads.
        assert_eq!(days_left(30, 1_000, 30), Some(3));
    }

    #[test]
    fn days_left_rounds_down_so_the_warning_comes_early_not_late() {
        // 2.9 days of stock is reported as 2, never 3.
        assert_eq!(days_left(29, 1_000, 30), Some(2));
        // 3.33 days is reported as 3.
        assert_eq!(days_left(10, 300, 5), Some(3));
        // Less than a day's worth is zero, not one.
        assert_eq!(days_left(9, 1_000, 30), Some(0));
    }

    #[test]
    fn an_item_that_sold_on_fewer_than_three_days_gets_no_estimate() {
        let (db, admin) = admin_and_db();
        let jam = db.add_item("Imported jam", 25_000, 18_000);
        db.add_stock(&jam, 20);
        // One busy Saturday and one busy Sunday is not a pattern.
        sold_on(&db, &admin, &jam, 10, &["2026-11-07", "2026-11-08"]);

        let s = stock_window(&db);
        assert!(
            !s.running_out.iter().any(|r| r.item_id == jam),
            "two selling days is too little history to predict from"
        );
        assert_eq!(MIN_SELLING_DAYS, 3);
        assert_eq!(days_left(20, 66, 2), None);
        // The stock itself is still counted and valued.
        assert_eq!(s.total_value_centavos, 360_000);
        assert_eq!(s.items_counted, 1);
    }

    #[test]
    fn a_new_item_that_has_never_sold_never_gets_a_number() {
        let (db, _admin) = admin_and_db();
        let fresh = db.add_item("New biscuits", 1_000, 600);
        db.add_stock(&fresh, 24);

        let s = stock_window(&db);
        assert!(
            s.running_out.is_empty(),
            "nothing sold, so nothing can be predicted"
        );
        assert!(s.negative.is_empty());
        assert_eq!(s.total_value_centavos, 14_400);
        assert_eq!(s.items_counted, 1);
        assert!(!s.running_out.iter().any(|r| r.item_id == fresh));
        assert_eq!(days_left(24, 0, 0), None);
    }

    #[test]
    fn an_item_already_at_zero_that_sells_well_shows_zero_days_left() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        db.add_stock(&coke, 30);
        db.add_stock(&coke, -30); // every last one gone
        sold_on(
            &db,
            &admin,
            &coke,
            10,
            &["2026-10-25", "2026-11-05", "2026-11-15"],
        );

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == coke).unwrap();
        assert_eq!(row.stock, 0);
        assert_eq!(
            row.days_left,
            Some(0),
            "it is out right now: the most urgent row"
        );
        assert_eq!(s.running_out[0].item_id, coke, "and it sorts to the top");
        assert!(s.negative.is_empty(), "zero is not negative");
        assert_eq!(s.items_counted, 0, "nothing on the shelf to value");
    }

    #[test]
    fn running_out_is_sorted_soonest_first_and_the_faster_seller_breaks_a_tie() {
        let (db, admin) = admin_and_db();
        let three_days = ["2026-10-20", "2026-11-01", "2026-11-10"];

        // All three have been on the shelf since before the window, so all
        // three rates are spread over the same 30 days.
        // 60 in stock at one a day: 60 days away.
        let plenty = db.add_item("Plenty left", 2_000, 1_000);
        db.add_stock_on(&plenty, 60, BEFORE_WINDOW);
        sold_on(&db, &admin, &plenty, 10, &three_days);

        // 30 in stock at ten a day: 3 days.
        let fast = db.add_item("Fast seller", 2_000, 1_000);
        db.add_stock_on(&fast, 30, BEFORE_WINDOW);
        sold_on(&db, &admin, &fast, 100, &three_days);

        // 15 in stock at five a day: also 3 days, but it matters less.
        let slower = db.add_item("Slower seller", 2_000, 1_000);
        db.add_stock_on(&slower, 15, BEFORE_WINDOW);
        sold_on(&db, &admin, &slower, 50, &three_days);

        let s = stock_window(&db);
        let order: Vec<&str> = s.running_out.iter().map(|r| r.item_id.as_str()).collect();
        assert_eq!(order, vec![fast.as_str(), slower.as_str(), plenty.as_str()]);
        assert_eq!(s.running_out[0].days_left, Some(3));
        assert_eq!(s.running_out[1].days_left, Some(3));
        assert_eq!(
            s.running_out[0].per_day_x100, 1_000,
            "the faster seller first on a tie"
        );
        assert_eq!(s.running_out[1].per_day_x100, 500);
        assert_eq!(s.running_out[2].days_left, Some(60));
    }

    #[test]
    fn negative_stock_is_listed_worst_first_and_never_in_running_out() {
        let (db, admin) = admin_and_db();
        let three_days = ["2026-10-22", "2026-11-02", "2026-11-12"];

        let small_hole = db.add_item("Small hole", 4_000, 2_000);
        db.add_stock(&small_hole, -2);
        sold_on(&db, &admin, &small_hole, 10, &three_days);

        let big_hole = db.add_item("Big hole", 4_000, 2_000);
        db.add_stock(&big_hole, -7);
        sold_on(&db, &admin, &big_hole, 10, &three_days);

        let fine = db.add_item("On the shelf", 4_000, 2_000);
        db.add_stock(&fine, 30);
        sold_on(&db, &admin, &fine, 10, &three_days);

        let s = stock_window(&db);
        let holes: Vec<&str> = s.negative.iter().map(|r| r.item_id.as_str()).collect();
        assert_eq!(
            holes,
            vec![big_hole.as_str(), small_hole.as_str()],
            "worst hole first"
        );
        assert_eq!(s.negative[0].stock, -7);
        assert_eq!(s.negative[1].stock, -2);
        for row in &s.negative {
            assert_eq!(row.days_left, None, "a count is needed, not a prediction");
        }

        let listed: Vec<&str> = s.running_out.iter().map(|r| r.item_id.as_str()).collect();
        assert_eq!(
            listed,
            vec![fine.as_str()],
            "only the real shelf stock can run out"
        );
        assert_eq!(
            s.total_value_centavos, 60_000,
            "the two holes take nothing off it"
        );
        assert_eq!(s.items_counted, 1);
        assert_eq!(days_left(-2, 100, 3), None);
    }

    #[test]
    fn sales_outside_the_window_do_not_change_the_rate() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        db.add_stock(&coke, 90);
        // Three sales inside, including both edge days, which must count.
        sold_on(
            &db,
            &admin,
            &coke,
            10,
            &[WINDOW_FROM, "2026-11-01", WINDOW_TO],
        );
        // A huge day just before the window and another just after it.
        sold_on(&db, &admin, &coke, 900, &["2026-10-17", "2026-11-17"]);

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == coke).unwrap();
        assert_eq!(row.sold_in_window, 30, "only what sold inside the 30 days");
        assert_eq!(row.selling_days, 3);
        assert_eq!(row.per_day_x100, 100);
        assert_eq!(row.days_left, Some(90));
    }

    #[test]
    fn voided_sales_count_towards_neither_the_rate_nor_the_selling_days() {
        let (db, admin) = admin_and_db();
        let coke = db.add_item("Coke", 2_000, 1_200);
        db.add_stock_on(&coke, 40, BEFORE_WINDOW); // a long-standing shelf item
        sold_on(
            &db,
            &admin,
            &coke,
            10,
            &["2026-10-20", "2026-11-04", "2026-11-13"],
        );
        // Three big sales on three other days, all later voided.
        for day in ["2026-10-21", "2026-11-05", "2026-11-14"] {
            db.add_sale(
                sale(&admin, 1_000)
                    .voided()
                    .on_date(day)
                    .line(&coke, 500, 2_000, 1_200),
            );
        }

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == coke).unwrap();
        assert_eq!(row.sold_in_window, 30, "a voided sale is not a sale");
        assert_eq!(row.selling_days, 3, "and its day is not a selling day");
        assert_eq!(row.per_day_x100, 100);
        assert_eq!(row.days_left, Some(40));
    }

    #[test]
    fn an_archived_item_is_left_out_of_the_value_and_of_both_lists() {
        let (db, admin) = admin_and_db();
        let three_days = ["2026-10-23", "2026-11-03", "2026-11-13"];

        let gone = db.add_item("Discontinued syrup", 5_000, 3_000);
        db.add_stock(&gone, 5); // P150 that is not for sale any more
        sold_on(&db, &admin, &gone, 10, &three_days);
        db.archive_item(&gone);

        let gone_negative = db.add_item("Archived and oversold", 5_000, 3_000);
        db.add_stock(&gone_negative, -6);
        db.archive_item(&gone_negative);

        let live = db.add_item("New biscuits", 1_000, 600);
        db.add_stock(&live, 2); // P12
        sold_on(&db, &admin, &live, 10, &three_days);

        let s = stock_window(&db);
        assert_eq!(
            s.total_value_centavos, 1_200,
            "only the item still for sale"
        );
        assert_eq!(s.items_counted, 1);
        let running: Vec<&str> = s.running_out.iter().map(|r| r.item_id.as_str()).collect();
        assert_eq!(running, vec![live.as_str()]);
        assert!(
            s.negative.is_empty(),
            "an archived item is not a stock hole to go and count"
        );
        assert!(!running.contains(&gone.as_str()));
        assert!(!running.contains(&gone_negative.as_str()));
    }

    // ---- How long the item has actually been available ----------------------
    //
    // The rate divides by the days the item could have been sold on, not always
    // by 30. Dividing a week-old item's sales by a month says it will last six
    // times longer than it will, and too long is the dangerous direction for a
    // reorder warning.

    /// The review's own example: it arrived 5 days before the window ends and
    /// has sold 10 a day since. The rate must say 10 a day, not 1.66.
    #[test]
    fn a_new_item_is_rated_over_the_days_since_it_arrived_not_the_whole_window() {
        let (db, admin) = admin_and_db();
        let energy = db.add_item("Energy drink", 5_000, 3_000);
        // 12 Nov to 16 Nov inclusive is five days.
        db.add_stock_on(&energy, 100, "2026-11-12");
        sold_on(
            &db,
            &admin,
            &energy,
            10,
            &[
                "2026-11-12",
                "2026-11-13",
                "2026-11-14",
                "2026-11-15",
                "2026-11-16",
            ],
        );

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == energy).unwrap();
        assert_eq!(row.sold_in_window, 50);
        assert_eq!(row.selling_days, 5);
        assert_eq!(
            row.rate_days, 5,
            "the five days it has been in the shop, not 30"
        );
        assert_eq!(
            row.per_day_x100, 1_000,
            "ten a day, which is what it really sells"
        );
        assert_eq!(row.days_left, Some(10), "100 in stock at ten a day");

        // What the old rule did, and why it was dangerous: 50 pieces spread
        // over the whole 30 days reads as 1.66 a day, and 100 in stock then
        // looks like two months of cover instead of ten days.
        assert_eq!(days_left(100, 50 * 100 / 30, 5), Some(60));
    }

    #[test]
    fn an_item_stocked_before_the_window_is_rated_over_the_whole_window() {
        let (db, admin) = admin_and_db();
        let late_sales = ["2026-11-12", "2026-11-14", "2026-11-16"];

        let old_timer = db.add_item("Rice 1kg", 6_000, 4_000);
        db.add_stock_on(&old_timer, 60, BEFORE_WINDOW);
        // Restocked in the middle of the window. It is the FIRST movement that
        // says how long the shop has had the item; a delivery since then does
        // not make it a new product.
        db.add_stock_on(&old_timer, 30, "2026-11-14");
        sold_on(&db, &admin, &old_timer, 10, &late_sales);

        // Arriving on the very first day of the window is still the whole
        // window: it was there for all of it.
        let day_one = db.add_item("Soap", 2_500, 1_000);
        db.add_stock_on(&day_one, 90, WINDOW_FROM);
        sold_on(&db, &admin, &day_one, 10, &late_sales);

        let s = stock_window(&db);
        for id in [&old_timer, &day_one] {
            let row = s.running_out.iter().find(|r| &r.item_id == id).unwrap();
            assert_eq!(
                row.rate_days, s.window_days,
                "{}: the whole window",
                row.name
            );
            assert_eq!(row.rate_days, 30);
            assert_eq!(
                row.per_day_x100, 100,
                "{}: 30 pieces over 30 days",
                row.name
            );
            assert_eq!(row.days_left, Some(90));
        }
    }

    /// Sold but never stocked: the movements went astray, or a sale arrived
    /// from another PC before the delivery was ever written down. The only
    /// thing the shop knows is the day it first sold one.
    #[test]
    fn an_item_with_no_stock_movement_is_rated_from_its_first_sale() {
        let (db, admin) = admin_and_db();
        let orphan = db.add_item("Found at the back", 3_000, 1_500);
        sold_on(
            &db,
            &admin,
            &orphan,
            10,
            &["2026-11-07", "2026-11-10", "2026-11-14"],
        );

        let s = stock_window(&db);
        let row = s.running_out.iter().find(|r| r.item_id == orphan).unwrap();
        assert_eq!(row.stock, 0, "no movements at all, so nothing on the shelf");
        assert_eq!(row.sold_in_window, 30);
        assert_eq!(row.rate_days, 10, "7 Nov to 16 Nov inclusive");
        assert_eq!(row.per_day_x100, 300, "three a day over those ten days");
        assert_eq!(row.days_left, Some(0), "it is out right now");
    }

    #[test]
    fn an_item_with_neither_a_movement_nor_a_sale_gets_no_estimate() {
        let (db, _admin) = admin_and_db();
        // Typed into Inventory and nothing else has ever happened to it.
        let listed_only = db.add_item("Typed in, never delivered", 3_000, 1_500);

        let s = stock_window(&db);
        assert!(!s.running_out.iter().any(|r| r.item_id == listed_only));
        assert!(
            s.running_out.is_empty(),
            "nothing is known, so nothing is promised"
        );
        assert!(
            s.negative.is_empty(),
            "zero stock is not a hole to go and count"
        );
        assert_eq!(s.items_counted, 0);

        // Nothing known either way falls back to the whole window, which is a
        // divisor, never zero.
        let (from, to) = window_dates();
        assert_eq!(days_available(30, from, to, None, None), 30);
    }

    /// A PC with a badly set clock can stamp a delivery in the future. The
    /// divisor still has to be at least one day: dividing by zero here would
    /// take the whole Analytics screen down.
    #[test]
    fn a_movement_dated_after_the_window_still_divides_by_at_least_one_day() {
        let (db, _admin) = admin_and_db();
        let (from, to) = window_dates();

        let future = "2026-12-25".to_string();
        assert_eq!(days_available(30, from, to, Some(&future), None), 1);
        // The last day of the window is one day, not zero.
        let last_day = WINDOW_TO.to_string();
        assert_eq!(days_available(30, from, to, Some(&last_day), None), 1);
        // And the day before it is two.
        let day_before = "2026-11-15".to_string();
        assert_eq!(days_available(30, from, to, Some(&day_before), None), 2);

        // Through the engine too. The figure is read off the negative list,
        // which keeps every item whatever its estimate, so the divisor this
        // item was given is visible.
        let skewed = db.add_item("Clock-skewed delivery", 4_000, 2_000);
        db.add_stock_on(&skewed, -3, "2026-12-25");

        let s = stock_window(&db);
        let row = s.negative.iter().find(|r| r.item_id == skewed).unwrap();
        assert!(row.rate_days >= 1, "never zero");
        assert_eq!(row.rate_days, 1, "clamped to a single day");
        assert_eq!(row.per_day_x100, 0, "sold nothing: 0 a day, not a crash");
    }

    /// The two dates are deliberately combined by taking the EARLIER one. The
    /// stock date is UTC and the sale date is the shop's own day, so a few
    /// hours of timezone skew can then only make the window very slightly
    /// longer — never shorter, which would overstate the rate.
    #[test]
    fn the_rate_window_starts_from_whichever_came_first_the_stock_or_the_sale() {
        let (db, admin) = admin_and_db();

        // Stocked long ago, only started selling this week. The stock date is
        // the earlier one, so the whole window counts.
        let slow_starter = db.add_item("Slow starter", 2_000, 1_000);
        db.add_stock_on(&slow_starter, 90, BEFORE_WINDOW);
        sold_on(
            &db,
            &admin,
            &slow_starter,
            10,
            &["2026-11-12", "2026-11-14", "2026-11-16"],
        );

        // The other way round: the movement was only written this week, but the
        // sales show it was already selling in October. Now the sale is the
        // earlier one, so that is where its days start.
        let sold_before_recorded = db.add_item("Sold before recorded", 2_000, 1_000);
        db.add_stock_on(&sold_before_recorded, 90, "2026-11-12");
        sold_on(
            &db,
            &admin,
            &sold_before_recorded,
            10,
            &["2026-10-20", "2026-11-03", "2026-11-14"],
        );

        let s = stock_window(&db);
        let slow = s
            .running_out
            .iter()
            .find(|r| r.item_id == slow_starter)
            .unwrap();
        assert_eq!(
            slow.rate_days, 30,
            "the old stock date beats the recent first sale"
        );
        assert_eq!(slow.per_day_x100, 100);
        assert_eq!(slow.days_left, Some(90));

        let early = s
            .running_out
            .iter()
            .find(|r| r.item_id == sold_before_recorded)
            .unwrap();
        assert_eq!(
            early.rate_days, 28,
            "20 Oct to 16 Nov: the first sale beats the movement"
        );
        assert_eq!(
            early.per_day_x100, 107,
            "30 pieces over 28 days, rounded down"
        );

        // Taking the LATER date instead would read the slow starter's same 30
        // pieces as 6 a day and cut its cover from 90 days to 15.
        assert_eq!(30 * 100 / 5, 600);
        assert_eq!(days_left(90, 600, 3), Some(15));
    }

    // ---- Saving the figures as a spreadsheet (AN-12) ------------------------
    //
    // `build_csv` is pure: four report structures in, the whole file's text and
    // a row count out. So these tests build the structures from a real
    // in-memory shop, then read the finished text back the way a spreadsheet
    // would — by parsing it — rather than matching it against a copy of itself.

    const T_SUMMARY: &str = "Summary";
    const T_DAY: &str = "Day by day";
    const T_HOUR: &str = "Hour by hour";
    const T_ITEMS: &str = "Items sold (before any whole-sale discount)";
    const T_CATEGORIES: &str = "Categories";
    const T_SLOW: &str = "In stock but nothing sold in this period";
    const T_CASHIERS: &str = "Per cashier (voided sales are NOT part of their sales)";
    const T_PCS: &str = "Per PC";

    /// How many label-and-figure rows the Summary block always writes: eight
    /// money figures and three counts.
    const SUMMARY_FIGURE_ROWS: usize = 11;

    /// The file, the row count it reported, and the four structures it was
    /// built from — so a test can compare the text with the figures the screen
    /// was given from the very same queries.
    struct Report {
        summary: AnalyticsSummary,
        time: AnalyticsTime,
        items: AnalyticsItems,
        people: AnalyticsPeople,
        csv: String,
        rows: i64,
    }

    fn report(db: &TestDb, start_date: &str, end_date: &str) -> Report {
        let summary = analytics_summary_for(&db.conn, start_date, end_date).unwrap();
        let time = analytics_time_for(&db.conn, start_date, end_date).unwrap();
        let items = analytics_items_for(&db.conn, start_date, end_date).unwrap();
        let people = analytics_people_for(&db.conn, start_date, end_date).unwrap();
        let (csv, rows) = build_csv("Test Store", &summary, &time, &items, &people);
        Report {
            summary,
            time,
            items,
            people,
            csv,
            rows,
        }
    }

    /// A very small CSV reader, so the file is checked the way Excel reads it
    /// instead of the way it was written. Splits on commas and line breaks that
    /// are OUTSIDE quotes, and turns a doubled quote back into one quote.
    /// Deliberately hand-written: the project takes on no dependency for this.
    fn parse_csv(text: &str) -> Vec<Vec<String>> {
        let mut records: Vec<Vec<String>> = Vec::new();
        let mut record: Vec<String> = Vec::new();
        let mut field = String::new();
        let mut quoted = false;
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            if quoted {
                match ch {
                    '"' if chars.peek() == Some(&'"') => {
                        chars.next();
                        field.push('"');
                    }
                    '"' => quoted = false,
                    _ => field.push(ch),
                }
                continue;
            }
            match ch {
                '"' => quoted = true,
                ',' => record.push(std::mem::take(&mut field)),
                '\r' | '\n' => {
                    if ch == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                _ => field.push(ch),
            }
        }
        if !field.is_empty() || !record.is_empty() {
            record.push(field);
            records.push(record);
        }
        records
    }

    /// One block of the file: the column headings, then its rows. A block runs
    /// from its title line to the blank line that starts the next one.
    fn block<'a>(records: &'a [Vec<String>], title: &str) -> &'a [Vec<String>] {
        let start = records
            .iter()
            .position(|r| r[0] == title)
            .unwrap_or_else(|| panic!("the file has no \"{title}\" block"));
        let rest = &records[start + 1..];
        let end = rest
            .iter()
            .position(|r| r.len() == 1 && r[0].is_empty())
            .unwrap_or(rest.len());
        &rest[..end]
    }

    /// Figure rows in one block: everything under the headings, minus a
    /// warning line, which is a sentence and not a figure.
    fn figure_rows(records: &[Vec<String>], title: &str) -> usize {
        block(records, title)[1..]
            .iter()
            .filter(|r| !r[0].starts_with("Warning:"))
            .count()
    }

    /// The Summary block as label -> figure, for the period asked for.
    fn summary_cells(records: &[Vec<String>]) -> HashMap<String, String> {
        block(records, T_SUMMARY)[1..]
            .iter()
            .filter(|r| r.len() >= 2)
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect()
    }

    /// Every block the file must contain, in the order it must contain them.
    /// A single day is shown hour by hour, anything longer day by day.
    fn blocks_in_order(time: &AnalyticsTime) -> Vec<&'static str> {
        vec![
            T_SUMMARY,
            if time.granularity == "hour" {
                T_HOUR
            } else {
                T_DAY
            },
            T_ITEMS,
            T_CATEGORIES,
            T_SLOW,
            T_CASHIERS,
            T_PCS,
        ]
    }

    fn assert_titles_in_order(records: &[Vec<String>], titles: &[&str]) {
        let mut previous = 0usize;
        for title in titles {
            let at = records
                .iter()
                .position(|r| r[0] == *title)
                .unwrap_or_else(|| panic!("the file has no \"{title}\" block"));
            assert!(
                at > previous,
                "\"{title}\" is in the wrong place in the file"
            );
            previous = at;
        }
    }

    /// `^-?\d+\.\d{2}$`, written out by hand because there is no regex crate
    /// here. "1234.50" and "-12.00" pass; "P1,234.50", "1234.5" and "1 234.50"
    /// do not.
    fn looks_like_money(cell: &str) -> bool {
        let body = cell.strip_prefix('-').unwrap_or(cell);
        let Some((whole, centavos)) = body.split_once('.') else {
            return false;
        };
        !whole.is_empty()
            && whole.chars().all(|c| c.is_ascii_digit())
            && centavos.len() == 2
            && centavos.chars().all(|c| c.is_ascii_digit())
    }

    /// Column headings that hold money. Driven off the headings rather than
    /// off column numbers, so a new money column is covered automatically.
    const MONEY_HEADINGS: [&str; 7] = [
        "Sales",
        "Cost",
        "Profit",
        "Value at cost",
        "Average sale",
        "Discounts given",
        "Value of those",
    ];

    /// Check every cell under every money heading of every listed block.
    /// Returns how many cells were checked, so a test can prove it checked some.
    fn check_money_columns(records: &[Vec<String>], titles: &[&str]) -> usize {
        let mut checked = 0;
        for title in titles {
            let rows = block(records, title);
            let headings = rows[0].clone();
            for (col, heading) in headings.iter().enumerate() {
                if !MONEY_HEADINGS.contains(&heading.as_str()) {
                    continue;
                }
                for row in &rows[1..] {
                    let cell = &row[col];
                    assert!(
                        looks_like_money(cell),
                        "\"{title}\" column \"{heading}\" holds {cell:?}, \
                         which a spreadsheet cannot add up"
                    );
                    checked += 1;
                }
            }
        }
        checked
    }

    /// A week with everything the file has to cope with: two cashiers, cash and
    /// GCash, a discount, a voided sale, an item sold below cost, an item with
    /// no cost entered, and stock on the shelf that never moved.
    fn busy_week(db: &TestDb) -> (String, String) {
        let ana = db.add_user("ana", "Ana Cruz", "cashier");
        let ben = db.add_user("ben", "Ben Santos", "cashier");

        let rice = db.add_item("Rice 1kg", 6_000, 4_000);
        db.set_category(&rice, "Grocery");
        db.add_stock(&rice, 100);
        let mug = db.add_item("Clearance mug", 1_000, 1_500); // sold below cost
        db.set_category(&mug, "Homeware");
        db.add_stock(&mug, 20);
        let mystery = db.add_item("Mystery box", 5_000, 0); // no cost entered
        db.add_stock(&mystery, 10);
        let dusty = db.add_item("Dusty tin", 2_500, 2_000); // never sells
        db.set_category(&dusty, "Grocery");
        db.add_stock(&dusty, 7);

        db.add_sale(
            sale(&ana, 12_000)
                .on_date("2026-11-09")
                .line(&rice, 2, 6_000, 4_000),
        );
        db.add_sale(
            sale(&ben, 4_000)
                .gcash()
                .on_date("2026-11-10")
                .line(&mug, 4, 1_000, 1_500),
        );
        db.add_sale(
            sale(&ana, 4_500)
                .discount(500)
                .on_date("2026-11-11")
                .line(&mystery, 1, 5_000, 0),
        );
        db.add_sale(
            sale(&ben, 7_000)
                .voided()
                .on_date("2026-11-11")
                .line(&rice, 1, 6_000, 4_000),
        );
        (ana, ben)
    }

    #[test]
    fn pesos_writes_a_plain_number_a_spreadsheet_can_add_up() {
        assert_eq!(pesos(123_450), "1234.50");
        assert_eq!(pesos(0), "0.00");
        assert_eq!(pesos(-1_200), "-12.00");
        assert_eq!(pesos(5), "0.05");
        assert_eq!(pesos(-5), "-0.05");
        assert_eq!(pesos(100), "1.00");
        assert_eq!(pesos(99), "0.99");
        // Over a million pesos, which is where a thousands separator would show.
        assert_eq!(pesos(123_456_789), "1234567.89");

        for centavos in [
            0,
            5,
            99,
            100,
            1_200,
            -1_200,
            123_450,
            123_456_789,
            -98_765_432,
        ] {
            let written = pesos(centavos);
            assert!(!written.contains('\u{20B1}'), "{written} has a peso sign");
            assert!(!written.contains('P'), "{written} has a peso sign");
            assert!(
                !written.contains(','),
                "{written} has a thousands separator"
            );
            assert!(!written.contains(' '), "{written} has a space in it");
            assert!(
                looks_like_money(&written),
                "{written} is not a plain number"
            );
        }
    }

    /// The check that would catch someone later formatting a figure for looks:
    /// every money cell anywhere in the file has to parse as a number.
    #[test]
    fn every_money_cell_in_the_file_is_a_plain_number() {
        let (db, admin) = admin_and_db();
        busy_week(&db);
        // One sale over a thousand pesos, so the file really contains a figure
        // long enough for a thousands separator to show up in it.
        let sack = db.add_item("Sack of rice 25kg", 250_000, 200_000);
        db.add_sale(
            sale(&admin, 250_000)
                .on_date("2026-11-12")
                .line(&sack, 1, 250_000, 200_000),
        );

        let r = report(&db, "2026-11-09", "2026-11-15");
        let records = parse_csv(&r.csv);

        let checked = check_money_columns(
            &records,
            &[T_DAY, T_ITEMS, T_CATEGORIES, T_SLOW, T_CASHIERS, T_PCS],
        );
        assert!(
            checked >= 20,
            "only {checked} money cells were checked; the test is not looking"
        );

        // The Summary block is label-and-figure, not a table, so it is walked
        // by label: the eight money figures must parse as money and the three
        // counts as whole numbers.
        let money_labels = [
            "Total sales",
            "Cash",
            "GCash",
            "Cost of what was sold",
            "Profit",
            "Discounts given",
            "Average per sale",
            "Value of voided sales",
        ];
        let count_labels = ["Number of sales", "Items sold", "Number of voided sales"];
        for row in &block(&records, T_SUMMARY)[1..] {
            if row[0].starts_with("Warning:") {
                continue;
            }
            if money_labels.contains(&row[0].as_str()) {
                for cell in &row[1..] {
                    assert!(
                        looks_like_money(cell),
                        "Summary \"{}\" holds {cell:?}",
                        row[0]
                    );
                }
            } else {
                assert!(
                    count_labels.contains(&row[0].as_str()),
                    "unknown Summary row {:?}",
                    row[0]
                );
                for cell in &row[1..] {
                    assert!(
                        cell.parse::<i64>().is_ok(),
                        "Summary \"{}\" holds {cell:?}",
                        row[0]
                    );
                }
            }
        }

        // The mug sold below cost, so a negative figure is in there too and is
        // covered by the same rule.
        assert!(
            records
                .iter()
                .flatten()
                .any(|c| c.starts_with('-') && looks_like_money(c)),
            "the item sold below cost should show a negative profit"
        );
        // And a figure in the thousands, which is where a separator would creep in.
        assert!(
            records
                .iter()
                .flatten()
                .any(|c| looks_like_money(c) && c.find('.') == Some(4)),
            "the file needs a figure over a thousand pesos for this test to mean anything"
        );
    }

    #[test]
    fn an_item_name_with_a_comma_and_quotes_survives_the_file() {
        let (db, admin) = admin_and_db();
        let awkward = "Chips \"Large\", 2-pack";
        assert_eq!(csv_field(awkward), "\"Chips \"\"Large\"\", 2-pack\"");
        assert_eq!(
            csv_field("Rice 1kg"),
            "Rice 1kg",
            "a plain name is left alone"
        );

        let item = db.add_item(awkward, 2_500, 1_000);
        db.add_sale(
            sale(&admin, 5_000)
                .on_date("2026-11-10")
                .line(&item, 2, 2_500, 1_000),
        );

        let r = report(&db, "2026-11-10", "2026-11-10");
        assert!(
            r.csv.contains("\"Chips \"\"Large\"\", 2-pack\""),
            "the name is not wrapped and escaped the way a spreadsheet expects"
        );

        let records = parse_csv(&r.csv);
        let rows = block(&records, T_ITEMS);
        assert_eq!(rows[0].len(), 6, "the Items block has six columns");
        let row = rows[1..]
            .iter()
            .find(|row| row[0] == awkward)
            .expect("the item is not in the file under its own name");
        assert_eq!(
            row.len(),
            6,
            "the comma in the name must not become an extra column"
        );
        assert_eq!(row[2], "2");
        assert_eq!(row[3], pesos(5_000));
    }

    /// The ticket's promise that the file's totals match the screen's.
    #[test]
    fn the_summary_in_the_file_matches_the_figures_the_screen_gets() {
        let (db, _admin) = admin_and_db();
        busy_week(&db);

        let r = report(&db, "2026-11-09", "2026-11-15");
        let records = parse_csv(&r.csv);
        let cells = summary_cells(&records);
        let c = &r.summary.current;

        assert_eq!(cells["Total sales"], pesos(c.sales_centavos));
        assert_eq!(cells["Profit"], pesos(c.profit_centavos));
        assert_eq!(cells["Discounts given"], pesos(c.discount_centavos));
        assert_eq!(cells["Number of sales"], c.sales_count.to_string());
        assert_eq!(cells["Items sold"], c.items_sold.to_string());
        assert_eq!(cells["Cash"], pesos(c.cash_centavos));
        assert_eq!(cells["GCash"], pesos(c.gcash_centavos));
        assert_eq!(cells["Cost of what was sold"], pesos(c.cost_centavos));
        assert_eq!(cells["Average per sale"], pesos(c.average_sale_centavos));
        assert_eq!(cells["Value of voided sales"], pesos(c.voided_centavos));
        assert_eq!(cells["Number of voided sales"], c.voided_count.to_string());

        // The figures as such, so a mistake in the fixture cannot make the
        // comparison above true on both sides for the wrong reason.
        assert_eq!(c.sales_centavos, 20_500);
        assert_eq!(cells["Total sales"], "205.00");
        assert_eq!(cells["Number of sales"], "3");
        assert_eq!(cells["Items sold"], "7");
        assert_eq!(cells["Number of voided sales"], "1");

        // The second column is the period before: same figures, same format.
        let previous: HashMap<String, String> = block(&records, T_SUMMARY)[1..]
            .iter()
            .filter(|row| row.len() >= 3)
            .map(|row| (row[0].clone(), row[2].clone()))
            .collect();
        assert_eq!(
            previous["Total sales"],
            pesos(r.summary.previous.sales_centavos)
        );
        assert_eq!(
            previous["Number of sales"],
            r.summary.previous.sales_count.to_string()
        );

        // And the day-by-day block adds up to the same money as the headline.
        let day_rows = block(&records, T_DAY);
        let charted: i64 = day_rows[1..]
            .iter()
            .map(|row| row[1].replace('.', "").parse::<i64>().unwrap())
            .sum();
        assert_eq!(
            charted, c.sales_centavos,
            "the chart block must match the headline"
        );
    }

    #[test]
    fn every_block_is_in_the_file_in_order_day_by_day_for_a_span_of_days() {
        let (db, _admin) = admin_and_db();
        busy_week(&db);

        let r = report(&db, "2026-11-09", "2026-11-15");
        let records = parse_csv(&r.csv);
        assert_eq!(r.time.granularity, "day");
        assert_titles_in_order(&records, &blocks_in_order(&r.time));
        assert!(
            !r.csv.contains(T_HOUR),
            "a span of days is not shown hour by hour"
        );

        // The file starts by saying whose figures these are, for which days,
        // and that the amounts are plain pesos.
        assert!(r.csv.starts_with("Test Store\r\n"));
        assert!(r.csv.contains("Sales figures for 2026-11-09 to 2026-11-15"));
        assert!(r.csv.contains("All amounts are in pesos."));

        // Each block holds exactly the rows the screen had.
        assert_eq!(figure_rows(&records, T_DAY), r.time.points.len());
        assert_eq!(figure_rows(&records, T_DAY), 7);
        assert_eq!(figure_rows(&records, T_ITEMS), r.items.items.len());
        assert_eq!(figure_rows(&records, T_ITEMS), 3);
        assert_eq!(
            figure_rows(&records, T_CATEGORIES),
            r.items.categories.len()
        );
        assert_eq!(figure_rows(&records, T_SLOW), r.items.slow_movers.len());
        assert_eq!(
            figure_rows(&records, T_SLOW),
            1,
            "the dusty tin, and only it"
        );
        assert_eq!(figure_rows(&records, T_CASHIERS), r.people.cashiers.len());
        assert_eq!(figure_rows(&records, T_CASHIERS), 2);
        assert_eq!(figure_rows(&records, T_PCS), r.people.devices.len());
    }

    #[test]
    fn a_single_day_is_written_hour_by_hour() {
        let (db, admin) = admin_and_db();
        db.add_sale(
            sale(&admin, 2_500)
                .on_date("2026-11-10")
                .at_time("14:30:00"),
        );

        let r = report(&db, "2026-11-10", "2026-11-10");
        let records = parse_csv(&r.csv);
        assert_eq!(r.time.granularity, "hour");
        assert_titles_in_order(&records, &blocks_in_order(&r.time));
        assert!(
            !r.csv.contains(T_DAY),
            "a single day is not shown day by day"
        );

        let rows = block(&records, T_HOUR);
        assert_eq!(rows[0], vec!["When", "Sales", "Number of sales"]);
        assert_eq!(
            rows.len() - 1,
            24,
            "every hour of the day is a row, quiet ones included"
        );
        let two_pm = rows[1..]
            .iter()
            .find(|row| row[0] == "2pm")
            .expect("no 2pm row");
        assert_eq!(two_pm[1], "25.00");
        assert_eq!(two_pm[2], "1");
    }

    #[test]
    fn the_row_count_is_the_figure_rows_only_not_headings_or_titles() {
        let (db, _admin) = admin_and_db();
        busy_week(&db);

        let r = report(&db, "2026-11-09", "2026-11-15");
        let records = parse_csv(&r.csv);

        let expected = SUMMARY_FIGURE_ROWS
            + r.time.points.len()
            + r.items.items.len()
            + r.items.categories.len()
            + r.items.slow_movers.len()
            + r.people.cashiers.len()
            + r.people.devices.len();
        assert_eq!(r.rows, expected as i64);

        // Counted again from the finished text, block by block, so a count
        // that quietly included headings or titles would not agree.
        let from_file: usize = blocks_in_order(&r.time)
            .iter()
            .map(|t| figure_rows(&records, t))
            .sum();
        assert_eq!(r.rows, from_file as i64);

        // There really are headings and titles it could have counted.
        let lines = records
            .iter()
            .filter(|row| !(row.len() == 1 && row[0].is_empty()))
            .count();
        assert!(
            lines > from_file + 10,
            "the file has plenty of non-figure lines to miscount"
        );
    }

    #[test]
    fn a_period_with_no_sales_still_writes_a_whole_file() {
        let (db, _admin) = admin_and_db();

        let r = report(&db, "2026-11-10", "2026-11-12");
        let records = parse_csv(&r.csv);
        assert_titles_in_order(&records, &blocks_in_order(&r.time));

        let cells = summary_cells(&records);
        assert_eq!(cells["Total sales"], "0.00");
        assert_eq!(cells["Profit"], "0.00");
        assert_eq!(cells["Average per sale"], "0.00");
        assert_eq!(cells["Number of sales"], "0");
        assert_eq!(cells["Items sold"], "0");
        assert!(
            !r.csv.contains("Warning"),
            "nothing sold, so nothing to warn about"
        );

        assert_eq!(block(&records, T_ITEMS).len(), 1, "headings and no rows");
        assert_eq!(block(&records, T_CASHIERS).len(), 1);
        assert_eq!(block(&records, T_PCS).len(), 1);
        assert_eq!(
            figure_rows(&records, T_DAY),
            3,
            "three quiet days are still three rows"
        );
        assert_eq!(r.rows, (SUMMARY_FIGURE_ROWS + 3) as i64);
        check_money_columns(
            &records,
            &[T_DAY, T_ITEMS, T_CATEGORIES, T_SLOW, T_CASHIERS, T_PCS],
        );
    }

    #[test]
    fn the_no_cost_warning_is_written_only_when_something_sold_without_a_cost() {
        let (db, admin) = admin_and_db();
        let priced = db.add_item("Rice 1kg", 6_000, 4_000);
        db.add_sale(
            sale(&admin, 6_000)
                .on_date("2026-11-10")
                .line(&priced, 1, 6_000, 4_000),
        );

        let clean = report(&db, "2026-11-10", "2026-11-10");
        assert!(
            !clean.csv.contains("Warning"),
            "every item sold had a cost, so no warning"
        );

        let free = db.add_item("Mystery box", 5_000, 0);
        db.add_sale(
            sale(&admin, 5_000)
                .on_date("2026-11-10")
                .line(&free, 1, 5_000, 0),
        );

        let warned = report(&db, "2026-11-10", "2026-11-10");
        assert!(
            warned
                .csv
                .contains("Warning: 1 item(s) sold have no cost entered, so profit is too high"),
            "the file must say profit is overstated"
        );
        // Both items have no category, so the only extra figure row is the
        // second item. The warning is a sentence and is not counted as a row.
        assert_eq!(warned.rows, clean.rows + 1);
    }

    #[test]
    fn a_cashiers_voided_sales_are_on_their_row_and_never_in_their_takings() {
        let (db, _admin) = admin_and_db();
        let ana = db.add_user("ana", "Ana Cruz", "cashier");
        db.add_sale(sale(&ana, 10_000).on_date("2026-11-10"));
        db.add_sale(sale(&ana, 5_000).discount(1_000).on_date("2026-11-10"));
        db.add_sale(sale(&ana, 7_000).voided().on_date("2026-11-10"));

        let r = report(&db, "2026-11-10", "2026-11-10");
        let records = parse_csv(&r.csv);
        let rows = block(&records, T_CASHIERS);
        let headings = rows[0].clone();
        let col = |name: &str| {
            headings
                .iter()
                .position(|h| h == name)
                .unwrap_or_else(|| panic!("the cashier block has no \"{name}\" column"))
        };
        let row = rows[1..]
            .iter()
            .find(|row| row[0] == "Ana Cruz")
            .expect("Ana is not in the cashier block");

        assert_eq!(row[col("Still active")], "yes");
        assert_eq!(
            row[col("Sales")],
            pesos(15_000),
            "the void is not in her takings"
        );
        assert_ne!(
            row[col("Sales")],
            pesos(22_000),
            "the voided sale must not be added in"
        );
        assert_eq!(row[col("Number of sales")], "2");
        assert_eq!(row[col("Average sale")], pesos(7_500));
        assert_eq!(row[col("Discounts given")], pesos(1_000));
        assert_eq!(row[col("Their sales later voided")], "1");
        assert_eq!(row[col("Value of those")], pesos(7_000));

        // The wording matters: a void is not a share of a cashier's sales, and
        // the heading must not imply that it is.
        let title = records
            .iter()
            .find(|row| row[0].starts_with("Per cashier"))
            .expect("no cashier block title")[0]
            .clone();
        assert!(
            title.contains("voided sales are NOT part of their sales"),
            "the heading must say the voids are not part of their sales, got {title:?}"
        );
        assert!(
            !title.contains("of those") && !title.contains("of which"),
            "the heading must not present voids as a share of their sales, got {title:?}"
        );
        assert!(r.csv.contains(
            "Completed sales only. Voided sales are listed separately and never counted as takings."
        ));
    }
    // ---- How fast is it on a busy shop's history? (AN-14) -------------------
    //
    // Ignored by default: it needs a database built by
    // `docs/qa/scripts/make_big_db.py` (about 150,000 sales over two years) and
    // it measures time, which is not something to assert on a shared machine
    // during an ordinary test run.
    //
    //   cd src-tauri
    //   STOREPOS_BENCH_DB="<path>" "$HOME/.cargo/bin/cargo" test --release \
    //       analytics_speed -- --ignored --nocapture
    //
    // Release matters: a debug build measures the compiler, not the queries.
    //
    // The targets from the ticket: every section inside one second for a
    // 30-day period, and inside three seconds for a year.
    #[test]
    #[ignore]
    fn analytics_speed_on_two_years_of_sales() {
        let Ok(path) = std::env::var("STOREPOS_BENCH_DB") else {
            panic!("Set STOREPOS_BENCH_DB to a database built by make_big_db.py");
        };
        let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open the big database read-only");
        // The same read settings the app itself opens with (see db::tune_reads),
        // so this measures the app and not a differently-tuned connection.
        crate::db::tune_reads(&conn).expect("apply the app's read settings");

        let (sales, lines): (i64, i64) = (
            conn.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
                .unwrap(),
            conn.query_row("SELECT COUNT(*) FROM sale_lines", [], |r| r.get(0))
                .unwrap(),
        );
        let last: String = conn
            .query_row("SELECT MAX(local_date) FROM sales", [], |r| r.get(0))
            .unwrap();
        let end = NaiveDate::parse_from_str(&last, "%Y-%m-%d").unwrap();
        println!("\n{sales} sales, {lines} sale lines, up to {last}\n");

        let span = |days: i64| {
            let from = end.checked_sub_signed(Duration::days(days - 1)).unwrap();
            period_and_previous(&ymd(from), &ymd(end)).unwrap()
        };

        // Each section is run three times and the best time kept: the first
        // run of any query also pays for reading pages off the disk, and what
        // matters to the owner is how it behaves while they use the screen.
        let time_it = |name: &str, days: i64, f: &dyn Fn(&Period)| -> u128 {
            let p = span(days);
            let mut best = u128::MAX;
            for _ in 0..3 {
                let t = std::time::Instant::now();
                f(&p);
                best = best.min(t.elapsed().as_millis());
            }
            println!("{days:>4} days  {name:<22} {best:>6} ms");
            best
        };

        let mut worst_30 = 0u128;
        let mut worst_365 = 0u128;
        for days in [30i64, 365] {
            let summary = time_it("summary tiles", days, &|p| {
                summary_with(&conn, p).unwrap();
            });
            let over_time = time_it("sales over time", days, &|p| {
                time_with(&conn, p).unwrap();
            });
            let items = time_it("items and categories", days, &|p| {
                items_with(&conn, p).unwrap();
            });
            let people = time_it("people and PCs", days, &|p| {
                people_with(&conn, p).unwrap();
            });
            let whole = summary + over_time + items + people;
            println!(
                "{days:>4} days  {:<22} {whole:>6} ms  (the whole screen)\n",
                ""
            );
            if days == 30 {
                worst_30 = whole;
            } else {
                worst_365 = whole;
            }
        }

        // Stock takes no period: it is always the last 30 days up to today.
        let from = end.checked_sub_signed(Duration::days(29)).unwrap();
        let mut stock_ms = u128::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            stock_with(&conn, from, end).unwrap();
            stock_ms = stock_ms.min(t.elapsed().as_millis());
        }
        println!("      stock outlook          {stock_ms:>6} ms");

        // And the spreadsheet, which reads everything at once.
        let p = span(365);
        let mut csv_ms = u128::MAX;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let s = summary_with(&conn, &p).unwrap();
            let tm = time_with(&conn, &p).unwrap();
            let it = items_with(&conn, &p).unwrap();
            let pe = people_with(&conn, &p).unwrap();
            build_csv("Busy Test Store", &s, &tm, &it, &pe);
            csv_ms = csv_ms.min(t.elapsed().as_millis());
        }
        println!("      a year as a spreadsheet{csv_ms:>6} ms\n");

        assert!(
            worst_30 + stock_ms < 1_000,
            "a 30-day screen took {worst_30} ms plus {stock_ms} ms of stock; the target is under a second"
        );
        assert!(
            worst_365 < 3_000,
            "a year took {worst_365} ms; the target is under three seconds"
        );
    }
}

// ---- The Analytics screen's own read-only connection ------------------------
//
// These use a real file in the temp folder (never C:\StorePOS): a second
// connection cannot see an in-memory database.
#[cfg(test)]
mod report_connection_tests {
    use super::*;
    use crate::testing::{sale, TestDb};
    use std::path::PathBuf;

    /// A fresh folder per test, deleted when the test ends (pass or fail).
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> TempDir {
            let dir =
                std::env::temp_dir().join(format!("storepos-{tag}-{}", crate::util::new_id()));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn db(&self) -> PathBuf {
            self.0.join("store-pos.db")
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn day_total(conn: &Connection) -> i64 {
        figures_for(conn, "2026-11-10", "2026-11-10")
            .unwrap()
            .sales_centavos
    }

    #[test]
    fn the_report_connection_cannot_change_anything() {
        let dir = TempDir::new("reader-ro");
        let db = TestDb::on_file(&dir.db());
        let reader = crate::db::open_reader_at(&dir.db()).unwrap();

        let refused = reader.execute("UPDATE stores SET name = 'Changed'", []);
        assert!(
            refused.is_err(),
            "a write through the report connection must be refused"
        );
        let name: String = db
            .conn
            .query_row("SELECT name FROM stores", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "Test Store");
    }

    /// The point of the whole change: a checkout goes through while a report
    /// is mid-read, without waiting, and the report is not disturbed by it.
    #[test]
    fn a_sale_goes_through_mid_report_and_the_report_stays_one_moment() {
        let dir = TempDir::new("reader-snap");
        let db = TestDb::on_file(&dir.db());
        let admin = db.add_user("owner", "Owner", "admin");
        db.add_sale(sale(&admin, 10_000).on_date("2026-11-10"));
        let slot = Mutex::new(None);
        let path = dir.db();

        let (before, after) = read_with(
            &slot,
            || crate::db::open_reader_at(&path),
            |conn| {
                let before = day_total(conn);
                // The till's connection has no busy wait set: had the report
                // blocked it, this would fail at once with "database is locked".
                db.add_sale(sale(&admin, 5_000).on_date("2026-11-10"));
                Ok((before, day_total(conn)))
            },
        )
        .unwrap();
        assert_eq!(before, 10_000);
        assert_eq!(
            after, 10_000,
            "a sale landing mid-report must not appear halfway through it"
        );

        // The next report, on the same kept-open connection, sees the sale.
        let next = read_with(
            &slot,
            || panic!("should reuse the open connection"),
            |conn| Ok(day_total(conn)),
        )
        .unwrap();
        assert_eq!(next, 15_000);
    }

    #[test]
    fn the_admin_check_still_applies_on_the_report_connection() {
        let dir = TempDir::new("reader-admin");
        let db = TestDb::on_file(&dir.db());
        let cashier = db.add_user("cash1", "Cashier", "cashier");
        let slot = Mutex::new(None);
        let path = dir.db();

        let refused = read_with(
            &slot,
            || crate::db::open_reader_at(&path),
            |conn| {
                require_admin(conn, &cashier)?;
                Ok(day_total(conn))
            },
        );
        assert!(refused.is_err(), "a cashier must not get the figures");
    }

    #[test]
    fn after_a_failed_read_the_next_one_opens_a_fresh_connection() {
        let dir = TempDir::new("reader-retry");
        let _db = TestDb::on_file(&dir.db());
        let slot = Mutex::new(None);
        let path = dir.db();

        let failed: CmdResult<()> = read_with(
            &slot,
            || crate::db::open_reader_at(&path),
            |_| Err("boom".into()),
        );
        assert!(failed.is_err());
        assert!(
            slot.lock().unwrap().is_none(),
            "a failed read must drop the connection"
        );

        let mut reopened = false;
        read_with(
            &slot,
            || {
                reopened = true;
                crate::db::open_reader_at(&path)
            },
            |_| Ok(()),
        )
        .unwrap();
        assert!(reopened);
    }
}
