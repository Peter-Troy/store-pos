// The sample shop: a believable three months of trading for the TEST shop.
//
// Used only by "Fill with sample shop" in test mode (commands/test_shop.rs).
// It writes rows exactly the way the till does — the same columns, the same
// append-only stock movements, the same name/price/cost snapshots on each
// sale line, voids as a status change plus 'void_reversal' movements — so
// every screen and every report behaves on it as it would on real trading.
//
// It is deliberately awkward in the ways a real shop is, so the screens can be
// tried against the cases that matter:
//   * voided sales, discounts, GCash with a reference, cash with change;
//   * sales at 11:58 pm and 00:03 am (the "which day?" edge);
//   * three PCs, each with its own receipt numbers;
//   * a cashier who left (deactivated, with old sales still in the reports);
//   * an item with no cost entered, an item renamed after it sold, an item
//     whose price went up, an archived item with old sales, an item that only
//     arrived ten days ago, an item that never sells;
//   * items running low, and one item sold below zero (allowed, and flagged);
//   * damage and a count correction among the stock movements.
//
// The data is made up but REPEATABLE: the same seed gives the same shop, so a
// figure seen once can be found again. Money is whole centavos throughout.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::db::THIS_DEVICE;
use crate::util::new_id;

/// How many days of trading, ending today.
const DAYS: i64 = 90;
/// The Philippines is UTC+8 all year (no daylight saving).
const UTC_OFFSET_HOURS: i64 = 8;
/// Fixed seed: the same shop every time.
const SEED: u64 = 0x5EED_5A1E_2026_1117;

/// The sign-in details shown on screen in test mode. Six digits, as the
/// app requires for new PINs.
pub const SAMPLE_LOGINS: [(&str, &str, &str, &str); 3] = [
    ("owner", "Owner (sample)", "admin", "111111"),
    ("ana", "Ana (sample)", "cashier", "222222"),
    ("ben", "Ben (sample)", "cashier", "333333"),
];

#[derive(Serialize, Debug, Default)]
pub struct SampleSummary {
    pub items: i64,
    pub sales: i64,
    pub voided: i64,
    pub lines: i64,
    pub first_day: String,
    pub last_day: String,
}

// ---- A small repeatable random number source ----------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*: tiny, fast, and plenty for made-up shop data.
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
    /// Pick an index with probability proportional to its weight.
    fn weighted(&mut self, weights: &[u32]) -> Option<usize> {
        let total: u64 = weights.iter().map(|w| *w as u64).sum();
        if total == 0 {
            return None;
        }
        let mut r = self.below(total);
        for (i, w) in weights.iter().enumerate() {
            if r < *w as u64 {
                return Some(i);
            }
            r -= *w as u64;
        }
        None
    }
}

// ---- The shelf ------------------------------------------------------------------

