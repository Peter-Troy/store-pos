# Hands-on test cases

Things to try in the app, one row each. How to record a result is explained in [README.md](README.md).

- Rows marked **Core** are the short list to repeat before every release (about 20 minutes).
- Use the **test** cloud project. The top bar should show the TEST tag.
- "Result" is blank until a person has tried the row. Results seen on 2026-11-14 are filled in.

Summary of areas:

| Area | Cases | Needs |
|---|---|---|
| A. Selling | 14 | Nothing extra |
| B. Barcode scanning | 5 | USB scanner (keyboard typing works as a stand-in) |
| C. Receipts and printing | 6 | Thermal printer |
| D. Inventory | 9 | Admin login |
| E. Logins and staff | 11 | One admin and one cashier account |
| F. Activity log and reports | 5 | Admin login |
| G. Cloud sync | 10 | Internet, signed in to Test |
| H. Backups and restore | 7 | Admin login |
| I. Settings and everyday use | 5 | Admin login |
| J. New look, keyboard and pictures (0.5.1) | 14 | Admin login, a photo file |
| K. Dark mode (0.5.2) | 8 | Admin login |

---

## A. Selling

| ID | Do this | Should happen | Result |
|---|---|---|---|
| A01 **Core** | Add an item by clicking it, then pay cash with the exact amount. | Sale completes. Summary window shows the total, change ₱0.00 and a receipt number. Stock drops by 1. | |
| A02 **Core** | Sell 3 different items, pay cash with more than the total. | Change shown is amount received minus total. | |
| A03 | Type an amount received lower than the total and try to check out. | Checkout is refused with a clear message. Nothing is saved. | |
| A04 **Core** | Pay by GCash and type a reference number. | Sale completes. The receipt shows GCash and the reference. | |
| A05 | Pay by GCash and leave the reference empty. | Checkout is refused and asks for the reference. | |
| A06 | Use + and - on a cart line, then remove a line. | Quantity and subtotal update each time. Quantity never goes below 1. | |
| A07 | Search for an item by part of its name. | Matching items appear as you type. Archived items do not appear. | |
| A08 **Core** | Add a discount in pesos, then one in percent. | Total drops by the right amount. A discount bigger than the subtotal is refused. | |
| A09 | Try to check out with an empty cart. | The button is disabled or the app says the cart is empty. | |
| A10 **Core** | Put items in the cart, hold the sale with a label, start and finish another sale, then resume the held one. | The held cart returns exactly as it was. The held entry disappears once resumed. | |
| A11 | Sell more of an item than is in stock. | The sale is allowed. The item shows negative stock and is flagged for admin review. | |
| A12 **Core** | Void a completed sale and type the admin PIN and a reason. | Sale shows as voided. Stock goes back up by the quantities sold. Today's totals drop. | |
| A13 | Void a sale with a wrong admin PIN, then with a cashier's PIN. | Both refused. The sale is unchanged. The failed attempt appears in the activity log. | |
| A14 | Try to void a sale that is already voided. | Refused. Stock is not added a second time. | |

## B. Barcode scanning

| ID | Do this | Should happen | Result |
|---|---|---|---|
| B01 **Core** | Scan an item's barcode on the cashier screen. | It lands in the cart with no clicking. | Blocked: no scanner yet |
| B02 | Scan the same item three times. | One cart line with quantity 3. | Blocked: no scanner yet |
| B03 | Scan a barcode the app does not know, logged in as a cashier. | "Item not found" with the code shown. No quick-add offered. | Blocked: no scanner yet |
| B04 | Scan an unknown barcode as an admin and use quick-add. | The item is created and added to the cart. It appears in Inventory. | Blocked: no scanner yet |
| B05 | Click somewhere else on the cashier screen, then scan. | The scan still lands in the cart. | Blocked: no scanner yet |

## C. Receipts and printing

