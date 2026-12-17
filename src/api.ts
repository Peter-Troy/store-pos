// Thin typed wrappers around the engine's commands. Every call to the Rust
// side goes through here, so screens never use `invoke` directly.
//
// Note the `actorId` arguments: the engine re-checks the person's role in the
// database on every sensitive call. Passing an id here is not a permission —
// it is a claim the engine verifies.

import { invoke } from "@tauri-apps/api/core";
import type { ThemeChoice } from "./theme";
import type {
  ActiveSession, ActivityRow, AnalyticsItems, AnalyticsPeople, AnalyticsStock,
  AnalyticsSummary, AnalyticsTime, ExportResult,
  BackupFile, BackupPreview, PickedBackup, CashierReportRow, CloudStore, DeviceStatus,
  HeldSale, ItemChange, RefusedChange, ItemImage, ItemRow, LoginUser, LogoutReason, MySalesToday,
  NegativeStockItem, Receipt, SaleSummary, SampleLogin, SampleSummary, Session, Settings, SetupStatus, StaffRow,
  SyncEnv, SyncStatus, StartupState, LicenseStatus,
} from "./types";

// ---- Setup, login, logout ---------------------------------------------------
export const setupStatus = () => invoke<SetupStatus>("setup_status");
/** Has the engine finished starting? Ask this before any other command (see
 *  `startup_state` in lib.rs). */
export const startupState = () => invoke<StartupState>("startup_state");
/** Is this PC licensed? Until it is, the engine refuses everything else. */
export const licenseStatus = () => invoke<LicenseStatus>("license_status");
export const enterLicense = (code: string) => invoke<LicenseStatus>("enter_license", { code });
export const firstRunSetup = (input: {
  storeName: string;
  deviceName: string;
  receiptPrefix: string;
  displayName: string;
  username: string;
  pin: string;
}) => invoke<Session>("first_run_setup", input);
export const listLoginUsers = () => invoke<LoginUser[]>("list_login_users");
export const login = (userId: string, pin: string) =>
  invoke<Session>("login", { userId, pin });
export const logout = (sessionId: string, reason: LogoutReason) =>
  invoke<void>("logout", { sessionId, reason });
export const changePin = (userId: string, currentPin: string, newPin: string) =>
  invoke<void>("change_pin", { userId, currentPin, newPin });

// ---- The TEST shop only (the engine refuses these in the real shop) ---------
export const sampleLogins = () => invoke<SampleLogin[]>("sample_logins");
export const testShopReset = (actorId: string | null, fill: boolean) =>
  invoke<SampleSummary | null>("test_shop_reset", { actorId, fill });

// ---- Staff (admin) ----------------------------------------------------------
export const listStaff = (actorId: string) => invoke<StaffRow[]>("list_staff", { actorId });
export const saveStaff = (input: {
  id: string | null;
  display_name: string;
  username: string;
  role: "admin" | "cashier";
  pin: string | null;
  actor_id: string;
}) => invoke<string>("save_staff", { input });
export const setStaffActive = (
  actorId: string,
  userId: string,
  active: boolean,
  reason: string | null
) => invoke<void>("set_staff_active", { actorId, userId, active, reason });
export const resetPin = (actorId: string, userId: string, newPin: string) =>
  invoke<void>("reset_pin", { actorId, userId, newPin });
export const activeSessions = (actorId: string) =>
  invoke<ActiveSession[]>("active_sessions", { actorId });

// ---- Activity and reports (admin) -------------------------------------------
export const activityFeed = (actorId: string, limit = 200, personId: string | null = null) =>
  invoke<ActivityRow[]>("activity_feed", { actorId, limit, personId });
export const cashierReport = (actorId: string, localDate: string | null = null) =>
  invoke<CashierReportRow[]>("cashier_report", { actorId, localDate });

/// Your own figures for today. Open to any signed-in person, unlike the
/// admin-only reports above.
export const mySalesToday = (actorId: string) =>
  invoke<MySalesToday>("my_sales_today", { actorId });

