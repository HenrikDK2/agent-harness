//! What each provider has left, and so which one works next.

use serde_json::Value;

use super::Caller;

/// Seconds. An older answer is asked for again, and a much older one no longer counts.
pub const FRESH: f64 = 5.0 * 60.0;
pub const OLD: f64 = 2.0 * 3600.0;
/// Percent of the five hours.
pub const RESTS: i64 = 10;

/// {name: {asked, at, week, hours (null: no such limit)}} for each provider that is used on this computer.
pub fn left(caller: &Caller) -> Value {
    todo!()
}

/// Whether the app of this provider asks the harness before its agents run a command.
pub fn guarded(caller: &Caller, name: &str) -> bool {
    todo!()
}

/// The provider with the most left of its week. Empty when nobody knows.
pub fn best(caller: &Caller, known: &Value, but: &[&str]) -> String {
    todo!()
}

/// "Claude", "Codex", "Google" or empty.
pub fn provider(model: &str) -> &'static str {
    todo!()
}

pub fn told(known: &Value) -> String {
    todo!()
}

/// `agent usage`.
pub fn main(caller: &Caller) -> i32 {
    todo!()
}