| ID | Do this | Should happen | Result |
|---|---|---|---|
| C01 **Core** | Finish a sale and press Print Receipt. | Receipt prints with store name, date and time, receipt number, cashier, items, total, payment method, amount received and change. | Blocked: no printer yet |
| C02 | Check the printed receipt. | "THIS IS NOT A VALID RECEIPT" is printed prominently. | Blocked: no printer yet |
| C03 | Print a sale with a long item name and 10 or more lines. | Nothing is cut off at the paper edge. Columns line up. | Blocked: no printer yet |
| C04 | Switch between 58mm and 80mm in Settings and use Test print. | The layout fits the chosen width. | Blocked: no printer yet |
| C05 | Turn the printer off and press Print Receipt. | A clear printer error. The sale is still saved and can be reprinted later. | Blocked: no printer yet |
| C06 | Reprint an older sale from the sales list. | The same receipt number and amounts as the original. | Blocked: no printer yet |

## D. Inventory

| ID | Do this | Should happen | Result |
|---|---|---|---|
| D01 **Core** | Add an item with name, barcode, price, cost, category, starting stock and low-stock level. | It appears in the list and on the cashier screen with that stock. | |
| D02 **Core** | Change an item's price, then sell it. | The new sale uses the new price. Older sales keep the old price. | Pass 2026-11-14 (price change saved and uploaded) |
| D03 | Add a second item with a barcode that is already used. | Refused with a clear message. | |
| D04 | Archive an item. | It leaves the cashier screen and search. Old sales still show its name. It can be un-archived. | |
| D05 **Core** | Restock an item with a reason. | Stock rises by that amount. The adjustment is listed with the reason. | Pass 2026-11-14 (+1000, reason "test") |
| D06 | Record damage, and a correction, with reasons. Try one with no reason. | Stock changes by the right amount. The one with no reason is refused. | |
| D07 | Sell an item down to its low-stock level. | It gets a low-stock badge and appears in the Low Stock list. | |
| D08 | After a few cash and GCash sales and one void, open **Analytics** (or Inventory → "Today's sales →", which opens it set to Today). | Total sales, number of sales, top items, per-cashier figures and the cash/GCash split all match what was rung up. Voided sales are not counted as takings and are reported separately. | |
| D08b | On Analytics → Per cashier, check the row of whoever made the voided sale. | Their "Sales later voided" shows it; their Sales and Number of sales do **not** include it. A cashier whose only sale was voided reads "no completed sales", not ₱0.00. | |
| D08c | Click an item name in Best sellers, then come back and click the Analytics tab by hand. | The item opens in Inventory with the search filled in. Analytics then opens on **Last 7 days**, not stuck on Today. | |
| D09 | Enter a price of 25.5, then 25.555, then letters. | 25.50 is accepted. The others are refused or rounded in a way the screen shows clearly. | |

## E. Logins and staff

| ID | Do this | Should happen | Result |
|---|---|---|---|
| E01 **Core** | Log in as admin with the right PIN. | Goes to the app. Admin screens (Inventory, Staff, Activity, Settings) are available. | |
| E02 **Core** | Log in as a cashier. | Only the cashier screen is available. Inventory, Staff, Activity and Settings cannot be opened. | |
| E03 | Type a wrong PIN several times. | Refused each time with a clear message. Each failure appears in the activity log. | |
| E04 | Add a cashier with a 6-digit PIN. Try a 4-digit PIN and mismatched PINs. | The 6-digit one is created. The others are refused. | |
| E05 | Log out and log in as the new cashier. | Works. Sales are recorded under that cashier's name. | |
| E06 | Reset a cashier's PIN as admin. | The old PIN stops working and the new one works. | |
| E07 | Deactivate a cashier. | They no longer appear on the login screen. Their old sales still show their name. There is no delete button. | |
| E08 | Try to deactivate the only admin, or change them to cashier. | Refused, with a message that the store needs at least one admin. | |
| E09 | Change your own PIN. | Needs the current PIN. The new one works at the next login. | |
| E10 | Leave the app untouched for the idle-lock time with items in the cart. | The app locks to the login screen. After logging in, the cart is still there. | |
| E11 | Unplug the internet and log in. | Login works with no internet. | |

