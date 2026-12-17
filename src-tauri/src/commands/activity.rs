// The activity log the owner asked for: who did what, on which PC, when.
//
// Deliberately NOT a single table that everything is copied into. Sales,
// voids and stock movements are already first-class records carrying the
// cashier, the device and the time; duplicating them into audit_log would
// create two sources of truth that can drift apart. Instead audit_log holds
// only what has no other home (logins, staff changes, price changes), and
// this module merges the three sources into one timeline for the screen.

use rusqlite::{params, Connection};
use serde::Serialize;
use tauri::State;

use super::{friendly, CmdResult};
use crate::auth::{require_active_user, require_admin};
use crate::util::{fmt_centavos, today_local, utc_to_local_display};
use crate::Db;

#[derive(Serialize)]
pub struct ActivityRow {
    pub at_utc: String,
    pub at_local: String,
    pub person: String,
    pub person_id: Option<String>,
    pub device: String,
    /// Machine-readable kind, e.g. "login", "sale", "stock_restock".
    pub action: String,
    /// One plain sentence describing what happened.
    pub summary: String,
}

#[derive(Serialize)]
pub struct CashierReportRow {
    pub user_id: String,
    pub display_name: String,
    pub sales_count: i64,
    pub sales_centavos: i64,
    pub voided_count: i64,
    pub voided_centavos: i64,
    pub discount_centavos: i64,
}

