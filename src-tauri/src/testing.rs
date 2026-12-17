// Shared test harness for the engine. Compiled only under `cargo test`.
//
// The rule here: tests NEVER touch C:\StorePOS\data\store-pos.db. Every test
// gets its own fresh in-memory SQLite database built from the real migration
// files in src-tauri/migrations (via db::MIGRATIONS), so the schema under test
// is always the same schema the shop runs on. A hand-written cut-down schema
// would silently drift away from production.
//
// Keep this file small and generic: it is the base other engine tests build on.

#![cfg(test)]

use rusqlite::{params, Connection};

use crate::db::MIGRATIONS;
use crate::util::{new_id, now_utc, today_local};

/// A ready-to-use store: migrated schema, one store, one PC ("this device").
/// Staff, items and sales are added per test with the helpers below.
pub struct TestDb {
    pub conn: Connection,
    pub store_id: String,
    pub device_id: String,
}

impl TestDb {
    /// Fresh in-memory database with the real migrations applied and the same
    /// first-run rows `db::seed_first_run` writes (store, device, settings).
    pub fn new() -> TestDb {
        Self::seeded(Connection::open_in_memory().expect("open in-memory database"))
    }

    /// The same store, but in a real file (WAL mode, as the app opens it), so a
    /// test can open a SECOND connection to it — an in-memory database belongs
    /// to one connection only. Pass a path under `std::env::temp_dir()`, never
    /// C:\StorePOS. The caller deletes the folder afterwards.
    pub fn on_file(path: &std::path::Path) -> TestDb {
        let conn = Connection::open(path).expect("open file database");
        conn.pragma_update(None, "journal_mode", "WAL")
            .expect("WAL on");
        Self::seeded(conn)
    }

    fn seeded(conn: Connection) -> TestDb {
        conn.pragma_update(None, "foreign_keys", "ON")
            .expect("foreign keys on");

        for (name, sql) in MIGRATIONS {
            conn.execute_batch(sql)
                .unwrap_or_else(|e| panic!("migration {name} failed: {e}"));
        }

        let store_id = new_id();
        let device_id = new_id();
        conn.execute(
            "INSERT INTO stores (id, name) VALUES (?1, 'Test Store')",
            params![store_id],
        )
        .expect("seed store");
        conn.execute(
            "INSERT INTO devices (id, store_id, name, receipt_prefix, next_receipt_seq, registered_at_utc)
             VALUES (?1, ?2, 'Counter 1', 'PC1', 1, ?3)",
            params![device_id, store_id, now_utc()],
        )
        .expect("seed device");
        conn.execute(
            "INSERT OR REPLACE INTO app_settings (key, value) VALUES
               ('paper_width', '58'), ('printer_name', ''),
               ('idle_lock_minutes', '15'), ('this_device_id', ?1)",
            params![device_id],
        )
        .expect("seed settings");

        TestDb {
            conn,
            store_id,
            device_id,
        }
    }

    /// Add an active member of staff. `pin_hash` is left NULL: these tests
    /// never log in, and hashing a PIN with Argon2 is deliberately slow.
    pub fn add_user(&self, username: &str, display_name: &str, role: &str) -> String {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO users (id, store_id, username, display_name, role, active, created_at_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
                params![id, self.store_id, username, display_name, role, now_utc()],
            )
            .expect("insert user");
        id
    }

    /// Switch a staff account off the way `deactivate_user` does (never deleted).
    pub fn deactivate_user(&self, user_id: &str) {
        self.conn
            .execute(
                "UPDATE users SET active = 0, deactivated_at_utc = ?2 WHERE id = ?1",
                params![user_id, now_utc()],
            )
            .expect("deactivate user");
    }

    /// Add a sellable item. Money is integer centavos. A cost of 0 is the
    /// "no cost entered" case that makes profit look too high.
    #[allow(dead_code)]
    pub fn add_item(&self, name: &str, price_centavos: i64, cost_centavos: i64) -> String {
        let id = new_id();
        self.conn
            .execute(
                "INSERT INTO items (id, store_id, name, price_centavos, cost_centavos)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, self.store_id, name, price_centavos, cost_centavos],
            )
            .expect("insert item");
        id
    }

    /// Put an item in a category. Items are added with no category, which is a
    /// group of its own in the reports ("No category"), so a test that cares
    /// about categories sets them explicitly.
    #[allow(dead_code)]
    pub fn set_category(&self, item_id: &str, category: &str) {
        self.conn
            .execute(
                "UPDATE items SET category = ?2 WHERE id = ?1",
                params![item_id, category],
            )
            .expect("set item category");
    }

    /// Take an item off sale the only way the shop ever does it: by flagging it
    /// archived. Items are never deleted, so the reports still have to cope
    /// with the row being there.
    #[allow(dead_code)]
    pub fn archive_item(&self, item_id: &str) {
        self.conn
            .execute(
                "UPDATE items SET archived = 1 WHERE id = ?1",
                params![item_id],
            )
            .expect("archive item");
    }

    /// Put stock on the shelf the only way stock ever moves: by appending a
    /// movement, stamped as having happened just now. 'initial' is the opening
    /// count. Pass a negative number to push an item below zero, which the shop
    /// allows and flags.
    ///
    /// "Just now" is itself a real case — an item that only arrived today — so
    /// this stays the plain version. For a long-standing shelf item, date the
    /// movement with `add_stock_on`.
    #[allow(dead_code)]
    pub fn add_stock(&self, item_id: &str, quantity_change: i64) {
        self.stock_movement(item_id, quantity_change, &now_utc());
    }