## F. Activity log and reports

| ID | Do this | Should happen | Result |
|---|---|---|---|
| F01 **Core** | After the tests above, open Activity. | Logins, logouts, failed PINs, sales, voids, price changes, stock adjustments and staff changes are all listed with person, PC and time. | |
| F02 | Filter the activity by one person, then by one type of action. | Only matching rows are shown. | |
| F03 | Open the per-cashier report. | Sales, voids and discounts per cashier match what each one rang up. | |
| F04 | Look for any PIN in the activity details. | No PIN is ever shown, even for failed attempts. | |
| F05 | Look for an edit or delete button on any activity row. | There is none. | |

## G. Cloud sync

| ID | Do this | Should happen | Result |
|---|---|---|---|
| G01 **Core** | Make a sale while online and watch the top bar. | "Waiting" goes up and returns to 0 within seconds. | Pass 2026-11-14 |
| G02 **Core** | Open the test project's Table Editor and look at `sales`. | The new sale is there with this PC's receipt number. | Pass 2026-11-14 |
| G03 **Core** | Turn off the internet and make two sales. | Top bar shows Offline and a waiting count. Sales complete normally. | Pass 2026-11-14 (7 waiting for 2 sales) |
| G04 **Core** | Turn the internet back on and wait, without pressing anything. | The waiting count returns to 0 on its own within a few minutes. | Seen at 0 later the same day. Owner to confirm it happened without pressing Sync now. |
| G05 | Press Sync now several times quickly. | No error. No duplicate rows in the cloud. | |
| G06 | In Settings, change the check-every interval to 1 minute, then 5. | Saved. Values outside 1 to 5 are refused. | |
| G07 | Sign out of the cloud in Settings, make a sale, sign back in. | Top bar shows "not signed in" and the sale waits. After signing in, it uploads. | |
| G08 | Sign in with a wrong cloud password. | A clear message. Nothing else changes. | |
| G09 | Open Settings and look at PCs in this store. | This PC is listed with its prefix and a recent last-sync time. | |
| G10 | Pick Live in the project selector, then cancel at the confirmation. | Nothing changes. The TEST tag is still shown. | |

## H. Backups and restore

| ID | Do this | Should happen | Result |
|---|---|---|---|
| H01 **Core** | Press Export backup now. | A new file appears in the list and in `C:\StorePOS\backups`. | |
| H02 | Check the backup folder the morning after a day of use. | There is an automatic backup dated that day. Never more than 14 automatic ones. | Automatic backup of 2026-11-14 exists and opens cleanly |
| H03 | Make a sale, then restore the backup from H01. Confirm when asked. | A "before-restore" safety file is made first. The app returns to the login screen. | |
| H04 | After H03, wait for a sync. | The sale made after the backup comes back down from the cloud. The next receipt number is not a repeat. | |
| H05 | After H03, look at the top bar. | If it says "not signed in", signing in again fixes it. | |
| H06 | The morning after a snapshot night, open Restore items from a cloud snapshot. | Yesterday's date is listed. Picking it shows the items that have changed since. | First snapshot due 11:55 pm on 2026-11-14 |
| H07 | Change a price, then use the snapshot to put that one item back. | Only the ticked item changes. The restore is in the activity log. | |

## I. Settings and everyday use

| ID | Do this | Should happen | Result |
|---|---|---|---|
| I01 | Change the store name in Settings and make a sale. | The new name is on the receipt and in the cloud's `stores` table after a sync. | |
| I02 | Close the app with items in the cart and open it again. | The app asks for login. The cart is restored. | |
| I03 | Close the app from Task Manager in the middle of a checkout. | On reopening, the sale is either fully there or not there at all. The database check script reports no problems. | |
| I04 | Use the cashier screen with the keyboard only. | Search, quantity, payment and checkout can all be done without the mouse. | |
| I05 | Run `python -I docs/qa/scripts/check_local_data.py` after the session. | 0 failed. | Pass 2026-11-14 (36 passed, 0 failed) |

## J. New look, keyboard and pictures (version 0.5.1)

