// Shared shapes, mirroring the engine's (Rust) structs one for one.

export interface ItemRow {
  id: string;
  name: string;
  barcode: string | null;
  sku: string | null;
  category: string;
  price_centavos: number;
  cost_centavos: number;
  low_stock_threshold: number;
  archived: boolean;
  stock: number;
  /** Version of this item's picture, or null when it has none. */
  image_version: number | null;
}

export interface ItemImage {
  mime: string;
  data_base64: string;
  version: number;
}

export interface CartLine {
  item_id: string;
  name: string;
  price_centavos: number;
  quantity: number;
}

export interface ReceiptLine {
  item_name: string;
  quantity: number;
  price_centavos: number;
  line_total_centavos: number;
}

export interface Receipt {
  sale_id: string;
  store_name: string;
  receipt_number: string;
  created_at_local: string;
  cashier_name: string;
  lines: ReceiptLine[];
  subtotal_centavos: number;
  discount_centavos: number;
  total_centavos: number;
  payment_method: string;
  gcash_reference: string | null;
  amount_received_centavos: number;
  change_centavos: number;
  voided: boolean;
}

export interface SaleSummary {
  sale_id: string;
  receipt_number: string;
  created_at_local: string;
  cashier_name: string;
  total_centavos: number;
  payment_method: string;
  status: string;
}


export interface HeldSale {
  id: string;
  label: string;
  cart_json: string;
  created_at_utc: string;
}

export interface Settings {
  store_name: string;
  device_name: string;
  receipt_prefix: string;
  paper_width: "58" | "80";
  printer_name: string;
  idle_lock_minutes: string;
  sync_interval_minutes: string;
  backup_dir: string;
}

export interface NegativeStockItem {
  item_id: string;
  name: string;
  stock: number;
}

// ---- Step 3: logins, staff, activity ---------------------------------------

/** Who is signed in on this PC right now. */
export interface Session {
  session_id: string;
  user_id: string;
  username: string;
  display_name: string;
  role: "admin" | "cashier";
}

/** How far the engine has got. "failed" only ever reaches the screen on
 *  Android; Windows shows a message box and closes instead. */
export type StartupState =
  | { state: "starting" }
  | { state: "ready" }
  | { state: "failed"; problem: string };

/** Is this PC licensed? Asked before anything else (src-tauri/src/license.rs). */
export interface LicenseStatus {
  unlocked: boolean;
  /** False on the tablet, which needs no code yet. */
  required: boolean;
  /** Which of the owner's codes was used (1 to 10), never the code itself. */
  code_number: number | null;
  unlocked_on: string | null;
  /** Why a saved license was refused, in plain words. */
  problem: string | null;
}

export interface SetupStatus {
  needs_setup: boolean;
  store_name: string;
  device_name: string;
  receipt_prefix: string;
  /** True when the app was started as the TEST shop (see src-tauri/src/mode.rs). */
  test_mode: boolean;
  /** The REAL shop is running on a test shop's data file. Cloud sync is locked. */
  test_data_in_real_shop: boolean;
}

/** A sample-shop sign-in, shown on screen in test mode only. */
export interface SampleLogin {
  username: string;
  display_name: string;
  role: "admin" | "cashier";
  pin: string;
}

/** What "Fill with sample shop" made. */
export interface SampleSummary {
  items: number;
  sales: number;
  voided: number;
  lines: number;
  first_day: string;
  last_day: string;
}

/** A person who can be picked on the login screen. */
export interface LoginUser {
  id: string;
  display_name: string;
  role: "admin" | "cashier";
}

export interface StaffRow {
  id: string;
  username: string;
  display_name: string;
  role: "admin" | "cashier";
  active: boolean;
  has_pin: boolean;
  last_login_at_utc: string | null;
}

export interface ActiveSession {
  user_id: string;
  display_name: string;
  role: string;
  device_name: string;
  started_at_utc: string;
}

export interface ActivityRow {
  at_utc: string;
  at_local: string;
  person: string;
  person_id: string | null;
  device: string;
  action: string;
  summary: string;
}

// ---- Step 4: cloud sync and backups -----------------------------------------

export type SyncEnv = "test" | "live" | "off";

export interface SyncStatus {
  env: SyncEnv;
  config_problem: string | null;
  signed_in: boolean;
  cloud_email: string | null;
  /** null = not known yet, or sync is off / not signed in. */
  online: boolean | null;
  /** Changes waiting to upload, not counting `stuck`. */
  pending: number;
  /** Changes the cloud refused 3+ times: "needs attention". Still retried. */
  stuck: number;
  last_sync_ok_utc: string | null;
  last_error: string | null;
}

export interface DeviceStatus {
  name: string;
  receipt_prefix: string;
  last_sync_at_utc: string | null;
  is_this_pc: boolean;
  /** null for a PC that has not run version 0.5.0 or later yet. */
  app_version: string | null;
}

export interface BackupFile {
  file_name: string;
  size_kb: number;
  modified_local: string;
}

/** A backup brought in through the tablet's file picker (T7-11). It now sits in
 *  the tablet's backup folder as `file_name`; restore it with restoreBackup. */
/** What a backup file holds, shown before a restore (F7-24). */
export interface BackupPreview {
  store_name: string;
  device_name: string;
  receipt_prefix: string;
  /** True when it is this device's own backup. */
  same_device: boolean;
  app_version: string | null;
  sales: number;
  first_sale_day: string | null;
  last_sale_day: string | null;
  staff: { name: string; role: "admin" | "cashier"; active: boolean }[];
  test_shop: boolean;
}