// ---- Analytics (admin) -------------------------------------------------------
export const analyticsSummary = (actorId: string, startDate: string, endDate: string) =>
  invoke<AnalyticsSummary>("analytics_summary", { actorId, startDate, endDate });
export const analyticsTime = (actorId: string, startDate: string, endDate: string) =>
  invoke<AnalyticsTime>("analytics_time", { actorId, startDate, endDate });
export const analyticsItems = (actorId: string, startDate: string, endDate: string) =>
  invoke<AnalyticsItems>("analytics_items", { actorId, startDate, endDate });
export const analyticsPeople = (actorId: string, startDate: string, endDate: string) =>
  invoke<AnalyticsPeople>("analytics_people", { actorId, startDate, endDate });
/// No dates: stock is what is on the shelf now, and the selling rate is always
/// the last 30 days, whatever period the rest of the screen is showing.
export const analyticsStock = (actorId: string) =>
  invoke<AnalyticsStock>("analytics_stock", { actorId });
/// Writes the period's figures to a CSV file in the reports folder and says
/// where it went. Admin only, and written to the activity log.
export const exportReportCsv = (actorId: string, startDate: string, endDate: string) =>
  invoke<ExportResult>("export_report_csv", { actorId, startDate, endDate });

// ---- Items & stock ----------------------------------------------------------
export const listItems = (search: string, includeArchived = false) =>
  invoke<ItemRow[]>("list_items", { search, includeArchived });
export const findItemByBarcode = (barcode: string) =>
  invoke<ItemRow | null>("find_item_by_barcode", { barcode });
export const saveItem = (input: {
  id: string | null;
  name: string;
  barcode: string | null;
  sku: string | null;
  category: string;
  price_centavos: number;
  cost_centavos: number;
  low_stock_threshold: number;
  initial_stock: number | null;
  actor_id: string;
}) => invoke<string>("save_item", { input });
export const setItemArchived = (itemId: string, archived: boolean, actorId: string) =>
  invoke<void>("set_item_archived", { itemId, archived, actorId });
export const quickAddItem = (input: {
  barcode: string;
  name: string;
  price_centavos: number;
  actor_id: string;
}) => invoke<ItemRow>("quick_add_item", { input });

// Item pictures. Reading is open to anyone signed in; changing is admin only.
export const getItemImage = (itemId: string) => invoke<ItemImage | null>("get_item_image", { itemId });
export const setItemImage = (actorId: string, itemId: string, mime: string, dataBase64: string) =>
  invoke<number>("set_item_image", { actorId, itemId, mime, dataBase64 });
export const removeItemImage = (actorId: string, itemId: string) =>
  invoke<void>("remove_item_image", { actorId, itemId });
export const adjustStock = (input: {
  item_id: string;
  quantity_change: number;
  movement_type: "restock" | "damage" | "correction";
  reason: string;
  actor_id: string;
}) => invoke<number>("adjust_stock", { input });
export const negativeStockItems = (actorId: string) =>
  invoke<NegativeStockItem[]>("negative_stock_items", { actorId });

// ---- Selling ----------------------------------------------------------------
export const checkout = (input: {
  cashier_id: string;
  lines: { item_id: string; quantity: number }[];
  discount_centavos: number;
  payment_method: "cash" | "gcash";
  gcash_reference: string | null;
  amount_received_centavos: number;
}) => invoke<Receipt>("checkout", { input });
export const listRecentSales = (actorId: string, limit = 50) =>
  invoke<SaleSummary[]>("list_recent_sales", { actorId, limit });
/** Voiding needs an admin's own PIN typed on this PC, not just an admin id. */
export const voidSale = (saleId: string, adminId: string, adminPin: string, reason: string) =>
  invoke<void>("void_sale", { saleId, adminId, adminPin, reason });

// ---- Hold / resume ----------------------------------------------------------
export const holdSale = (actorId: string, label: string, cartJson: string) =>
  invoke<string>("hold_sale", { actorId, label, cartJson });
export const listHeldSales = (actorId: string) =>
  invoke<HeldSale[]>("list_held_sales", { actorId });