| ID | Do this | Should happen | Result |
|---|---|---|---|
| J01 **Core** | Open the cashier screen and stand where a customer would. | The total in the dark panel is readable from there. | |
| J02 **Core** | With items in the cart and no dialog open, press F12. | The payment dialog opens. | |
| J03 | Press F2, F8 and F9 on the cashier screen. | F2 puts the cursor in the search box. F8 opens Hold (only with items in the cart). F9 opens the held sales list. | |
| J04 **Core** | In the payment dialog, type an amount that is enough and press Enter. | The sale completes once. The sale-complete dialog shows the change as its headline. | |
| J05 **Core** | In the payment dialog, press Enter several times quickly, or double-click Complete sale. | Exactly one sale is saved. Check Recent sales. | |
| J06 | Type an amount lower than the total. | "Short by ₱X" in red. Complete sale stays disabled and Enter does nothing. | |
| J07 | Choose GCash. | The switch and the Complete sale button turn blue. Complete sale stays disabled until a reference is typed. | |
| J08 | On the sale-complete dialog, press Enter. | The dialog closes and the cashier screen is ready for the next sale. | |
| J09 | Open any dialog and press Esc. | It closes without saving. | |
| J10 | Scan a barcode (or type one fast and press Enter) while the cashier screen is showing. | The item lands in the cart. The shortcuts have not changed how scanning works. | Blocked: no scanner yet |
| J11 **Core** | Inventory → Edit an item → Add a picture, choose a phone photo, Save. | The picture appears in the Inventory list and on the cashier screen. The whole product is visible, not cropped. | |
| J12 | Edit the same item → Change picture, then later Remove picture. | The new picture replaces the old one. After removing, the item shows its initials again. | |
| J13 | After J11, wait for a sync and open `item_images` in the test project's Table Editor. | One row for that item. Needs `schema.sql` re-run in the test project first. | |
| J14 | Look at the top of the screen while on the test project. | An amber strip says TEST MODE. | |

## K. Dark mode (version 0.5.2)

| ID | Do this | Should happen | Result |
|---|---|---|---|
| K01 **Core** | Settings → Appearance → **Dark**. | The whole app turns dark at once, with no Save needed. Text, buttons and borders are all readable. | |
| K02 **Core** | Close Store POS and open it again. | It opens dark, with no white flash while starting. The login screen is dark too. | |
| K03 | In dark mode, make a sale and look at the total panel, then at the change after paying. | Both are bright green and the loudest thing on the screen. | |
| K04 | In dark mode, open Inventory and the cashier screen with pictures. | Pictures sit on white tiles, slightly dimmed, and no tile glares. | |
| K05 | In dark mode, finish a sale and look at the receipt preview. | It stays paper-coloured (light), because it shows what will print. | |
| K06 | In dark mode, check an out-of-stock item, a low-stock item, the TEST strip and an error message. | Each is still clearly marked: red, amber, amber strip, red message. | |
| K07 | Settings → Appearance → **Match Windows**, then change Windows between light and dark (Settings → Personalisation → Colours). | Store POS follows, with no restart. | |
| K08 | Log in as a **cashier** and open Settings. | Settings cannot be reached at all. Only an admin changes the look. | |

## L. Analytics (version 0.6.x)

Admin only. Everything here reads from this PC's own database, so it works with no internet. None of it
changes a sale, an item or stock.