    /// The same, but dated: `date` is a UTC calendar day, "YYYY-MM-DD".
    ///
    /// When an item first appeared in the shop changes the figures — the
    /// run-out rate divides a new item's sales by the days it has actually been
    /// on sale, not by the whole window — so a test has to be able to say "this
    /// has been on the shelf since September". Stamped at midday so the day is
    /// unambiguous however the timestamp is read.
    #[allow(dead_code)]
    pub fn add_stock_on(&self, item_id: &str, quantity_change: i64, date: &str) {
        // A wrong shape here would be stored happily and only show up later as
        // an odd report figure, so say so now.
        assert_eq!(
            date.len(),
            10,
            "add_stock_on wants a plain day, \"YYYY-MM-DD\""
        );
        self.stock_movement(item_id, quantity_change, &format!("{date}T12:00:00Z"));
    }

    /// Shared by both: one append-only movement row with an explicit timestamp.
    fn stock_movement(&self, item_id: &str, quantity_change: i64, created_at_utc: &str) {
        self.conn
            .execute(
                "INSERT INTO stock_movements (id, store_id, item_id, device_id,
                        quantity_change, movement_type, reason, created_at_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'initial', 'test stock', ?6)",
                params![
                    new_id(),
                    self.store_id,
                    item_id,
                    self.device_id,
                    quantity_change,
                    created_at_utc
                ],
            )
            .expect("insert stock movement");
    }

    /// Write one finished sale row directly, so a report can be tested without
    /// driving a whole checkout. All amounts are integer centavos.
    #[allow(clippy::too_many_arguments)]
    pub fn add_sale(&self, s: SaleSpec) -> String {
        let id = new_id();
        let subtotal = s.total_centavos + s.discount_centavos;
        self.conn
            .execute(
                "INSERT INTO sales (id, store_id, device_id, cashier_id, receipt_number,
                        created_at_utc, created_at_local, local_date,
                        subtotal_centavos, discount_centavos, total_centavos,
                        payment_method, gcash_reference,
                        amount_received_centavos, change_centavos, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?11, 0, ?14)",
                params![
                    id,
                    self.store_id,
                    self.device_id,
                    s.cashier_id,
                    format!("PC1-{}", &id[..6]),
                    now_utc(),
                    format!("{} {}", s.local_date, s.local_time),
                    s.local_date,
                    subtotal,
                    s.discount_centavos,
                    s.total_centavos,
                    s.payment_method,
                    if s.payment_method == "gcash" {
                        Some("REF123")
                    } else {
                        None
                    },
                    s.status,
                ],
            )
            .expect("insert sale");

        for line in &s.lines {
            // A real checkout snapshots the item's name as it was at the time,
            // so take it from the items table rather than inventing one.
            let item_name: String = self
                .conn
                .query_row(
                    "SELECT name FROM items WHERE id = ?1",
                    params![line.item_id],
                    |r| r.get(0),
                )
                .unwrap_or_else(|_| line.item_name.clone());
            self.conn
                .execute(
                    "INSERT INTO sale_lines (id, sale_id, item_id, item_name, price_centavos,
                            cost_centavos, quantity, line_total_centavos)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        new_id(),
                        id,
                        line.item_id,
                        item_name,
                        line.price_centavos,
                        line.cost_centavos,
                        line.quantity,
                        line.price_centavos * line.quantity,
                    ],
                )
                .expect("insert sale line");
        }
        id
    }
}

/// One line of a test sale, with the price and cost snapshot taken at the time.
pub struct LineSpec {
    pub item_id: String,
    pub item_name: String,
    pub price_centavos: i64,
    pub cost_centavos: i64,
    pub quantity: i64,
}

/// What a test sale looks like. Built with the `sale()` helper plus setters,
/// so adding a field later does not break every existing test.
pub struct SaleSpec {
    pub cashier_id: String,
    pub local_date: String,
    pub local_time: String,
    pub total_centavos: i64,
    pub discount_centavos: i64,
    pub payment_method: &'static str,
    pub status: &'static str,
    pub lines: Vec<LineSpec>,
}

/// A completed cash sale for today at midday, which tests then tweak.
pub fn sale(cashier_id: &str, total_centavos: i64) -> SaleSpec {
    SaleSpec {
        cashier_id: cashier_id.to_string(),
        local_date: today_local(),
        local_time: "12:00:00".to_string(),
        total_centavos,
        discount_centavos: 0,
        payment_method: "cash",
        status: "completed",
        lines: Vec::new(),
    }
}

impl SaleSpec {
    pub fn gcash(mut self) -> SaleSpec {
        self.payment_method = "gcash";
        self
    }
    pub fn voided(mut self) -> SaleSpec {
        self.status = "voided";
        self
    }
    pub fn discount(mut self, centavos: i64) -> SaleSpec {
        self.discount_centavos = centavos;
        self
    }
    pub fn on_date(mut self, local_date: &str) -> SaleSpec {
        self.local_date = local_date.to_string();
        self
    }
    /// Wall-clock time of day, "HH:MM:SS" — what the busy-hours figures read.
    #[allow(dead_code)]
    pub fn at_time(mut self, local_time: &str) -> SaleSpec {
        self.local_time = local_time.to_string();
        self
    }
    /// Add a line with its own price and cost snapshot. The sale's total is set
    /// separately, so a test can model a discount without the lines changing.
    #[allow(dead_code)]
    pub fn line(
        mut self,
        item_id: &str,
        quantity: i64,
        price_centavos: i64,
        cost_centavos: i64,
    ) -> SaleSpec {
        self.lines.push(LineSpec {
            item_id: item_id.to_string(),
            item_name: format!("Item {}", &item_id[..6]),
            price_centavos,
            cost_centavos,
            quantity,
        });
        self
    }
}

/// Yesterday's local calendar day, for "today only" filters.
pub fn yesterday_local() -> String {
    (chrono::Local::now() - chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string()
}