/// One item and the awkward thing (if any) that happens to it.
/// "days_ago" counts back from today: 0 is today.
struct ItemDef {
    name: &'static str,
    category: &'static str,
    price: i64,
    cost: i64,
    /// How popular, relative to the others. 0 = never sells.
    weight: u32,
    low_stock: i64,
    /// Units per supplier delivery.
    batch: i64,
    /// Sold under this older name until this many days ago.
    old_name: Option<(&'static str, i64)>,
    /// Sold at this older price until this many days ago.
    old_price: Option<(i64, i64)>,
    /// Taken off sale (archived) this many days ago.
    archived_days_ago: Option<i64>,
    /// First stocked this many days ago (nothing before).
    arrives_days_ago: Option<i64>,
    /// Deliveries stop this many days ago, so it runs low or out.
    restock_stops_days_ago: Option<i64>,
    /// Opening stock instead of two deliveries' worth.
    opening: Option<i64>,
    /// Ends on a shelf count of exactly this many (a "running low" item), so
    /// the Low Stock list always has something on it whatever today's date.
    end_stock: Option<i64>,
}

const fn it(
    name: &'static str,
    category: &'static str,
    price: i64,
    cost: i64,
    weight: u32,
) -> ItemDef {
    ItemDef {
        name,
        category,
        price,
        cost,
        weight,
        low_stock: 6,
        batch: 36,
        old_name: None,
        old_price: None,
        archived_days_ago: None,
        arrives_days_ago: None,
        restock_stops_days_ago: None,
        opening: None,
        end_stock: None,
    }
}

fn shelf() -> Vec<ItemDef> {
    vec![
        // Drinks
        it("Bottled Water 500ml", "Drinks", 1500, 900, 30),
        it("Cola 1.5L", "Drinks", 7500, 6000, 14),
        it("Cola Can 330ml", "Drinks", 3500, 2600, 16),
        it("Orange Juice Drink 250ml", "Drinks", 2000, 1400, 10),
        it("Iced Tea 500ml", "Drinks", 3000, 2200, 12),
        it("Energy Drink 250ml", "Drinks", 3500, 2700, 9),
        ItemDef {
            opening: Some(10),
            batch: 24,
            ..it("Calamansi Juice 1L", "Drinks", 6500, 4800, 6)
        },
        ItemDef {
            archived_days_ago: Some(40),
            ..it("Old Brand Mango Juice", "Drinks", 2500, 1800, 7)
        },
        // Coffee and milk
        ItemDef {
            old_name: Some(("Brown Coffee 3in1", 30)),
            ..it(
                "Brown Coffee 3in1 Twin Pack",
                "Coffee & milk",
                1400,
                1000,
                26,
            )
        },
        it("Black Coffee Sachet", "Coffee & milk", 800, 550, 12),
        it("Powdered Milk 33g", "Coffee & milk", 1500, 1150, 13),
        // Never restocked and still selling: ends below zero (allowed, and flagged).
        ItemDef {
            opening: Some(10),
            restock_stops_days_ago: Some(DAYS + 5),
            ..it("Evaporated Milk 370ml", "Coffee & milk", 3800, 3100, 1)
        },
        it("Condensed Milk 300ml", "Coffee & milk", 5200, 4300, 6),
        // Snacks
        it("Potato Chips 60g", "Snacks", 3500, 2500, 14),
        it("Cheese Crackers 10s", "Snacks", 6000, 4700, 8),
        it("Chocolate Bar 40g", "Snacks", 4500, 3300, 10),
        it("Peanuts 100g", "Snacks", 2500, 1600, 9),
        it("Biscuit Pack", "Snacks", 1000, 650, 18),
        ItemDef {
            arrives_days_ago: Some(10),
            ..it("Choco Wafer (new)", "Snacks", 1200, 800, 15)
        },
        it("Mystery Snack Pack", "Snacks", 2000, 0, 6), // no cost entered: profit looks too high
        // Noodles and canned goods
        it(
            "Instant Noodles Chicken",
            "Noodles & canned",
            1500,
            1150,
            28,
        ),
        it("Instant Noodles Beef", "Noodles & canned", 1500, 1150, 20),
        it("Pancit Canton Pack", "Noodles & canned", 1800, 1350, 22),
        ItemDef {
            old_price: Some((2400, 20)),
            ..it("Sardines 155g", "Noodles & canned", 2600, 2000, 18)
        },
        it("Corned Beef 150g", "Noodles & canned", 4500, 3700, 9),
        it("Tuna Flakes 155g", "Noodles & canned", 3800, 3000, 9),
        ItemDef {
            end_stock: Some(3),
            ..it("Meat Loaf 150g", "Noodles & canned", 3200, 2500, 8)
        },
        // Rice and basics
        ItemDef {
            old_price: Some((5200, 20)),
            batch: 50,
            ..it("Rice 1kg", "Rice & basics", 5500, 4600, 16)
        },
        it("Sugar 1/4kg", "Rice & basics", 2200, 1700, 10),
        it("Cooking Oil 250ml", "Rice & basics", 3500, 2800, 9),
        it("Soy Sauce 200ml", "Rice & basics", 1800, 1250, 8),
        it("Vinegar 200ml", "Rice & basics", 1600, 1100, 7),
        it("Eggs (each)", "Rice & basics", 900, 700, 20),
        ItemDef {
            end_stock: Some(2),
            ..it("Salt 250g", "Rice & basics", 1500, 1000, 5)
        },
        // Toiletries and household
        it("Shampoo Sachet", "Toiletries", 800, 550, 16),
        it("Bath Soap 90g", "Toiletries", 4000, 3100, 7),
        it("Toothpaste 50g", "Toiletries", 4500, 3500, 5),
        it("Detergent Powder 70g", "Household", 1200, 850, 13),
        ItemDef {
            end_stock: Some(4),
            ..it("Dishwashing Liquid 250ml", "Household", 3800, 2900, 6)
        },
        it("Candles (2 pcs)", "Household", 1500, 1000, 4),
        ItemDef {
            opening: Some(12),
            ..it("Insect Spray 300ml", "Household", 18000, 14500, 0)
        }, // never sells
    ]
}

/// How busy each hour of the day is (0 = midnight). Lunch and after work peak.
const HOUR_WEIGHTS: [u32; 24] = [
    1, 0, 0, 0, 0, 0, 1, 4, 6, 7, 8, 11, 12, 9, 7, 7, 8, 11, 12, 10, 7, 4, 2, 1,
];

const VOID_REASONS: [&str; 4] = [
    "Customer changed their mind",
    "Wrong item scanned",
    "Rang up twice",
    "Price entered wrong",
];

fn utc_stamp(local: NaiveDateTime) -> String {
    (local - Duration::hours(UTC_OFFSET_HOURS))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn at(day: NaiveDate, h: u32, m: u32, s: u32) -> NaiveDateTime {
    day.and_time(NaiveTime::from_hms_opt(h, m, s).expect("valid time"))
}

/// Fill a freshly created (empty) shop with three months of trading, ending
/// at `now` (the PC's local time). `hash_pin` is `auth::hash_pin` in the app;
/// tests pass something fast. One transaction: all of it, or none of it.
pub fn fill(
    conn: &Connection,
    now: NaiveDateTime,
    hash_pin: &dyn Fn(&str) -> Result<String, String>,
) -> Result<SampleSummary, String> {
    let err = |e: rusqlite::Error| format!("Could not build the sample shop: {e}");
    let tx = conn.unchecked_transaction().map_err(err)?;

    let (store_id, this_device): (String, String) = tx
        .query_row(
            &format!("SELECT store_id, id FROM devices WHERE id = {THIS_DEVICE}"),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?;
    let already: i64 = tx
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .map_err(err)?;
    if already > 0 {
        return Err(
            "The sample shop can only be added to an empty shop. Use \"Reset test shop\" first."
                .into(),
        );
    }

    let mut rng = Rng(SEED);
    let today = now.date();
    let first_day = today - Duration::days(DAYS - 1);
    let opening_day = first_day - Duration::days(2);
    let day_no = |d: NaiveDate| (today - d).num_days(); // 0 = today

    // ---- PCs: this one plus two pretend counters, each numbering its own receipts.
    tx.execute(
        "UPDATE devices SET name = 'Counter 1' WHERE id = ?1",
        params![this_device],
    )
    .map_err(err)?;
    let mut devices: Vec<(String, String, i64)> = vec![(this_device.clone(), "TST".into(), 1)];
    for (name, prefix) in [("Counter 2 (sample)", "TS2"), ("Counter 3 (sample)", "TS3")] {
        let id = new_id();
        tx.execute(
            "INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq, registered_at_utc)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)",
            params![id, store_id, name, prefix, utc_stamp(at(opening_day, 8, 0, 0))],
        )
        .map_err(err)?;
        devices.push((id, prefix.into(), 1));
    }

    // ---- Staff. Carlo left half-way through: deactivated, never deleted.
    let joined = utc_stamp(at(opening_day, 8, 0, 0));
    let mut staff_ids = Vec::new();
    for (username, display, role, pin) in SAMPLE_LOGINS {
        let id = new_id();
        tx.execute(
            "INSERT INTO users (id, store_id, username, display_name, role, pin_hash, active, created_at_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
            params![id, store_id, username, display, role, hash_pin(pin)?, joined],
        )
        .map_err(err)?;
        staff_ids.push(id);
    }
    let (owner, ana, ben) = (
        staff_ids[0].clone(),
        staff_ids[1].clone(),
        staff_ids[2].clone(),
    );
    let carlo = new_id();
    let carlo_last_day = today - Duration::days(46);
    tx.execute(
        "INSERT INTO users (id, store_id, username, display_name, role, pin_hash, active,
                            created_at_utc, deactivated_at_utc)
         VALUES (?1, ?2, 'carlo', 'Carlo (left)', 'cashier', NULL, 0, ?3, ?4)",
        params![
            carlo,
            store_id,
            joined,
            utc_stamp(at(carlo_last_day + Duration::days(1), 9, 0, 0))
        ],
    )
    .map_err(err)?;

    // ---- Items, saved under their CURRENT name and price.
    let defs = shelf();
    let mut item_ids = Vec::with_capacity(defs.len());
    for (i, d) in defs.iter().enumerate() {
        let id = new_id();
        tx.execute(
            "INSERT INTO items (id, store_id, name, barcode, category, price_centavos, cost_centavos,
                                low_stock_threshold, archived)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                store_id,
                d.name,
                format!("48000{:08}", 1000 + i), // made-up barcodes in the Philippine 480 range
                d.category,
                d.price,
                d.cost,
                d.low_stock,
                d.archived_days_ago.is_some() as i64
            ],
        )
        .map_err(err)?;
        item_ids.push(id);
    }

