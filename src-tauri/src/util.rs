// Small shared helpers used across the engine.

use chrono::{Local, Utc};

/// New UUID as a string — the primary key for every record.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Current moment in UTC, RFC3339 ("2026-11-13T10:05:33Z").
/// Used for record-keeping; the cloud will stamp its own ordering in Step 4.
pub fn now_utc() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Local wall-clock time "YYYY-MM-DD HH:MM:SS" (what the receipt shows).
pub fn now_local() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Local calendar day "YYYY-MM-DD" (what daily reports group by).
pub fn today_local() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// Turn a stored UTC timestamp into local wall-clock text for display.
/// Records are stored in UTC so PCs in different states can be compared; the
/// person reading the screen should still see their own clock.
pub fn utc_to_local_display(utc: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(utc) {
        Ok(t) => t
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string(),
        Err(_) => utc.to_string(),
    }
}

/// Format integer centavos as "1,234.50" for receipts and error messages.
pub fn fmt_centavos(c: i64) -> String {
    let negative = c < 0;
    let c = c.abs();
    let pesos = c / 100;
    let cents = c % 100;
    // Add thousands separators to the peso part.
    let digits = pesos.to_string();
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!(
        "{}{}.{:02}",
        if negative { "-" } else { "" },
        grouped,
        cents
    )
}