export const deleteHeldSale = (actorId: string, id: string) =>
  invoke<void>("delete_held_sale", { actorId, id });

// ---- Settings & printing ----------------------------------------------------
export const getSettings = () => invoke<Settings>("get_settings");
export const saveSettings = (input: Settings & { actor_id: string }) =>
  invoke<void>("save_settings", { input });
export const listPrinters = () => invoke<string[]>("list_printers");
export const printReceipt = (actorId: string, saleId: string) =>
  invoke<void>("print_receipt", { actorId, saleId });
export const receiptPreview = (actorId: string, saleId: string) =>
  invoke<string>("receipt_preview", { actorId, saleId });
export const testPrint = (actorId: string, printerName: string, paperWidth: string) =>
  invoke<void>("test_print", { actorId, printerName, paperWidth });

// ---- App version, start with Windows ------------------------------------------

export const appVersion = () => invoke<string>("app_version");
export const getTheme = () => invoke<ThemeChoice>("get_theme");
export const setTheme = (actorId: string, theme: ThemeChoice) =>
  invoke<void>("set_theme", { actorId, theme });
export const getStartWithWindows = () => invoke<boolean>("get_start_with_windows");
export const setStartWithWindows = (actorId: string, enabled: boolean) =>
  invoke<void>("set_start_with_windows", { actorId, enabled });

// ---- Cloud sync, backups, restore -------------------------------------------
export const syncStatus = () => invoke<SyncStatus>("sync_status");
export const syncNow = () => invoke<SyncStatus>("sync_now");
export const listRefusedChanges = (actorId: string) =>
  invoke<RefusedChange[]>("list_refused_changes", { actorId });
/** `seqs` empty = every refused change. Returns the list after one sync round. */
export const retryRefusedChanges = (actorId: string, seqs: number[]) =>
  invoke<RefusedChange[]>("retry_refused_changes", { actorId, seqs });
export const cloudSignIn = (actorId: string, env: SyncEnv, email: string, password: string) =>
  invoke<SyncStatus>("cloud_sign_in", { actorId, env, email, password });
export const cloudSignOut = (actorId: string) => invoke<void>("cloud_sign_out", { actorId });
export const setSyncEnv = (actorId: string, env: SyncEnv) =>
  invoke<void>("set_sync_env", { actorId, env });
export const listDevices = () => invoke<DeviceStatus[]>("list_devices");
export const cloudFindStores = (env: SyncEnv, email: string, password: string) =>
  invoke<CloudStore[]>("cloud_find_stores", { env, email, password });
export const cloudJoinStore = (input: {
  env: SyncEnv;
  storeId: string;
  storeName: string;
  deviceName: string;
  receiptPrefix: string;
}) => invoke<void>("cloud_join_store", input);
export const exportBackup = (actorId: string) => invoke<string>("export_backup", { actorId });
export const listBackups = () => invoke<BackupFile[]>("list_backups");
export const restoreBackup = (actorId: string | null, fileName: string) =>
  invoke<void>("restore_backup", { actorId, fileName });
// What a backup holds, after the same checks a restore makes (F7-24).
export const backupPreview = (actorId: string | null, fileName: string) =>
  invoke<BackupPreview>("backup_preview", { actorId, fileName });
// Tablet only (T7-11): Android's file picker, and its "save as" screen.
export const pickBackupFile = (actorId: string | null) =>
  invoke<PickedBackup | null>("pick_backup_file", { actorId });
export const saveBackupAs = (actorId: string) => invoke<boolean>("save_backup_as", { actorId });
export const listSnapshots = (actorId: string) => invoke<string[]>("list_snapshots", { actorId });
export const snapshotItemChanges = (actorId: string, date: string) =>
  invoke<ItemChange[]>("snapshot_item_changes", { actorId, date });
export const restoreItemsFromSnapshot = (actorId: string, date: string, itemIds: string[]) =>
  invoke<number>("restore_items_from_snapshot", { actorId, date, itemIds });