    let mut move_stmt = tx
        .prepare(
            "INSERT INTO stock_movements (id, store_id, item_id, device_id, quantity_change,
                                          movement_type, reason, sale_id, created_by, created_at_utc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )
        .map_err(err)?;
    let mut movement = |item: &str,
                        qty: i64,
                        kind: &str,
                        reason: Option<&str>,
                        sale: Option<&str>,
                        by: &str,
                        when: NaiveDateTime| {
        move_stmt
            .execute(params![
                new_id(),
                store_id,
                item,
                this_device,
                qty,
                kind,
                reason,
                sale,
                by,
                utc_stamp(when)
            ])
            .map(|_| ())
    };

    // ---- Opening stock (or the day a new item arrived).
    let mut stock: Vec<i64> = vec![0; defs.len()];
    let by_name = |name: &str| {
        defs.iter()
            .position(|d| d.name == name)
            .expect("item is on the shelf list")
    };
    let (dented, miscounted) = (by_name("Corned Beef 150g"), by_name("Peanuts 100g"));
    let arrival = |d: &ItemDef| {
        d.arrives_days_ago
            .map(|n| today - Duration::days(n))
            .unwrap_or(opening_day)
    };
    for (i, d) in defs.iter().enumerate() {
        let qty = d.opening.unwrap_or(d.batch * 2);
        movement(
            &item_ids[i],
            qty,
            "initial",
            Some("Opening count"),
            None,
            &owner,
            at(arrival(d), 7, 0, 0),
        )
        .map_err(err)?;
        stock[i] = qty;
    }

