// Builds the receipt, twice over: once as plain text (for the on-screen
// preview) and once as ESC/POS bytes (the near-universal command language
// of 58mm/80mm thermal printers).
//
// Layout per the brief: store name, date/time, receipt number, cashier,
// item lines, total, payment method (+ GCash reference), amount received,
// change, and a prominent "THIS IS NOT A VALID RECEIPT".

use crate::commands::sales::Receipt;
use crate::util::fmt_centavos;

// --- ESC/POS command bytes -------------------------------------------------
const INIT: &[u8] = &[0x1B, 0x40]; // reset printer
const ALIGN_LEFT: &[u8] = &[0x1B, 0x61, 0x00];
const ALIGN_CENTER: &[u8] = &[0x1B, 0x61, 0x01];
const BOLD_ON: &[u8] = &[0x1B, 0x45, 0x01];
const BOLD_OFF: &[u8] = &[0x1B, 0x45, 0x00];
const DOUBLE_ON: &[u8] = &[0x1D, 0x21, 0x11]; // double width + height
const DOUBLE_OFF: &[u8] = &[0x1D, 0x21, 0x00];
const FEED_AND_CUT: &[u8] = &[0x1B, 0x64, 0x04, 0x1D, 0x56, 0x42, 0x00]; // feed 4, partial cut

/// One "name ..... value" line padded to the paper width.
fn kv(width: usize, left: &str, right: &str) -> String {
    let space = width.saturating_sub(left.chars().count() + right.chars().count());
    format!("{}{}{}", left, " ".repeat(space.max(1)), right)
}

fn rule(width: usize) -> String {
    "-".repeat(width)
}

/// Center a string within the paper width (plain-text preview only;
/// the printer centers by command).
fn center(width: usize, s: &str) -> String {
    let len = s.chars().count();
    if len >= width {
        return s.to_string();
    }
    format!("{}{}", " ".repeat((width - len) / 2), s)
}

/// The item block: name on its own line, then "qty x price" and line total.
fn item_lines(r: &Receipt, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for l in &r.lines {
        out.push(l.item_name.clone());
        out.push(kv(
            width,
            &format!("  {} x {}", l.quantity, fmt_centavos(l.price_centavos)),
            &fmt_centavos(l.line_total_centavos),
        ));
    }
    out
}

fn totals_lines(r: &Receipt, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    if r.discount_centavos > 0 {
        out.push(kv(width, "Subtotal", &fmt_centavos(r.subtotal_centavos)));
        out.push(kv(
            width,
            "Discount",
            &format!("-{}", fmt_centavos(r.discount_centavos)),
        ));
    }
    out.push(kv(width, "TOTAL", &fmt_centavos(r.total_centavos)));
    let method = if r.payment_method == "gcash" {
        "GCash"
    } else {
        "Cash"
    };
    out.push(kv(width, "Payment", method));
    if let Some(gref) = &r.gcash_reference {
        out.push(kv(width, "GCash Ref", gref));
    }
    out.push(kv(
        width,
        "Received",
        &fmt_centavos(r.amount_received_centavos),
    ));
    out.push(kv(width, "Change", &fmt_centavos(r.change_centavos)));
    out
}

/// Plain-text receipt for the on-screen preview.
pub fn receipt_text(r: &Receipt, width: usize) -> String {
    let mut s: Vec<String> = Vec::new();
    s.push(center(width, &r.store_name));
    if crate::mode::is_test() {
        s.push(center(width, "*** TEST MODE ***"));
    }
    if r.voided {
        s.push(center(width, "*** VOIDED ***"));
    }
    s.push(rule(width));
    s.push(kv(width, "Receipt", &r.receipt_number));
    s.push(kv(width, "Date", &r.created_at_local));
    s.push(kv(width, "Cashier", &r.cashier_name));
    s.push(rule(width));
    s.extend(item_lines(r, width));
    s.push(rule(width));
    s.extend(totals_lines(r, width));
    s.push(rule(width));
    s.push(center(width, "THIS IS NOT A"));
    s.push(center(width, "VALID RECEIPT"));
    s.push(center(width, "Thank you!"));
    s.join("\n")
}

/// ESC/POS byte version of the same receipt.
pub fn receipt_escpos(r: &Receipt, width: usize) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    let line = |b: &mut Vec<u8>, s: &str| {
        b.extend_from_slice(s.as_bytes());
        b.push(b'\n');
    };

    b.extend_from_slice(INIT);
    b.extend_from_slice(ALIGN_CENTER);
    b.extend_from_slice(BOLD_ON);
    line(&mut b, &r.store_name);
    b.extend_from_slice(BOLD_OFF);
    if crate::mode::is_test() {
        b.extend_from_slice(BOLD_ON);
        line(&mut b, "*** TEST MODE ***");
        b.extend_from_slice(BOLD_OFF);
    }
    if r.voided {
        b.extend_from_slice(BOLD_ON);
        line(&mut b, "*** VOIDED ***");
        b.extend_from_slice(BOLD_OFF);
    }
    b.extend_from_slice(ALIGN_LEFT);
    line(&mut b, &rule(width));
    line(&mut b, &kv(width, "Receipt", &r.receipt_number));
    line(&mut b, &kv(width, "Date", &r.created_at_local));
    line(&mut b, &kv(width, "Cashier", &r.cashier_name));
    line(&mut b, &rule(width));
    for l in item_lines(r, width) {
        line(&mut b, &l);
    }
    line(&mut b, &rule(width));
    for l in totals_lines(r, width) {
        line(&mut b, &l);
    }
    line(&mut b, &rule(width));

    // The disclaimer, big and centered — the one line that must stand out.
    b.extend_from_slice(ALIGN_CENTER);
    b.extend_from_slice(DOUBLE_ON);
    line(&mut b, "THIS IS NOT A");
    line(&mut b, "VALID RECEIPT");
    b.extend_from_slice(DOUBLE_OFF);
    line(&mut b, "Thank you!");
    b.extend_from_slice(FEED_AND_CUT);
    b
}

/// Short test slip for the Settings screen.
pub fn test_slip(store_name: &str, width: usize) -> Vec<u8> {
    let mut b: Vec<u8> = Vec::new();
    b.extend_from_slice(INIT);
    b.extend_from_slice(ALIGN_CENTER);
    b.extend_from_slice(BOLD_ON);
    b.extend_from_slice(store_name.as_bytes());
    b.push(b'\n');
    b.extend_from_slice(BOLD_OFF);
    b.extend_from_slice("Printer test OK\n".as_bytes());
    b.extend_from_slice(rule(width).as_bytes());
    b.push(b'\n');
    b.extend_from_slice(format!("{} characters per line\n", width).as_bytes());
    b.extend_from_slice(&"0123456789".repeat(width / 10 + 1).as_bytes()[..width]);
    b.push(b'\n');
    b.extend_from_slice(FEED_AND_CUT);
    b
}
