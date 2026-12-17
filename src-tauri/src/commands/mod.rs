pub mod activity;
pub mod analytics;
pub mod auth;
pub mod held;
pub mod items;
pub mod sales;
pub mod settings;
pub mod staff;
pub mod stock;
pub mod sync;
pub mod test_shop;

/// Commands return Result<T, String>: the String is a plain-language message
/// the UI shows directly to the cashier, per the brief's "clear error
/// messages" requirement.
pub type CmdResult<T> = Result<T, String>;

/// Shorthand to turn any engine error into that plain message.
pub fn friendly<E: std::fmt::Display>(context: &str) -> impl Fn(E) -> String + '_ {
    move |e| format!("{context}: {e}")
}