/// One merged timeline, newest first. Admin only.
#[tauri::command]
pub async fn activity_feed(
    db: State<'_, Db>,
    actor_id: String,
    limit: Option<i64>,
    person_id: Option<String>,
) -> CmdResult<Vec<ActivityRow>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let limit = limit.unwrap_or(200).clamp(1, 1000);
    let mut rows: Vec<ActivityRow> = Vec::new();

    // --- 1. Audit log: logins, staff changes, price changes -----------------
    {
        let mut stmt = conn
            .prepare(
                "SELECT a.created_at_utc, COALESCE(u.display_name, 'System'), a.actor_id,
                        d.name, a.action, a.details
                 FROM audit_log a
                 LEFT JOIN users u ON u.id = a.actor_id
                 JOIN devices d ON d.id = a.device_id
                 WHERE (?2 IS NULL OR a.actor_id = ?2)
                 ORDER BY a.created_at_utc DESC LIMIT ?1",
            )
            .map_err(friendly("Could not load the activity log"))?;
        let mapped = stmt
            .query_map(params![limit, person_id.as_deref()], |r| {
                let action: String = r.get(4)?;
                let details: String = r.get(5)?;
                Ok(ActivityRow {
                    at_local: utc_to_local_display(&r.get::<_, String>(0)?),
                    at_utc: r.get(0)?,
                    person: r.get(1)?,
                    person_id: r.get(2)?,
                    device: r.get(3)?,
                    summary: describe_audit(&action, &details),
                    action,
                })
            })
            .map_err(friendly("Could not load the activity log"))?;
        for row in mapped {
            rows.push(row.map_err(friendly("Could not load the activity log"))?);
        }
    }

    // --- 2. Sales and voids --------------------------------------------------
    {
        let mut stmt = conn
            .prepare(
                "SELECT s.created_at_utc, u.display_name, s.cashier_id, d.name,
                        s.status, s.receipt_number, s.total_centavos,
                        s.discount_centavos, s.payment_method
                 FROM sales s
                 JOIN users u ON u.id = s.cashier_id
                 JOIN devices d ON d.id = s.device_id
                 WHERE (?2 IS NULL OR s.cashier_id = ?2)
                 ORDER BY s.created_at_utc DESC LIMIT ?1",
            )
            .map_err(friendly("Could not load sales activity"))?;
        let mapped = stmt
            .query_map(params![limit, person_id.as_deref()], |r| {
                let status: String = r.get(4)?;
                let receipt: String = r.get(5)?;
                let total: i64 = r.get(6)?;
                let discount: i64 = r.get(7)?;
                let method: String = r.get(8)?;
                let mut summary = format!(
                    "Sale {receipt} — {} {}",
                    fmt_centavos(total),
                    if method == "gcash" { "GCash" } else { "cash" }
                );
                if discount > 0 {
                    summary.push_str(&format!(" (discount {})", fmt_centavos(discount)));
                }
                if status == "voided" {
                    summary = format!("VOIDED — {summary}");
                }
                Ok(ActivityRow {
                    at_local: utc_to_local_display(&r.get::<_, String>(0)?),
                    at_utc: r.get(0)?,
                    person: r.get(1)?,
                    person_id: r.get(2)?,
                    device: r.get(3)?,
                    action: if status == "voided" {
                        "sale_voided".into()
                    } else {
                        "sale".into()
                    },
                    summary,
                })
            })
            .map_err(friendly("Could not load sales activity"))?;
        for row in mapped {
            rows.push(row.map_err(friendly("Could not load sales activity"))?);
        }
    }

    // --- 3. Stock movements that a person caused -----------------------------
    // 'sale' movements are skipped: they are the sale above, not a separate act.
    {
        let mut stmt = conn
            .prepare(
                "SELECT m.created_at_utc, COALESCE(u.display_name, 'System'), m.created_by,
                        d.name, m.movement_type, i.name, m.quantity_change,
                        COALESCE(m.reason, '')
                 FROM stock_movements m
                 JOIN items i ON i.id = m.item_id
                 JOIN devices d ON d.id = m.device_id
                 LEFT JOIN users u ON u.id = m.created_by
                 WHERE m.movement_type != 'sale'
                   AND (?2 IS NULL OR m.created_by = ?2)
                 ORDER BY m.created_at_utc DESC LIMIT ?1",
            )
            .map_err(friendly("Could not load stock activity"))?;
        let mapped = stmt
            .query_map(params![limit, person_id.as_deref()], |r| {
                let kind: String = r.get(4)?;
                let item: String = r.get(5)?;
                let change: i64 = r.get(6)?;
                let reason: String = r.get(7)?;
                let label = match kind.as_str() {
                    "initial" => "Opening stock",
                    "void_reversal" => "Stock returned by void",
                    "restock" => "Restock",
                    "damage" => "Damage",
                    _ => "Stock correction",
                };
                let mut summary = format!(
                    "{label}: {item} {}{change}",
                    if change > 0 { "+" } else { "" }
                );
                if !reason.is_empty() {
                    summary.push_str(&format!(" ({reason})"));
                }
                Ok(ActivityRow {
                    at_local: utc_to_local_display(&r.get::<_, String>(0)?),
                    at_utc: r.get(0)?,
                    person: r.get(1)?,
                    person_id: r.get(2)?,
                    device: r.get(3)?,
                    action: format!("stock_{kind}"),
                    summary,
                })
            })
            .map_err(friendly("Could not load stock activity"))?;
        for row in mapped {
            rows.push(row.map_err(friendly("Could not load stock activity"))?);
        }
    }

    // Newest first across all three sources, then trim to what was asked for.
    // (The person filter was already applied inside each query, so a filtered
    // view reaches just as far back as an unfiltered one.)
    rows.sort_by(|a, b| b.at_utc.cmp(&a.at_utc));
    rows.truncate(limit as usize);
    Ok(rows)
}