export interface PickedBackup {
  file_name: string;
  /** The name it had where it was picked, for showing only. */
  shown_name: string;
}

export interface CloudStore {
  id: string;
  name: string;
}

/** One entry on Settings → Cloud sync → "Needs attention" (QA finding F-013). */
export interface RefusedChange {
  /** Every queue entry this covers; "Try again now" sends them all. */
  seqs: number[];
  /** "Sale PC1-000460", "Item: Coke 1.5L". */
  title: string;
  /** "₱245.00 · 2026-11-14 15:12:03 · cashier Ana". */
  detail: string;
  /** Item lines / stock changes folded into this entry. */
  parts: number;
  /** The cloud's reason, in plain words. */
  reason: string;
  attempts: number;
  waiting_since_utc: string;
  last_tried_at_utc: string | null;
}

export interface ItemChange {
  item_id: string;
  name_now: string;
  name_then: string;
  differences: string[];
}

export interface CashierReportRow {
  user_id: string;
  display_name: string;
  sales_count: number;
  sales_centavos: number;
  voided_count: number;
  voided_centavos: number;
  discount_centavos: number;
}

// ---- Analytics ---------------------------------------------------------------

/** Every headline figure for one span of days. Money is integer centavos. */
export interface PeriodFigures {
  sales_centavos: number;
  sales_count: number;
  average_sale_centavos: number;
  items_sold: number;
  cost_centavos: number;
  profit_centavos: number;
  discount_centavos: number;
  cash_centavos: number;
  gcash_centavos: number;
  voided_count: number;
  voided_centavos: number;
}

/** An item sold with no cost recorded, which makes profit look too high. */
export interface NoCostItem {
  item_id: string;
  name: string;
  quantity: number;
}

export interface AnalyticsSummary {
  start_date: string;
  end_date: string;
  previous_start_date: string;
  previous_end_date: string;
  current: PeriodFigures;
  previous: PeriodFigures;
  no_cost_items: NoCostItem[];
}

export interface TimePoint {
  key: string;
  label: string;
  sales_centavos: number;
  sales_count: number;
}

export interface AnalyticsTime {
  granularity: "day" | "hour";
  points: TimePoint[];
  /** 7 weekdays (0 = Monday) × 24 hours of sales, for the busy-times grid. */
  heat: number[][];
  by_weekday: number[];
  by_hour: number[];
}

/** One item's showing over the period.
 *
 *  `sales_centavos` is the sum of the line totals, so it is BEFORE any
 *  whole-sale discount. The headline tiles are after discounts. The screen
 *  says so wherever both appear. */
export interface ItemFigures {
  item_id: string;
  name: string;
  category: string;
  quantity: number;
  sales_centavos: number;
  cost_centavos: number;
  profit_centavos: number;
  archived: boolean;
}

export interface CategoryFigures {
  category: string;
  quantity: number;
  sales_centavos: number;
  cost_centavos: number;
  profit_centavos: number;
}

/** Something on the shelf that sold nothing in the period. */
export interface SlowMover {
  item_id: string;
  name: string;
  category: string;
  stock: number;
  cost_centavos: number;
  value_centavos: number;
  /** null when it has not sold since `last_sold_since`. */
  last_sold_date: string | null;
}

export interface AnalyticsItems {
  start_date: string;
  end_date: string;
  /** All line totals added up; each item's share is worked out from this. */
  items_sales_centavos: number;
  items: ItemFigures[];
  categories: CategoryFigures[];
  slow_movers: SlowMover[];
  slow_mover_value_centavos: number;
  last_sold_since: string;
}

export interface CashierFigures {
  user_id: string;
  name: string;
  active: boolean;
  sales_centavos: number;
  sales_count: number;
  average_sale_centavos: number;
  discount_centavos: number;
  voided_count: number;
  voided_centavos: number;
}

export interface DeviceFigures {
  device_id: string;
  name: string;
  sales_centavos: number;
  sales_count: number;
}

export interface AnalyticsPeople {
  start_date: string;
  end_date: string;
  cashiers: CashierFigures[];
  devices: DeviceFigures[];
}

/** One item's stock, and how fast it is going. */
export interface StockRow {
  item_id: string;
  name: string;
  category: string;
  stock: number;
  cost_centavos: number;
  value_centavos: number;
  sold_in_window: number;
  selling_days: number;
  /** Pieces a day times 100, so the rate stays a whole number. */
  per_day_x100: number;
  /** How many days the rate was worked out over: the whole window for a
   *  long-standing item, fewer for one that only arrived recently. */
  rate_days: number;
  /** null when there is too little history to say honestly. */
  days_left: number | null;
}

export interface AnalyticsStock {
  window_from: string;
  window_to: string;
  window_days: number;
  total_value_centavos: number;
  items_counted: number;
  no_cost_count: number;
  running_out: StockRow[];
  negative: StockRow[];
}

/** Where a saved spreadsheet landed, and how much is in it. */
export interface ExportResult {
  /** Where it went on the PC; empty on the tablet (the person chose the place). */
  path: string;
  rows: number;
  /** False only on the tablet, when the person backed out of the save screen. */
  saved: boolean;
}

/** Why a session ended. "manual_lock" is the cashier locking the screen. */
export type LogoutReason = "logout" | "idle_lock" | "manual_lock";

/** The signed-in person's own figures for today. */
export interface MySalesToday {
  local_date: string;
  display_name: string;
  sales_count: number;
  sales_centavos: number;
  cash_centavos: number;
  gcash_centavos: number;
  voided_count: number;
  voided_centavos: number;
  discount_centavos: number;
}
