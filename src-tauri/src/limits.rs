// Safety limits on the numbers people type (findings F7-12 and F7-14).
//
// A small shop never comes near these. They stop a slip of the finger — or a
// barcode scanned into the wrong box — from becoming a price, a stock level or
// a sale that breaks the totals: an item list that cannot add up its stock, or
// profit figures that overflow. Kept in one place so the checkout, the item
// screen and the stock screen all use the same numbers.

/// Most money one price or cost can be: ₱1,000,000. The same as the most one
/// sale can be (sales.rs), so an item that could never be sold cannot be saved.
pub const MAX_MONEY_CENTAVOS: i64 = 100_000_000;

/// Most pieces of one item on one sale line (checkout; the screen stops there too).
pub const MAX_LINE_QUANTITY: i64 = 9_999;

/// Most pieces one stock number can be: an opening stock, one adjustment
/// (either way), or a low-stock warning level.
pub const MAX_STOCK_PIECES: i64 = 99_999;

/// Price and cost: zero up to the limit.
pub fn check_price_and_cost(price_centavos: i64, cost_centavos: i64) -> Result<(), String> {
    if price_centavos < 0 || cost_centavos < 0 {
        return Err("Price and cost cannot be negative.".into());
    }
    if price_centavos > MAX_MONEY_CENTAVOS {
        return Err("A price can be at most ₱1,000,000.".into());
    }
    if cost_centavos > MAX_MONEY_CENTAVOS {
        return Err("A cost can be at most ₱1,000,000.".into());
    }
    Ok(())
}

/// Low-stock warning level: 0 up to the limit.
pub fn check_low_stock_level(level: i64) -> Result<(), String> {
    if !(0..=MAX_STOCK_PIECES).contains(&level) {
        return Err("The low-stock level must be between 0 and 99,999.".into());
    }
    Ok(())
}

/// Opening stock for a new item: 0 up to the limit.
pub fn check_opening_stock(qty: i64) -> Result<(), String> {
    if !(0..=MAX_STOCK_PIECES).contains(&qty) {
        return Err("Opening stock must be between 0 and 99,999.".into());
    }
    Ok(())
}

/// One stock adjustment: up to the limit either way (zero is refused elsewhere).
pub fn check_stock_adjustment(change: i64) -> Result<(), String> {
    // `unsigned_abs` cannot overflow, even for the most negative number.
    if change.unsigned_abs() > MAX_STOCK_PIECES as u64 {
        return Err("One adjustment can change stock by at most 99,999.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    // The F7-14 limits on their own, edge by edge. The commands that use them
    // are tested end to end in items.rs (item_limit_tests) and stock.rs
    // (stock_limit_tests).

    use super::*;

    const PRICE_MSG: &str = "A price can be at most ₱1,000,000.";
    const COST_MSG: &str = "A cost can be at most ₱1,000,000.";
    const NEGATIVE_MSG: &str = "Price and cost cannot be negative.";
    const LOW_MSG: &str = "The low-stock level must be between 0 and 99,999.";
    const OPENING_MSG: &str = "Opening stock must be between 0 and 99,999.";
    const ADJUST_MSG: &str = "One adjustment can change stock by at most 99,999.";

    #[test]
    fn limits_have_the_owner_approved_values() {
        assert_eq!(MAX_MONEY_CENTAVOS, 100_000_000); // ₱1,000,000.00
        assert_eq!(MAX_STOCK_PIECES, 99_999);
        assert_eq!(MAX_LINE_QUANTITY, 9_999);
    }

    #[test]
    fn price_and_cost_accept_zero_and_exactly_one_million_pesos() {
        assert_eq!(check_price_and_cost(0, 0), Ok(()));
        assert_eq!(check_price_and_cost(100_000_000, 0), Ok(()));
        assert_eq!(check_price_and_cost(0, 100_000_000), Ok(()));
        assert_eq!(check_price_and_cost(100_000_000, 100_000_000), Ok(()));
    }

    #[test]
    fn price_one_centavo_over_is_refused_with_the_price_message() {
        assert_eq!(check_price_and_cost(100_000_001, 0), Err(PRICE_MSG.into()));
        assert_eq!(check_price_and_cost(i64::MAX, 0), Err(PRICE_MSG.into()));
    }

    #[test]
    fn cost_one_centavo_over_is_refused_with_the_cost_message() {
        assert_eq!(check_price_and_cost(0, 100_000_001), Err(COST_MSG.into()));
        assert_eq!(
            check_price_and_cost(100_000_000, 100_000_001),
            Err(COST_MSG.into())
        );
        assert_eq!(check_price_and_cost(0, i64::MAX), Err(COST_MSG.into()));
    }

    #[test]
    fn negative_price_or_cost_is_refused() {
        assert_eq!(check_price_and_cost(-1, 0), Err(NEGATIVE_MSG.into()));
        assert_eq!(check_price_and_cost(0, -1), Err(NEGATIVE_MSG.into()));
        assert_eq!(check_price_and_cost(i64::MIN, 0), Err(NEGATIVE_MSG.into()));
        assert_eq!(check_price_and_cost(0, i64::MIN), Err(NEGATIVE_MSG.into()));
        // Negative wins over "too big" when both are wrong.
        assert_eq!(
            check_price_and_cost(-1, 100_000_001),
            Err(NEGATIVE_MSG.into())
        );
    }

    #[test]
    fn low_stock_level_accepts_0_and_99999_and_refuses_outside() {
        assert_eq!(check_low_stock_level(0), Ok(()));
        assert_eq!(check_low_stock_level(99_999), Ok(()));
        assert_eq!(check_low_stock_level(-1), Err(LOW_MSG.into()));
        assert_eq!(check_low_stock_level(100_000), Err(LOW_MSG.into()));
        assert_eq!(check_low_stock_level(i64::MIN), Err(LOW_MSG.into()));
        assert_eq!(check_low_stock_level(i64::MAX), Err(LOW_MSG.into()));
    }

    #[test]
    fn opening_stock_accepts_0_and_99999_and_refuses_outside() {
        assert_eq!(check_opening_stock(0), Ok(()));
        assert_eq!(check_opening_stock(99_999), Ok(()));
        assert_eq!(check_opening_stock(-1), Err(OPENING_MSG.into()));
        assert_eq!(check_opening_stock(100_000), Err(OPENING_MSG.into()));
        assert_eq!(check_opening_stock(i64::MIN), Err(OPENING_MSG.into()));
        assert_eq!(check_opening_stock(i64::MAX), Err(OPENING_MSG.into()));
    }

    #[test]
    fn stock_adjustment_accepts_99999_either_way() {
        assert_eq!(check_stock_adjustment(99_999), Ok(()));
        assert_eq!(check_stock_adjustment(-99_999), Ok(()));
        assert_eq!(check_stock_adjustment(1), Ok(()));
        assert_eq!(check_stock_adjustment(-1), Ok(()));
    }

    #[test]
    fn stock_adjustment_refuses_100000_either_way_and_the_extremes_without_panicking() {
        assert_eq!(check_stock_adjustment(100_000), Err(ADJUST_MSG.into()));
        assert_eq!(check_stock_adjustment(-100_000), Err(ADJUST_MSG.into()));
        assert_eq!(check_stock_adjustment(i64::MAX), Err(ADJUST_MSG.into()));
        // `i64::MIN.abs()` would overflow (panic in a debug build); the check
        // must refuse it cleanly instead.
        assert_eq!(check_stock_adjustment(i64::MIN), Err(ADJUST_MSG.into()));
    }
}