/// Per-cashier figures for one day: sales, voids and discounts given.
#[tauri::command]
pub async fn cashier_report(
    db: State<'_, Db>,
    actor_id: String,
    local_date: Option<String>,
) -> CmdResult<Vec<CashierReportRow>> {
    let conn = db.0.lock().unwrap();
    require_admin(&conn, &actor_id)?;
    let date = local_date.unwrap_or_else(today_local);

    let mut stmt = conn
        .prepare(
            "SELECT u.id, u.display_name,
                    SUM(CASE WHEN s.status = 'completed' THEN 1 ELSE 0 END),
                    COALESCE(SUM(CASE WHEN s.status = 'completed' THEN s.total_centavos END), 0),
                    SUM(CASE WHEN s.status = 'voided' THEN 1 ELSE 0 END),
                    COALESCE(SUM(CASE WHEN s.status = 'voided' THEN s.total_centavos END), 0),
                    COALESCE(SUM(CASE WHEN s.status = 'completed' THEN s.discount_centavos END), 0)
             FROM sales s JOIN users u ON u.id = s.cashier_id
             WHERE s.local_date = ?1
             GROUP BY u.id, u.display_name
             ORDER BY 4 DESC",
        )
        .map_err(friendly("Could not load the cashier report"))?;
    let rows = stmt
        .query_map(params![date], |r| {
            Ok(CashierReportRow {
                user_id: r.get(0)?,
                display_name: r.get(1)?,
                sales_count: r.get(2)?,
                sales_centavos: r.get(3)?,
                voided_count: r.get(4)?,
                voided_centavos: r.get(5)?,
                discount_centavos: r.get(6)?,
            })
        })
        .map_err(friendly("Could not load the cashier report"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(friendly("Could not load the cashier report"))?;
    Ok(rows)
}

#[derive(Serialize)]
pub struct MySalesToday {
    pub local_date: String,
    pub display_name: String,
    pub sales_count: i64,
    pub sales_centavos: i64,
    pub cash_centavos: i64,
    pub gcash_centavos: i64,
    pub voided_count: i64,
    pub voided_centavos: i64,
    pub discount_centavos: i64,
}

/// Today's figures for the signed-in person only.
///
/// Deliberately separate from `cashier_report`, which is admin-only and lists
/// every cashier. Here every query is filtered by the same `actor_id` the guard
/// just validated, so a caller only ever sees the figures of the account they
/// acted as — a cashier can never widen this into a view of the whole store.
#[tauri::command]
pub async fn my_sales_today(db: State<'_, Db>, actor_id: String) -> CmdResult<MySalesToday> {
    let conn = db.0.lock().unwrap();
    my_sales_today_for(&conn, &actor_id)
}

/// The whole of `my_sales_today`, minus Tauri. Kept as a plain function so the
/// guard and the figures can be tested against a real database connection.
fn my_sales_today_for(conn: &Connection, actor_id: &str) -> CmdResult<MySalesToday> {
    let me = require_active_user(conn, actor_id)?;
    let date = today_local();

    let (sales_count, sales, cash, gcash, discount) = conn
        .query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(total_centavos), 0),
                    COALESCE(SUM(CASE WHEN payment_method = 'cash' THEN total_centavos END), 0),
                    COALESCE(SUM(CASE WHEN payment_method = 'gcash' THEN total_centavos END), 0),
                    COALESCE(SUM(discount_centavos), 0)
             FROM sales
             WHERE local_date = ?1 AND status = 'completed' AND cashier_id = ?2",
            params![date, actor_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(friendly("Could not load your sales for today"))?;

    let (voided_count, voided) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(total_centavos), 0)
             FROM sales
             WHERE local_date = ?1 AND status = 'voided' AND cashier_id = ?2",
            params![date, actor_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(friendly("Could not load your sales for today"))?;

    Ok(MySalesToday {
        local_date: date,
        display_name: me.display_name,
        sales_count,
        sales_centavos: sales,
        cash_centavos: cash,
        gcash_centavos: gcash,
        voided_count,
        voided_centavos: voided,
        discount_centavos: discount,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{sale, yesterday_local, TestDb};

    /// Every figure of a cashier's own day, in one struct, for easy comparison.
    fn figures(db: &TestDb, actor_id: &str) -> MySalesToday {
        my_sales_today_for(&db.conn, actor_id).expect("my_sales_today should succeed")
    }

    /// The refusal message, when the call is expected to be refused.
    /// (Written as a match so the production struct needs no Debug derive.)
    fn refusal(db: &TestDb, actor_id: &str) -> String {
        match my_sales_today_for(&db.conn, actor_id) {
            Err(message) => message,
            Ok(_) => panic!("this call should have been refused by the guard"),
        }
    }

    /// 1. A cashier sees their own takings and nobody else's.
    #[test]
    fn my_sales_today_shows_only_the_callers_own_sales() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        let ben = db.add_user("ben", "Ben Reyes", "cashier");

        db.add_sale(sale(&amy, 15_000)); // 150.00
        db.add_sale(sale(&amy, 2_550)); //   25.50
        db.add_sale(sale(&ben, 99_900)); //  999.00

        let a = figures(&db, &amy);
        assert_eq!(a.display_name, "Amy Cruz");
        assert_eq!(a.sales_count, 2);
        assert_eq!(a.sales_centavos, 17_550, "Amy must not see Ben's 999.00");

        let b = figures(&db, &ben);
        assert_eq!(b.sales_count, 1);
        assert_eq!(b.sales_centavos, 99_900);
    }

    /// 2. A voided sale leaves the completed totals and is counted separately.
    #[test]
    fn my_sales_today_excludes_voids_from_totals_and_reports_them_apart() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");

        db.add_sale(sale(&amy, 10_000));
        db.add_sale(sale(&amy, 4_000).voided());

        let a = figures(&db, &amy);
        assert_eq!(a.sales_count, 1);
        assert_eq!(a.sales_centavos, 10_000);
        assert_eq!(a.voided_count, 1);
        assert_eq!(a.voided_centavos, 4_000);
    }

    /// 3. Cash + GCash must equal the day's total exactly, to the centavo.
    #[test]
    fn my_sales_today_cash_and_gcash_split_adds_up_to_the_total() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");

        db.add_sale(sale(&amy, 1_234));
        db.add_sale(sale(&amy, 5_000));
        db.add_sale(sale(&amy, 7_777).gcash());
        db.add_sale(sale(&amy, 9_999).gcash().voided()); // must not land in either split

        let a = figures(&db, &amy);
        assert_eq!(a.cash_centavos, 6_234);
        assert_eq!(a.gcash_centavos, 7_777);
        assert_eq!(a.sales_centavos, 14_011);
        assert_eq!(a.cash_centavos + a.gcash_centavos, a.sales_centavos);
    }

    /// 4. Discounts are summed from completed sales only.
    #[test]
    fn my_sales_today_sums_discounts_from_completed_sales_only() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        let ben = db.add_user("ben", "Ben Reyes", "cashier");

        db.add_sale(sale(&amy, 9_000).discount(1_000));
        db.add_sale(sale(&amy, 500).discount(50));
        db.add_sale(sale(&amy, 2_000).discount(2_000).voided()); // voided: not counted
        db.add_sale(sale(&ben, 3_000).discount(3_000)); // someone else: not counted

        assert_eq!(figures(&db, &amy).discount_centavos, 1_050);
    }

    /// 5. The filter is on local_date, so yesterday's trade is not in today's.
    #[test]
    fn my_sales_today_ignores_yesterdays_sales() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");

        db.add_sale(sale(&amy, 20_000).on_date(&yesterday_local()));
        db.add_sale(sale(&amy, 30_000).on_date(&yesterday_local()).voided());
        db.add_sale(sale(&amy, 5_000));

        let a = figures(&db, &amy);
        assert_eq!(a.local_date, crate::util::today_local());
        assert_eq!(a.sales_count, 1);
        assert_eq!(a.sales_centavos, 5_000);
        assert_eq!(a.voided_count, 0);
        assert_eq!(a.voided_centavos, 0);
    }

    /// 6a. A deactivated account is refused by require_active_user.
    #[test]
    fn my_sales_today_refuses_a_deactivated_user() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        db.add_sale(sale(&amy, 5_000));
        db.deactivate_user(&amy);

        assert_eq!(
            refusal(&db, &amy),
            "Your account is no longer active. Please log in again."
        );
    }

    /// 6b. An id that is not a staff account at all is refused too.
    #[test]
    fn my_sales_today_refuses_an_unknown_user_id() {
        let db = TestDb::new();
        assert_eq!(
            refusal(&db, "not-a-real-user-id"),
            "Your account is no longer active. Please log in again."
        );
    }

    /// 7. A quiet day is zeroes, not an error and not a NULL (the COALESCEs).
    #[test]
    fn my_sales_today_returns_zeroes_for_a_cashier_with_no_sales() {
        let db = TestDb::new();
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        let ben = db.add_user("ben", "Ben Reyes", "cashier");
        db.add_sale(sale(&ben, 50_000)); // trade exists, just not Amy's

        let a = figures(&db, &amy);
        assert_eq!(a.display_name, "Amy Cruz");
        assert_eq!(a.sales_count, 0);
        assert_eq!(a.sales_centavos, 0);
        assert_eq!(a.cash_centavos, 0);
        assert_eq!(a.gcash_centavos, 0);
        assert_eq!(a.voided_count, 0);
        assert_eq!(a.voided_centavos, 0);
        assert_eq!(a.discount_centavos, 0);
    }

    /// An admin calling it gets their own figures, not the whole store's —
    /// cashier_report is the admin-wide view, this one is never store-wide.
    #[test]
    fn my_sales_today_is_personal_even_for_an_admin() {
        let db = TestDb::new();
        let boss = db.add_user("boss", "Owner", "admin");
        let amy = db.add_user("amy", "Amy Cruz", "cashier");
        db.add_sale(sale(&boss, 1_000));
        db.add_sale(sale(&amy, 80_000));

        let b = figures(&db, &boss);
        assert_eq!(b.sales_count, 1);
        assert_eq!(b.sales_centavos, 1_000);
    }

    /// Turning the pilot PC on and off reads as two plain sentences in the
    /// activity log. Anything that is not exactly `true` reads as "off", so a
    /// damaged details string never claims a PC is the pilot.
    #[test]
    fn activity_log_describes_turning_the_pilot_pc_on_and_off() {
        assert_eq!(
            describe_audit("update_pilot_change", "{\"pilot\":true}"),
            "Made this the pilot PC (it gets new versions first)"
        );
        assert_eq!(
            describe_audit("update_pilot_change", "{\"pilot\":false}"),
            "Stopped this being the pilot PC"
        );
        assert_eq!(
            describe_audit("update_pilot_change", "not json"),
            "Stopped this being the pilot PC"
        );
        assert_eq!(
            describe_audit("update_pilot_change", "{\"pilot\":\"true\"}"),
            "Stopped this being the pilot PC"
        );
    }

    /// Going back to an earlier version reads as one plain sentence, and says
    /// when the data from before the update was put back. Only exactly `true`
    /// claims that, so a damaged details string never overstates it.
    #[test]
    fn activity_log_describes_going_back_to_an_earlier_version() {
        assert_eq!(
            describe_audit("app_rollback_started", r#"{"from":"0.8.2","to":"0.8.1","data_restored":true}"#),
            "Started going back from Store POS 0.8.2 to 0.8.1 (the data from before the update is put back)"
        );
        assert_eq!(
            describe_audit(
                "app_rollback_started",
                r#"{"from":"0.8.2","to":"0.8.1","data_restored":false}"#
            ),
            "Started going back from Store POS 0.8.2 to 0.8.1"
        );
        assert_eq!(
            describe_audit("app_rollback_started", r#"{"from":"0.8.2","to":"0.8.1"}"#),
            "Started going back from Store POS 0.8.2 to 0.8.1"
        );
        assert_eq!(
            describe_audit(
                "app_rollback_started",
                r#"{"from":"0.8.2","to":"0.8.1","data_restored":"true"}"#
            ),
            "Started going back from Store POS 0.8.2 to 0.8.1"
        );
        assert_eq!(
            describe_audit("app_rollback_started", "not json"),
            "Started going back from Store POS  to "
        );
    }

    #[test]
    fn activity_log_describes_a_roll_back_that_did_not_happen_with_its_reason() {
        assert_eq!(
            describe_audit(
                "app_rollback_failed",
                r#"{"from":"0.8.2","to":"0.8.1","reason":"The installer could not be started."}"#
            ),
            "Going back to 0.8.1 did not happen: The installer could not be started."
        );
    }
}

/// Turn an audit_log row into one plain sentence.
pub(crate) fn describe_audit(action: &str, details_json: &str) -> String {
    let d: serde_json::Value =
        serde_json::from_str(details_json).unwrap_or(serde_json::Value::Null);
    let s = |key: &str| {
        d.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let n = |key: &str| d.get(key).and_then(|v| v.as_i64()).unwrap_or(0);

    match action {
        "login" => "Logged in".to_string(),
        "logout" => match s("reason").as_str() {
            "idle_lock" => "Locked after being left idle".to_string(),
            "manual_lock" => "Locked the screen".to_string(),
            "app_closed" => "Session ended when the app closed".to_string(),
            _ => "Logged out".to_string(),
        },
        "failed_login" => "Wrong PIN entered".to_string(),
        "failed_admin_pin" => "Wrong admin PIN at an approval".to_string(),
        "first_run_setup" => format!("Set up this PC ({})", s("device")),
        "user_create" => format!("Created {} account \"{}\"", s("role"), s("username")),
        "user_edit" => {
            let mut t = format!("Edited account \"{}\"", s("username"));
            if d.get("pin_changed")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                t.push_str(" (PIN changed)");
            }
            t
        }
        "user_deactivate" => {
            let reason = s("reason");
            if reason.is_empty() {
                "Deactivated a staff account".to_string()
            } else {
                format!("Deactivated a staff account ({reason})")
            }
        }
        "user_reactivate" => "Reactivated a staff account".to_string(),
        "export_report" => format!(
            "Saved the sales figures for {} to {} as a spreadsheet",
            s("from"),
            s("to")
        ),
        "pin_change" => {
            if d.get("by_admin").and_then(|v| v.as_bool()).unwrap_or(false) {
                "Reset someone's PIN".to_string()
            } else {
                "Changed their own PIN".to_string()
            }
        }
        "price_change" => format!(
            "Price of {} changed from {} to {}",
            s("item"),
            fmt_centavos(n("from_centavos")),
            fmt_centavos(n("to_centavos"))
        ),
        "item_archive" => format!(
            "{} item \"{}\"",
            if d.get("archived").and_then(|v| v.as_bool()).unwrap_or(true) {
                "Archived"
            } else {
                "Unarchived"
            },
            s("item")
        ),
        "quick_add_item" => format!("Quick-added an item for barcode {}", s("barcode")),
        "void_sale" => format!("Voided sale ({})", s("reason")),
        "settings_change" => "Changed this PC's settings".to_string(),
        "app_update_started" => format!(
            "Started updating Store POS from {} to {}",
            s("from"),
            s("to")
        ),
        "app_update_failed" => format!("Update to {} did not install: {}", s("to"), s("reason")),
        "app_rollback_started" => {
            if d.get("data_restored").and_then(|v| v.as_bool()) == Some(true) {
                format!(
                    "Started going back from Store POS {} to {} (the data from before the update is put back)",
                    s("from"),
                    s("to")
                )
            } else {
                format!(
                    "Started going back from Store POS {} to {}",
                    s("from"),
                    s("to")
                )
            }
        }
        "app_rollback_failed" => {
            format!("Going back to {} did not happen: {}", s("to"), s("reason"))
        }
        "update_pilot_change" => {
            if d.get("pilot").and_then(|p| p.as_bool()) == Some(true) {
                "Made this the pilot PC (it gets new versions first)".to_string()
            } else {
                "Stopped this being the pilot PC".to_string()
            }
        }
        "sync_retry" => match n("changes") {
            1 => "Asked the cloud to take 1 refused change again".to_string(),
            c => format!("Asked the cloud to take {c} refused changes again"),
        },
        other => other.replace('_', " "),
    }
}