| ID | Do this | Should happen | Result |
|---|---|---|---|
| L01 **Core** | Log in as a **cashier** and look at the top bar. | No Analytics tab. (The engine also refuses the figures to a cashier, so this is only tidiness.) | |
| L02 **Core** | As admin, open **Analytics**. | It opens on Last 7 days. Every section fills in. | |
| L03 **Core** | Click **Today**, then **Yesterday**, then **Last 30 days**, quickly. | Each click redraws everything. The heading always matches the figures below it — no section is left showing the period before. | |
| L04 | Choose dates, and type the **end date before the start date**. | The app puts them in order and the heading says the order it actually used. | |
| L05 | Choose dates and clear the start date box. | Nothing breaks and no "Invalid Date" appears; the last good date stays. | |
| L06 | Pick a period with no sales at all (a week before the shop opened). | A plain "no sales in this period" note, not an error and not blank boxes. | |
| L07 **Core** | Compare the **Total sales** tile for Today with the day's cash drawer and GCash records. | They match to the centavo. | |
| L08 | Make a sale, void it, then look at Today. | The voided sale is **not** in Total sales. It is counted in the Voided tile. | |
| L09 | Make a sale with a discount. Compare the **Total sales** tile with the **Sales** column in Best sellers. | They differ, by exactly the discount. Both say so on screen. | |
| L10 | Sell an item whose cost is blank in Inventory. | An amber note says profit may look too high, and names it. The item's row carries a **no cost** badge. | |
| L11 | On any chart, press **Show as table**. | The same figures appear as a table. Nothing is only available by hovering. | |
| L12 | Hover a bar on the sales chart. | Its exact amount, the day, and how many sales. | |
| L13 | Pick a single day. | The chart changes to hour by hour. | |
| L14 **Core** | Best sellers → click **Quantity**, then **Profit**. | The order changes each time and is correct. The chosen button is the highlighted one. | |
| L15 | Click an item's name in Best sellers. | Inventory opens with that item already searched for. If the item is archived, archived items are shown so it is actually there. | |
| L16 | After L15, click the **Analytics** tab by hand. | It opens on **Last 7 days**, not stuck on Today. | |
| L17 | Scroll to **Stock outlook**. Compare "in stock now" for one item with the shelf. | They match, or the difference is explained by something not rung up. Remember this is the records, not a count. | |
| L18 | Find an item in **Runs out next** and check its daily rate against what you know. | Believable. An item that arrived recently says "last N days" beside its rate, and is measured from when it arrived. | |
| L19 | Adjust an item's stock below zero (sell more than exists). | It appears in the below-zero list, worded as a counting problem, and adds nothing to the stock value. | |
| L20 **Core** | **Per cashier** — compare one person's total with their own **My sales today** (name badge → My sales today). | They match for the same day. | |
| L21 | Void a sale made by one cashier, approved with a different admin's PIN. | It is counted on the row of the person who **made** the sale, in "Sales later voided", and is **not** part of their Sales or Number of sales. | |
| L22 | Deactivate a cashier who sold this week, then look at the period. | They still appear, marked "no longer active", with their figures intact. | |
| L23 | **Per PC** — compare with where the sales were actually rung up. | Correct. A PC that has not synced yet is missing, as the note says. | |
| L24 | Inventory → **Today's sales →**. | Analytics opens, already set to Today. There is no longer a Today's sales tab of its own. | |
| L25 **Core** | Press **Save as spreadsheet**. | A message names the period, the number of rows and the file. The file is in `C:\StorePOS\reports`. | |
| L26 **Core** | Open that file in Excel or Google Sheets. Select a column of amounts. | The spreadsheet adds them up — they are numbers, not text. The totals match the screen. | |
| L27 | In the file, check an item name with an accent (for example Piña) and one with a comma. | Both read correctly; neither breaks the columns. | |
| L28 | Rename an item to `=1+1`, sell it, export, and open the file in Excel. | The name shows as text. Excel does not calculate anything. | |
| L29 | Export the same period twice. | The second replaces the first, with no half-written file. If the file is open in Excel, a message says to close it and try again. | |
| L30 **Core** | Activity → look for the export. | A line says who saved the figures, for which period, and when. | |
| L31 | Check every section in **dark mode** (`Settings → Appearance → Dark`). | Charts, the heat grid and both tables are readable; nothing relies on a colour alone. | |
| L32 | With several hundred items sold, check the page controls under Best sellers and Runs out next. | 25 rows a page, the count reads correctly ("26–50 of 62 items"), and changing the period goes back to page 1. | |
| L33 | Run `python -I docs/qa/scripts/check_local_data.py`. | Everything passes, including L40 to L47, which work every figure out twice and compare. | |