    let mut sale_stmt = tx
        .prepare(
            "INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number,
                                created_at_utc, created_at_local, local_date,
                                subtotal_centavos, discount_centavos, total_centavos,
                                payment_method, gcash_reference,
                                amount_received_centavos, change_centavos,
                                status, voided_by, voided_at_utc, void_reason)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        )
        .map_err(err)?;
    let mut line_stmt = tx
        .prepare(
            "INSERT INTO sale_lines (id, sale_id, item_id, item_name, price_centavos,
                                     cost_centavos, quantity, line_total_centavos)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        )
        .map_err(err)?;

    let mut summary = SampleSummary {
        items: defs.len() as i64,
        first_day: first_day.to_string(),
        last_day: today.to_string(),
        ..Default::default()
    };

    let mut day = first_day;
    while day <= today {
        let n = day_no(day);

        // Morning deliveries for anything at or below its low-stock line.
        for (i, d) in defs.iter().enumerate() {
            let on_shelf = arrival(d) < day && d.archived_days_ago.is_none_or(|a| n > a);
            let still_delivered = d.restock_stops_days_ago.is_none_or(|s| n > s);
            // Not before it has happened: filled at 6 am, today's 7:30 delivery is still to come.
            if on_shelf && still_delivered && stock[i] <= d.low_stock && at(day, 7, 30, 0) <= now {
                movement(
                    &item_ids[i],
                    d.batch,
                    "restock",
                    Some("Supplier delivery"),
                    None,
                    &owner,
                    at(day, 7, 30, 0),
                )
                .map_err(err)?;
                stock[i] += d.batch;
            }
        }
        // A couple of the other kinds of adjustment, once each.
        if n == 50 {
            movement(
                &item_ids[dented],
                -2,
                "damage",
                Some("Dented cans"),
                None,
                &owner,
                at(day, 8, 10, 0),
            )
            .map_err(err)?;
            stock[dented] -= 2;
        }
        if n == 20 {
            movement(
                &item_ids[miscounted],
                -3,
                "correction",
                Some("Shelf count was 3 short"),
                None,
                &owner,
                at(day, 8, 20, 0),
            )
            .map_err(err)?;
            stock[miscounted] -= 3;
        }

        // When the sales happen. Busier at weekends; plus the midnight edges.
        let weekend = matches!(day.weekday(), Weekday::Sat | Weekday::Sun);
        let count = rng.range(28, 44) + if weekend { 12 } else { 0 };
        let mut times: Vec<NaiveDateTime> = (0..count)
            .filter_map(|_| {
                let h = rng.weighted(&HOUR_WEIGHTS)? as u32;
                Some(at(day, h, rng.below(60) as u32, rng.below(60) as u32))
            })
            .collect();
        if day.weekday() == Weekday::Sat {
            times.push(at(day, 23, 58, 30));
        }
        if day.weekday() == Weekday::Sun {
            times.push(at(day, 0, 3, 10));
        }
        times.sort();
        times.retain(|t| *t <= now); // nothing in the future today

        for when in times {
            // Who and where. Carlo only works until he leaves.
            let cashier = if day <= carlo_last_day && rng.chance(30) {
                carlo.clone()
            } else {
                match rng.below(10) {
                    0 => owner.clone(),
                    1..=5 => ana.clone(),
                    _ => ben.clone(),
                }
            };
            let dev = rng.below(devices.len() as u64) as usize;

            // What is on the shelf today, and how likely each is to be picked.
            let weights: Vec<u32> = defs
                .iter()
                .map(|d| {
                    // From the day AFTER it arrived: the delivery lands at 7 am,
                    // and a 00:03 sale on arrival day would beat it to the shelf.
                    let sellable = arrival(d) < day && d.archived_days_ago.is_none_or(|a| n > a);
                    if sellable {
                        d.weight
                    } else {
                        0
                    }
                })
                .collect();

            let mut lines: Vec<(usize, i64)> = Vec::new();
            for _ in 0..rng.range(1, 4) {
                let Some(i) = rng.weighted(&weights) else {
                    break;
                };
                if lines.iter().any(|(j, _)| *j == i) {
                    continue; // same item again: the till would just raise the quantity
                }
                let qty = match rng.below(10) {
                    0..=6 => 1,
                    7 | 8 => 2,
                    _ => 3,
                };
                lines.push((i, qty));
            }
            if lines.is_empty() {
                continue;
            }

            // The price and name AS THEY WERE that day (snapshots).
            let priced: Vec<(usize, i64, String, i64)> = lines
                .iter()
                .map(|&(i, qty)| {
                    let d = &defs[i];
                    let price = match d.old_price {
                        Some((p, until)) if n > until => p,
                        _ => d.price,
                    };
                    let name = match d.old_name {
                        Some((old, until)) if n > until => old,
                        _ => d.name,
                    };
                    (i, qty, name.to_string(), price)
                })
                .collect();
            let subtotal: i64 = priced.iter().map(|(_, q, _, p)| q * p).sum();

            // A whole-cart discount now and then, never more than the subtotal.
            let discount = if rng.chance(7) {
                if rng.chance(50) {
                    (subtotal * 5 / 100) / 100 * 100
                } else {
                    [500, 1000][rng.below(2) as usize]
                }
            } else {
                0
            }
            .min(subtotal);
            let total = subtotal - discount;

            let gcash = rng.chance(30);
            let received = if gcash || rng.chance(35) {
                total // GCash, or exact cash
            } else {
                [2000, 5000, 10000, 20000, 50000, 100000]
                    .into_iter()
                    .find(|note| *note >= total)
                    .unwrap_or(total.div_euclid(10000) * 10000 + 10000)
            };
            let gcash_ref = gcash.then(|| format!("{:013}", rng.below(10_000_000_000_000)));

            let voided = rng.chance(2);
            // A few minutes after the sale, but never later than now.
            let void_at = (when + Duration::minutes(rng.range(3, 20))).min(now);
            let (prefix, seq) = (devices[dev].1.clone(), devices[dev].2);
            devices[dev].2 += 1;

            let sale_id = new_id();
            sale_stmt
                .execute(params![
                    sale_id,
                    store_id,
                    devices[dev].0,
                    cashier,
                    format!("{prefix}-{seq:06}"),
                    utc_stamp(when),
                    when.format("%Y-%m-%d %H:%M:%S").to_string(),
                    when.date().to_string(),
                    subtotal,
                    discount,
                    total,
                    if gcash { "gcash" } else { "cash" },
                    gcash_ref,
                    received,
                    received - total,
                    if voided { "voided" } else { "completed" },
                    voided.then(|| owner.clone()),
                    voided.then(|| utc_stamp(void_at)),
                    voided.then(|| VOID_REASONS[rng.below(VOID_REASONS.len() as u64) as usize]),
                ])
                .map_err(err)?;

            for (i, qty, name, price) in &priced {
                line_stmt
                    .execute(params![
                        new_id(),
                        sale_id,
                        item_ids[*i],
                        name,
                        price,
                        defs[*i].cost,
                        qty,
                        price * qty
                    ])
                    .map_err(err)?;
                movement(
                    &item_ids[*i],
                    -qty,
                    "sale",
                    None,
                    Some(&sale_id),
                    &cashier,
                    when,
                )
                .map_err(err)?;
                stock[*i] -= qty;
                if voided {
                    let reason = Some("Void");
                    movement(
                        &item_ids[*i],
                        *qty,
                        "void_reversal",
                        reason,
                        Some(&sale_id),
                        &owner,
                        void_at,
                    )
                    .map_err(err)?;
                    stock[*i] += qty;
                }
                summary.lines += 1;
            }
            summary.sales += 1;
            summary.voided += voided as i64;
        }
        day += Duration::days(1);
    }
    // The "running low" items: today's shelf count, written as a correction.
    for (i, d) in defs.iter().enumerate() {
        if let Some(target) = d.end_stock {
            if stock[i] != target {
                movement(
                    &item_ids[i],
                    target - stock[i],
                    "correction",
                    Some("Shelf count"),
                    None,
                    &owner,
                    now,
                )
                .map_err(err)?;
                stock[i] = target;
            }
        }
    }
    drop(move_stmt);
    drop(sale_stmt);
    drop(line_stmt);

    for (id, _, next) in &devices {
        tx.execute(
            "UPDATE devices SET next_receipt_seq = ?1 WHERE id = ?2",
            params![next, id],
        )
        .map_err(err)?;
    }
    crate::auth::log_action(
        &tx,
        Some(&owner),
        "sample_shop_created",
        &serde_json::json!({ "sales": summary.sales, "items": summary.items, "from": summary.first_day, "to": summary.last_day }),
    )?;
    tx.commit().map_err(err)?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TestDb;

    fn fast_hash(pin: &str) -> Result<String, String> {
        Ok(format!("test-hash-{pin}"))
    }

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 17)
            .unwrap()
            .and_hms_opt(15, 30, 0)
            .unwrap()
    }

    fn filled() -> (TestDb, SampleSummary) {
        let db = TestDb::new();
        let s = fill(&db.conn, now(), &fast_hash).expect("sample shop builds");
        (db, s)
    }

    fn one(db: &TestDb, sql: &str) -> i64 {
        db.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn it_builds_three_months_of_trading_and_says_how_much() {
        let (db, s) = filled();
        assert!(
            s.sales > 2500,
            "about 90 days of 30-50 sales, got {}",
            s.sales
        );
        assert_eq!(s.sales, one(&db, "SELECT COUNT(*) FROM sales"));
        assert_eq!(s.lines, one(&db, "SELECT COUNT(*) FROM sale_lines"));
        assert_eq!(
            s.voided,
            one(&db, "SELECT COUNT(*) FROM sales WHERE status = 'voided'")
        );
        assert!(s.voided > 0);
        assert_eq!(s.first_day, "2026-08-20");
        assert_eq!(s.last_day, "2026-11-17");
    }

    #[test]
    fn every_sale_adds_up_like_a_real_checkout() {
        let (db, _) = filled();
        // Lines add to the subtotal; total = subtotal - discount; change is right.
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales s WHERE subtotal_centavos <>
                (SELECT SUM(line_total_centavos) FROM sale_lines l WHERE l.sale_id = s.id)"
            )
        );
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM sale_lines WHERE line_total_centavos <> price_centavos * quantity"));
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM sales WHERE total_centavos <> subtotal_centavos - discount_centavos
                OR discount_centavos < 0 OR discount_centavos > subtotal_centavos"));
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE amount_received_centavos < total_centavos
                OR change_centavos <> amount_received_centavos - total_centavos"
            )
        );
        // GCash always has a 13-digit reference and no change; cash never has a reference.
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE payment_method = 'gcash'
                AND (length(gcash_reference) <> 13 OR change_centavos <> 0)"
            )
        );
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM sales WHERE payment_method = 'cash' AND gcash_reference IS NOT NULL"));
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE discount_centavos > 0"
            ) > 0
        );
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE payment_method = 'gcash'"
            ) > 0
        );
    }

    #[test]
    fn stock_is_only_ever_movements_and_sales_and_voids_match_them() {
        let (db, _) = filled();
        // Each sale line has exactly one 'sale' movement of minus its quantity…
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM sale_lines l WHERE
                (SELECT COALESCE(SUM(quantity_change), 0) FROM stock_movements m
                  WHERE m.sale_id = l.sale_id AND m.item_id = l.item_id AND m.movement_type = 'sale') <> -l.quantity"));
        // …and a voided sale's stock all came back.
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales s WHERE s.status = 'voided' AND
                (SELECT SUM(quantity_change) FROM stock_movements m WHERE m.sale_id = s.id) <> 0"
            )
        );
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM sales s WHERE s.status = 'completed' AND
                EXISTS (SELECT 1 FROM stock_movements m WHERE m.sale_id = s.id AND m.movement_type = 'void_reversal')"));
        for kind in [
            "initial",
            "restock",
            "damage",
            "correction",
            "void_reversal",
        ] {
            assert!(
                one(
                    &db,
                    &format!("SELECT COUNT(*) FROM stock_movements WHERE movement_type = '{kind}'")
                ) > 0,
                "expected some '{kind}' movements"
            );
        }
    }

    #[test]
    fn the_awkward_cases_are_all_there() {
        let (db, _) = filled();
        // Sold below zero, and some items running low.
        assert!(
            one(&db, "SELECT COUNT(*) FROM item_stock WHERE stock < 0") >= 1,
            "one item sold below zero"
        );
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM items i JOIN item_stock s ON s.item_id = i.id
                WHERE s.stock >= 0 AND s.stock <= i.low_stock_threshold AND i.archived = 0"
            ) >= 2,
            "items running low"
        );
        // No-cost item, archived item with old sales, renamed item, price rise.
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM sale_lines WHERE cost_centavos = 0"
            ) > 0
        );
        assert!(one(&db, "SELECT COUNT(*) FROM sale_lines l JOIN items i ON i.id = l.item_id WHERE i.archived = 1") > 0);
        assert!(one(&db, "SELECT COUNT(*) FROM sale_lines l JOIN items i ON i.id = l.item_id WHERE l.item_name <> i.name") > 0);
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM sale_lines l JOIN items i ON i.id = l.item_id
                WHERE l.price_centavos <> i.price_centavos"
            ) > 0
        );
        // The archived item stops selling the day it was archived.
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM sale_lines l JOIN sales s ON s.id = l.sale_id
                JOIN items i ON i.id = l.item_id WHERE i.archived = 1 AND s.local_date > '2026-10-08'"));
        // The item that never sells, never sold.
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sale_lines WHERE item_name LIKE 'Insect Spray%'"
            )
        );
        // Midnight edges.
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE substr(created_at_local, 12, 5) = '23:58'"
            ) > 0
        );
        assert!(
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE substr(created_at_local, 12, 5) = '00:03'"
            ) > 0
        );
        // The cashier who left: inactive, still in old sales, none after leaving.
        assert_eq!(
            1,
            one(
                &db,
                "SELECT COUNT(*) FROM users WHERE username = 'carlo' AND active = 0"
            )
        );
        assert!(one(&db, "SELECT COUNT(*) FROM sales s JOIN users u ON u.id = s.cashier_id WHERE u.username = 'carlo'") > 0);
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales s JOIN users u ON u.id = s.cashier_id
                WHERE u.username = 'carlo' AND s.local_date > '2026-10-02'"
            )
        );
    }

    #[test]
    fn nothing_is_dated_after_now_and_the_local_day_matches_the_clock() {
        let (db, _) = filled();
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE created_at_local > '2026-11-17 15:30:00'"
            )
        );
        // Nor any delivery, adjustment or void: 15:30 local is 07:30 UTC.
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM stock_movements WHERE created_at_utc > '2026-11-17T07:30:00Z'"));
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE voided_at_utc > '2026-11-17T07:30:00Z'"
            )
        );
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE local_date <> substr(created_at_local, 1, 10)"
            )
        );
        // UTC is eight hours behind the shop's clock.
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE
                datetime(created_at_utc) <> datetime(created_at_local, '-8 hours')"
            )
        );
    }

    #[test]
    fn filled_before_opening_time_nothing_is_dated_later_than_now() {
        let db = TestDb::new();
        let early = NaiveDate::from_ymd_opt(2026, 11, 17)
            .unwrap()
            .and_hms_opt(6, 0, 0)
            .unwrap();
        fill(&db.conn, early, &fast_hash).unwrap();
        // 06:00 local = 22:00 UTC the day before.
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM stock_movements WHERE created_at_utc > '2026-11-16T22:00:00Z'"));
        assert_eq!(
            0,
            one(
                &db,
                "SELECT COUNT(*) FROM sales WHERE created_at_utc > '2026-11-16T22:00:00Z'
                OR voided_at_utc > '2026-11-16T22:00:00Z'"
            )
        );
    }

    #[test]
    fn receipt_numbers_are_unique_per_pc_and_the_counters_carry_on_after_them() {
        let (db, _) = filled();
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM (SELECT receipt_number FROM sales GROUP BY receipt_number HAVING COUNT(*) > 1)"));
        assert_eq!(3, one(&db, "SELECT COUNT(DISTINCT device_id) FROM sales"));
        // The next receipt each PC hands out must be above every number it already used.
        assert_eq!(0, one(&db, "SELECT COUNT(*) FROM devices d WHERE d.next_receipt_seq <=
                (SELECT COALESCE(MAX(CAST(substr(receipt_number, 5) AS INTEGER)), 0) FROM sales s WHERE s.device_id = d.id)"));
    }

    #[test]
    fn the_sample_staff_can_sign_in_and_setup_is_complete() {
        let (db, _) = filled();
        for (username, _, role, pin) in SAMPLE_LOGINS {
            let (r, hash, active): (String, String, i64) = db
                .conn
                .query_row(
                    "SELECT role, pin_hash, active FROM users WHERE username = ?1",
                    [username],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert_eq!(r, role);
            assert_eq!(hash, format!("test-hash-{pin}"));
            assert_eq!(active, 1);
            assert_eq!(pin.len(), 6, "new PINs must be six digits");
        }
        // What setup_status checks: an active admin with a PIN.
        assert_eq!(1, one(&db, "SELECT COUNT(*) FROM users WHERE role = 'admin' AND active = 1 AND pin_hash IS NOT NULL"));
    }

    #[test]
    fn it_is_the_same_shop_every_time() {
        let (a, _) = filled();
        let (b, _) = filled();
        let fingerprint = |db: &TestDb| -> (i64, i64, i64) {
            (
                one(db, "SELECT COUNT(*) FROM sales"),
                one(
                    db,
                    "SELECT SUM(total_centavos) FROM sales WHERE status = 'completed'",
                ),
                one(db, "SELECT SUM(quantity_change) FROM stock_movements"),
            )
        };
        assert_eq!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn it_refuses_a_shop_that_already_has_sales() {
        let (db, _) = filled();
        let again = fill(&db.conn, now(), &fast_hash);
        assert!(again.is_err());
    }
}
